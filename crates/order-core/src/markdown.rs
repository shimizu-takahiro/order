//! Stream stable top-level blocks and replace only the unfinished suffix (ADR 0005).
use pulldown_cmark::{
    html::push_html, CodeBlockKind, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd,
};
use serde::Serialize;
use std::sync::LazyLock;
use syntect::{
    html::{ClassStyle, ClassedHTMLGenerator},
    parsing::SyntaxSet,
    util::LinesWithEndings,
};

#[derive(Clone, Default, Serialize)]
pub struct Markdown {
    pub blocks: Vec<String>,
    pub tail: String,
    #[serde(skip)]
    pending: String,
    #[serde(skip)]
    dirty: bool,
    /// Link reference definitions already committed, so later blocks can use them.
    #[serde(skip)]
    defs: String,
}
fn parser(s: &str) -> Parser<'_> {
    Parser::new_ext(
        s,
        Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH,
    )
}
impl Markdown {
    pub fn push(&mut self, text: &str) {
        self.pending.push_str(text);
        self.dirty = true
    }
    pub fn render(&mut self, finished: bool, mut local_image: impl FnMut(&str) -> Option<String>) {
        if !self.dirty && (!finished || self.pending.is_empty()) {
            return;
        }
        self.dirty = false;
        let mut depth = 0;
        let mut starts = Vec::new();
        let mut defs = Vec::new();
        {
            let mut events = parser(&self.pending).into_offset_iter();
            for (event, range) in events.by_ref() {
                if depth == 0 {
                    // A top-level block always begins a line. Indented code reports its
                    // start after the indent, so slice from the line start to keep it.
                    let line = self.pending[..range.start].rfind('\n').map_or(0, |i| i + 1);
                    starts.push(line)
                }
                match event {
                    Event::Start(_) => depth += 1,
                    Event::End(_) => depth -= 1,
                    _ => {}
                }
            }
            for (_, def) in events.reference_definitions().iter() {
                defs.push(def.span.clone());
            }
        }
        // A trailing partial line can still stop being a heading or list marker.
        // Commit its predecessor only after the new block's first line is complete.
        let commit = if finished {
            self.pending.len()
        } else {
            starts
                .iter()
                .rev()
                .find(|&&start| self.pending[start..].contains('\n'))
                .copied()
                .unwrap_or(0)
        };
        // Blocks are rendered one at a time: carry reference definitions into each,
        // including those that precede the first block or sit between blocks.
        defs.sort_by_key(|r| r.start);
        for span in defs.iter().filter(|r| r.end <= commit || finished) {
            self.defs.push_str(self.pending[span.clone()].trim_end());
            self.defs.push('\n');
        }
        for (index, &start) in starts.iter().enumerate() {
            if start >= commit {
                break;
            }
            let end = starts.get(index + 1).copied().unwrap_or(self.pending.len());
            self.blocks.push(render_block(
                &self.defs,
                &self.pending[start..end],
                true,
                &mut local_image,
            ));
        }
        self.pending.drain(..commit);
        let tail = if finished {
            String::new()
        } else {
            render_block(&self.defs, &self.pending, false, &mut local_image)
        };
        self.tail = tail;
    }
}
fn web_target(s: &str) -> bool {
    url::Url::parse(s).is_ok_and(|u| matches!(u.scheme(), "https" | "http" | "mailto"))
}
fn allowed(link_type: LinkType, dest: &str) -> bool {
    // `<a@b.com>` arrives without its scheme; the HTML writer adds `mailto:`.
    if link_type == LinkType::Email {
        return !dest.contains(['<', '>', '"', ' ', ':']) && dest.contains('@');
    }
    web_target(dest)
}
fn plain(events: &[Event]) -> String {
    let mut text = String::new();
    for e in events {
        if let Event::Text(t) | Event::Code(t) = e {
            text.push_str(t)
        }
    }
    text
}
fn render_block(
    defs: &str,
    block: &str,
    finalized: bool,
    image: &mut impl FnMut(&str) -> Option<String>,
) -> String {
    let joined;
    let source = if defs.is_empty() {
        block
    } else {
        // Definitions produce no output; a blank line keeps them from joining the block.
        joined = format!("{defs}\n{block}");
        &joined
    };
    let mut events = Vec::new();
    let mut links: Vec<bool> = Vec::new();
    let mut iter = parser(source);
    while let Some(event) = iter.next() {
        match event {
            Event::Html(raw) | Event::InlineHtml(raw) => events.push(Event::Text(raw)),
            Event::Start(Tag::Link {
                link_type,
                ref dest_url,
                ..
            }) => {
                // A link inside an allowed link would nest `<a>` elements.
                let allow = allowed(link_type, dest_url) && !links.contains(&true);
                links.push(allow);
                if allow {
                    events.push(event)
                }
            }
            Event::End(TagEnd::Link) => {
                if links.pop() == Some(true) {
                    events.push(event)
                }
            }
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let mut alt = Vec::new();
                let mut depth = 0;
                for inner in iter.by_ref() {
                    match inner {
                        Event::Start(Tag::Image { .. }) => depth += 1,
                        Event::End(TagEnd::Image) if depth == 0 => break,
                        Event::End(TagEnd::Image) => depth -= 1,
                        Event::Html(raw) | Event::InlineHtml(raw) => alt.push(Event::Text(raw)),
                        other => alt.push(other),
                    }
                }
                let label = plain(&alt);
                if web_target(&dest_url) {
                    let text = if label.trim().is_empty() {
                        // Name the link so an image without alt text stays visible.
                        Event::Text(if title.is_empty() {
                            CowStr::Borrowed("image")
                        } else {
                            title.clone()
                        })
                    } else {
                        Event::Text(label.into())
                    };
                    if links.contains(&true) {
                        events.push(text);
                    } else {
                        events.push(Event::Start(Tag::Link {
                            link_type,
                            dest_url,
                            title,
                            id,
                        }));
                        events.push(text);
                        events.push(Event::End(TagEnd::Link));
                    }
                } else if let Some(src) = image(&dest_url) {
                    events.push(Event::Start(Tag::Image {
                        link_type,
                        dest_url: src.into(),
                        title,
                        id,
                    }));
                    events.push(Event::Text(label.into()));
                    events.push(Event::End(TagEnd::Image));
                } else if !label.is_empty() {
                    events.push(Event::Text(label.into()));
                }
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let mut code = String::new();
                for inner in iter.by_ref() {
                    match inner {
                        Event::Text(t) => code.push_str(&t),
                        Event::End(TagEnd::CodeBlock) => break,
                        _ => {}
                    }
                }
                let lang_label = match &kind {
                    CodeBlockKind::Fenced(lang) => lang
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '#' | '.'))
                        .take(24)
                        .collect::<String>(),
                    CodeBlockKind::Indented => String::new(),
                };
                let head = format!(
                    "<div class=\"code-block\"><div class=\"code-head\"><span class=\"code-lang\">{lang_label}</span><button type=\"button\" class=\"copy\">Copy code</button></div>"
                );
                events.push(Event::Html(head.into()));
                let highlighted = match &kind {
                    CodeBlockKind::Fenced(lang) if finalized && !lang.is_empty() => {
                        highlight(&code, lang)
                    }
                    _ => None,
                };
                if let Some(html) = highlighted {
                    events.push(Event::Html(html.into()))
                } else {
                    events.extend([
                        Event::Start(Tag::CodeBlock(kind)),
                        Event::Text(code.into()),
                        Event::End(TagEnd::CodeBlock),
                    ])
                }
                events.push(Event::Html(CowStr::Borrowed("</div>")));
            }
            other => events.push(other),
        }
    }
    let mut html = String::new();
    push_html(&mut html, events.into_iter());
    html
}
/// Larger blocks stay plain: highlighting is line by line and can be slow.
const HIGHLIGHT_BYTES: usize = 64 * 1024;
const HIGHLIGHT_LINES: usize = 2000;
/// Highlight with CSS classes (`hl-` + each scope part, such as `hl-comment`).
/// The page's stylesheet colours them, so contrast is checked in one place.
fn highlight(code: &str, lang: &str) -> Option<String> {
    // bat's syntax set: TypeScript, TSX, TOML, PowerShell, Svelte and more.
    static SYNTAX: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
    if code.len() > HIGHLIGHT_BYTES || code.lines().count() > HIGHLIGHT_LINES {
        return None;
    }
    let token = lang.split_whitespace().next()?.to_ascii_lowercase();
    let token = match token.as_str() {
        "jsonc" | "json5" => "json",
        "zsh" | "shell" | "console" | "shellscript" => "bash",
        "pwsh" | "ps" | "powershell" => "ps1",
        "mts" | "cts" => "ts",
        "mjs" | "cjs" => "js",
        other => other,
    };
    let syntax = SYNTAX.find_syntax_by_token(token)?;
    let mut html = ClassedHTMLGenerator::new_with_class_style(
        syntax,
        &SYNTAX,
        ClassStyle::SpacedPrefixed { prefix: "hl-" },
    );
    for line in LinesWithEndings::from(code) {
        html.parse_html_for_line_which_includes_newline(line).ok()?;
    }
    Some(format!(
        "<pre class=\"highlighted\"><code>{}</code></pre>",
        html.finalize()
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn render(parts: &[&str]) -> String {
        let mut m = Markdown::default();
        for p in parts {
            m.push(p);
            m.render(false, |_| None)
        }
        m.render(true, |_| None);
        assert!(m.tail.is_empty());
        m.blocks.concat()
    }
    #[test]
    fn every_character_boundary_matches_final_blocks() {
        let doc="# Title\n\n日本語 ~~old~~\n\n- [ ] first\n- next\n\n|x|y|\n|---|---|\n|2|3|\n\n```rust\nlet x = \"<hi>\";\n```\n\nlast";
        let expected = render(&[doc]);
        let pieces = doc
            .char_indices()
            .map(|(i, c)| &doc[i..i + c.len_utf8()])
            .collect::<Vec<_>>();
        assert_eq!(render(&pieces), expected);
        for (i, _) in doc.char_indices() {
            assert_eq!(render(&[&doc[..i], &doc[i..]]), expected)
        }
        assert!(expected.contains("<table>") && expected.contains("<span class=\"hl-"));
    }
    #[test]
    fn raw_html_links_and_remote_images() {
        let html=render(&["<script>bad()</script>\n\n[bad](javascript:foo) ![cat](https://example.test/a.png) ![local](file:///private.png)"]);
        assert!(
            html.contains("&lt;script&gt;") && html.contains("href=\"https://example.test/a.png\"")
        );
        assert!(
            !html.contains("<script") && !html.contains("javascript:") && !html.contains("<img")
        );
    }
    #[test]
    fn indented_code_survives_one_shot_and_streaming() {
        let doc = "para\n\n    code line\n    more\n\nafter";
        let expected = render(&[doc]);
        assert!(
            expected.contains("<pre><code>code line\nmore\n</code></pre>"),
            "{expected}"
        );
        let pieces = doc
            .char_indices()
            .map(|(i, c)| &doc[i..i + c.len_utf8()])
            .collect::<Vec<_>>();
        assert_eq!(render(&pieces), expected);
        assert_eq!(
            render(&["    first\n", "    second\n\nx"]),
            render(&["    first\n    second\n\nx"])
        );
    }
    #[test]
    fn links_images_emails_and_reference_definitions() {
        let html = render(&["[![b](https://x.test/b.png)](https://x.test)"]);
        assert_eq!(html.matches("<a ").count(), 1, "{html}");
        let html = render(&["![](https://x.test/a.png)"]);
        assert!(html.contains(">image</a>"), "{html}");
        let html = render(&["mail <a@b.com>"]);
        assert!(html.contains("href=\"mailto:a@b.com\""), "{html}");
        for parts in [
            &["[r]: https://x.test\n\nsee [r]"][..],
            &["[r]: https://x.test\n\n", "see [r]\n\nnext"],
        ] {
            let html = render(parts);
            assert!(html.contains("<a href=\"https://x.test\">r</a>"), "{html}");
        }
    }
    #[test]
    fn highlighted_blocks_use_classes_and_modern_syntaxes() {
        let html = render(&["```ts\nlet a: number = 1; // note\n```\n"]);
        assert!(html.contains("<pre class=\"highlighted\">"), "{html}");
        assert!(
            html.contains("hl-comment") && !html.contains("style="),
            "{html}"
        );
        for (lang, code) in [
            ("tsx", "const a = <div>{x}</div>;"),
            ("toml", "[package]\nname = \"order\""),
            ("powershell", "Get-ChildItem -Path $HOME # list"),
            ("svelte", "<script>let a = 1;</script>"),
            ("ts", "type A = { b: number };"),
        ] {
            assert!(highlight(code, lang).is_some(), "{lang} is not highlighted");
        }
    }
    #[test]
    fn huge_code_blocks_stay_plain() {
        let big = "let a = 1;\n".repeat(HIGHLIGHT_LINES + 1);
        assert!(highlight(&big, "rust").is_none());
        let html = render(&[&format!("```rust\n{big}```\n")]);
        assert!(!html.contains("hl-") && html.contains("let a = 1;"));
    }
}
