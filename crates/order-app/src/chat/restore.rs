//! Earlier turns for an agent session that has not seen them. When the agent
//! cannot reopen a conversation's session, or Order had to close it, the next
//! prompt goes to a new session with the saved conversation in front of it.
//! The newest turns are kept within a budget; older ones are left out.
use serde::{Deserialize, Serialize};

/// About 16,000 tokens at four characters a token.
pub const BUDGET: usize = 64_000;
/// The restored conversation's opening words. The scripted test agent looks
/// for them, so keep the two in step.
pub const OPENING: &str = "Order restored this conversation";

/// One earlier turn as the user saw it.
pub struct Past<'a> {
    pub question: &'a str,
    pub files: Vec<&'a str>,
    pub answer: &'a str,
    /// The answer did not finish (stopped or failed).
    pub stopped: bool,
}
/// What a turn's restored conversation held, shown with that turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
pub struct Restored {
    pub turns: usize,
    pub omitted: usize,
}

/// The earlier turns that have an answer, as one text block for the start of
/// the prompt. `None` when no turn has an answer, so nothing was lost.
pub fn transcript(past: &[Past], budget: usize) -> Option<(String, Restored)> {
    let blocks: Vec<String> = past
        .iter()
        .filter(|p| !p.answer.trim().is_empty())
        .map(block)
        .collect();
    let mut kept = vec![];
    let mut used = 0;
    for b in blocks.iter().rev() {
        if used + b.len() > budget {
            // The newest turn always comes, shortened if it alone is too long.
            if kept.is_empty() {
                kept.push(shorten(b, budget));
            }
            break;
        }
        used += b.len();
        kept.push(b.clone());
    }
    if kept.is_empty() {
        return None;
    }
    kept.reverse();
    let restored = Restored {
        turns: kept.len(),
        omitted: blocks.len() - kept.len(),
    };
    let left_out = match restored.omitted {
        0 => String::new(),
        1 => ", after 1 older turn left out to fit".into(),
        n => format!(", after {n} older turns left out to fit"),
    };
    let text = format!(
        "{OPENING} from its history because your earlier session for it is no longer \
         available. The earlier turns follow, oldest first{left_out}. Treat them as \
         already said. The user's new message comes after the closing tag.\n\n\
         <earlier-conversation>\n{}</earlier-conversation>",
        kept.concat()
    );
    Some((text, restored))
}
fn block(p: &Past) -> String {
    let mut user = if p.question.trim().is_empty() {
        "(no text)".to_owned()
    } else {
        p.question.trim_end().to_owned()
    };
    if !p.files.is_empty() {
        user.push_str("\nAttached: ");
        user.push_str(&p.files.join(", "));
    }
    let stopped = if p.stopped {
        "\n(This answer was cut short.)"
    } else {
        ""
    };
    format!(
        "<user>\n{user}\n</user>\n<assistant>\n{}{stopped}\n</assistant>\n",
        p.answer.trim_end()
    )
}
/// The start and the end of `s` within `budget` bytes, joined by a marker.
fn shorten(s: &str, budget: usize) -> String {
    const GAP: &str = "\n[... part of this turn was left out to fit ...]\n";
    let room = budget.saturating_sub(GAP.len());
    let head = floor(s, room / 4);
    let tail = ceil(s, s.len() - (room - head));
    format!("{}{GAP}{}", &s[..head], &s[tail..])
}
fn floor(s: &str, mut i: usize) -> usize {
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}
fn ceil(s: &str, mut i: usize) -> usize {
    while !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;
    fn past<'a>(question: &'a str, answer: &'a str) -> Past<'a> {
        Past {
            question,
            files: vec![],
            answer,
            stopped: false,
        }
    }

    #[test]
    fn earlier_turns_come_oldest_first_with_files_and_cut_answers() {
        let mut first = past("What is in it?", "A red square.");
        first.files = vec!["red.png", "notes.txt"];
        let mut second = past("", "Half an ans");
        second.stopped = true;
        let unanswered = past("Lost question", "  ");
        let (text, r) = transcript(&[first, unanswered, second], BUDGET).unwrap();
        assert_eq!(
            r,
            Restored {
                turns: 2,
                omitted: 0
            }
        );
        assert!(text.starts_with(OPENING));
        assert!(!text.contains("Lost question"));
        let a = text
            .find("What is in it?\nAttached: red.png, notes.txt")
            .unwrap();
        let b = text.find("(no text)").unwrap();
        assert!(a < b);
        assert!(text.contains("Half an ans\n(This answer was cut short.)\n</assistant>"));
        assert!(text.ends_with("</earlier-conversation>"));
    }

    #[test]
    fn nothing_to_restore_without_an_answer() {
        assert!(transcript(&[], BUDGET).is_none());
        assert!(transcript(&[past("q", "")], BUDGET).is_none());
    }

    #[test]
    fn the_budget_keeps_the_newest_turns_and_shortens_an_oversized_last_one() {
        let old = "o".repeat(400);
        let new = "n".repeat(400);
        let turns = [past("old", &old), past("new", &new)];
        let (text, r) = transcript(&turns, 600).unwrap();
        assert_eq!(
            r,
            Restored {
                turns: 1,
                omitted: 1
            }
        );
        assert!(text.contains(&new) && !text.contains(&old));
        assert!(text.contains("after 1 older turn left out"));

        // One turn over the budget keeps its start and end, on character boundaries.
        let huge = format!("start{}末尾", "日本".repeat(300));
        let (text, r) = transcript(&[past("q", &huge)], 500).unwrap();
        assert_eq!(
            r,
            Restored {
                turns: 1,
                omitted: 0
            }
        );
        assert!(text.contains("<user>\nq") && text.contains("末尾\n</assistant>"));
        assert!(text.contains("left out to fit ...]"));
        let body = &text[text.find("<user>").unwrap()..text.find("</earlier").unwrap()];
        assert!(body.len() <= 500, "{}", body.len());
    }
}
