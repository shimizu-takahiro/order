use anyhow::{ensure, Context, Result};
use html5ever::{
    tokenizer::{
        states::RawKind, BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer,
    },
    LocalName,
};
use std::cell::RefCell;

const MAX_CHARS: usize = 4000;

#[derive(Default)]
struct Excerpt {
    text: String,
    chars: usize,
    separator: Option<char>,
    truncated: bool,
}

impl Excerpt {
    fn push(&mut self, input: &str, keep_lines: bool) {
        for c in input.chars() {
            if self.truncated {
                break;
            }
            if keep_lines && matches!(c, '\r' | '\n') {
                self.separator = Some('\n');
            } else if c.is_whitespace() {
                self.separator.get_or_insert(' ');
            } else if !c.is_control()
                && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            {
                if self.chars == MAX_CHARS {
                    self.truncated = true;
                    self.text.pop();
                    self.text.push('…');
                    break;
                }
                if let Some(separator) = self.separator.take() {
                    if !self.text.is_empty() && self.chars + 1 < MAX_CHARS {
                        self.text.push(separator);
                        self.chars += 1;
                    }
                }
                self.text.push(c);
                self.chars += 1;
            }
        }
    }
}

struct Skipped {
    name: LocalName,
    depth: usize,
}

#[derive(Default)]
struct HtmlExcerpt {
    text: Excerpt,
    skipped: Option<Skipped>,
}

impl HtmlExcerpt {
    fn tag(&mut self, tag: Tag) -> TokenSinkResult<()> {
        use TokenSinkResult::{Continue, Plaintext, RawData};
        let name: &str = tag.name.as_ref();
        let opening = tag.kind == TagKind::StartTag;
        let empty_foreign = tag.self_closing && matches!(name, "svg" | "math");
        // Even inside a skipped element, enter the raw-text state for
        // scripts and styles so their contents cannot look like end tags.
        let mode = if opening {
            match name {
                "script" => RawData(RawKind::ScriptData),
                "title" | "textarea" => RawData(RawKind::Rcdata),
                "style" | "iframe" | "noscript" | "noembed" | "noframes" | "xmp" => {
                    RawData(RawKind::Rawtext)
                }
                "plaintext" => Plaintext,
                _ => Continue,
            }
        } else {
            Continue
        };
        if let Some(skipped) = &mut self.skipped {
            let skipped_name: &str = skipped.name.as_ref();
            if skipped.name == tag.name {
                if opening && !empty_foreign {
                    skipped.depth += 1;
                } else if !opening {
                    skipped.depth -= 1;
                }
            }
            if skipped.depth == 0 || (opening && name == "body" && skipped_name == "head") {
                self.skipped = None;
            }
            return mode;
        }
        let ignored = matches!(
            name,
            "head" | "template" | "svg" | "math" | "picture" | "object"
        );
        let void = matches!(
            name,
            "area"
                | "base"
                | "br"
                | "col"
                | "embed"
                | "hr"
                | "img"
                | "input"
                | "link"
                | "meta"
                | "param"
                | "source"
                | "track"
                | "wbr"
        );
        let hidden = tag.attrs.iter().any(|attr| {
            let name: &str = attr.name.local.as_ref();
            name == "hidden"
        });
        if opening && (!matches!(mode, Continue) || (ignored || hidden) && !void && !empty_foreign)
        {
            self.skipped = Some(Skipped {
                name: tag.name,
                depth: 1,
            });
        } else if matches!(
            name,
            "address"
                | "article"
                | "aside"
                | "blockquote"
                | "br"
                | "dd"
                | "details"
                | "div"
                | "dt"
                | "figcaption"
                | "footer"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "header"
                | "hr"
                | "li"
                | "main"
                | "nav"
                | "p"
                | "pre"
                | "section"
                | "summary"
                | "tr"
        ) {
            self.text.separator = Some('\n');
        } else if matches!(name, "td" | "th") {
            self.text.separator.get_or_insert(' ');
        }
        mode
    }
}

#[derive(Default)]
struct Sink(RefCell<HtmlExcerpt>);

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut html = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) => return html.tag(tag),
            Token::CharacterTokens(text) if html.skipped.is_none() => html.text.push(&text, false),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

pub(super) fn extract(body: &[u8], html: bool) -> Result<String> {
    let content = std::str::from_utf8(body)
        .context("The page does not use UTF-8 text")?
        .trim_start_matches('\u{feff}');
    let text = if html {
        let input = BufferQueue::default();
        input.push_back(content.into());
        let tokenizer = Tokenizer::new(Sink::default(), Default::default());
        let _ = tokenizer.feed(&input);
        tokenizer.end();
        tokenizer.sink.0.into_inner().text.text
    } else {
        let mut excerpt = Excerpt::default();
        excerpt.push(content, true);
        excerpt.text
    };
    ensure!(!text.is_empty(), "No visible page text was found");
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_entities_and_visible_text_without_loading_assets() {
        let html = b"<!doctype html><head><title>Hidden title</title></head><body>\
            <h1>Fish &amp; chips</h1><!-- comment -->\
            <script>let x = '<p>inert</p>';</script>\
            <style>p::before {content: '<p>hidden</p>'}</style>\
            <div hidden><div>hidden</div><p>also hidden</p></div>\
            <template><p>template</p></template><svg><svg/></svg>\
            <p>Hello&nbsp;<span>world</span><img src='https://example.com/image' onerror='x'>\
            <br>Next &lt;thing&gt;</p>";
        assert_eq!(
            extract(html, true).unwrap(),
            "Fish & chips\nHello world\nNext <thing>"
        );
        assert!(extract(b"<script>hidden</script>", true).is_err());
    }

    #[test]
    fn plain_text_keeps_line_boundaries_and_has_a_unicode_character_limit() {
        assert_eq!(
            extract(b"  First \r\n  Second  ", false).unwrap(),
            "First\nSecond"
        );
        let content = "あ".repeat(MAX_CHARS + 1);
        let excerpt = extract(content.as_bytes(), false).unwrap();
        assert_eq!(excerpt.chars().count(), MAX_CHARS);
        assert!(excerpt.ends_with('…'));
        assert!(extract(&[0xff], true).is_err());
    }
}
