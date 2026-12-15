use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub code: bool,
}

pub struct Span<'a> {
    pub text: CowStr<'a>,
    pub style: Style,
    pub link: Option<Arc<str>>,
    pub math: Option<bool>,
}

#[derive(Default)]
pub struct Inline {
    bold: usize,
    italic: usize,
    strike: usize,
    underline: usize,
    link: Option<Arc<str>>,
}
impl Inline {
    pub fn span<'a>(&mut self, event: Event<'a>) -> Option<Span<'a>> {
        match event {
            Event::Start(Tag::Strong) => self.bold += 1,
            Event::End(TagEnd::Strong) => self.bold = self.bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => self.italic += 1,
            Event::End(TagEnd::Emphasis) => self.italic = self.italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => self.strike += 1,
            Event::End(TagEnd::Strikethrough) => self.strike = self.strike.saturating_sub(1),
            Event::InlineHtml(s) if s.eq_ignore_ascii_case("<u>") => self.underline += 1,
            Event::InlineHtml(s) if s.eq_ignore_ascii_case("</u>") => {
                self.underline = self.underline.saturating_sub(1)
            }
            Event::Start(Tag::Link { dest_url, .. }) if !dest_url.is_empty() => {
                self.link = Some(Arc::from(dest_url.as_ref()))
            }
            Event::End(TagEnd::Link) => self.link = None,
            event => {
                let (text, code, math) = match event {
                    Event::HardBreak | Event::SoftBreak => ("\n".into(), false, None),
                    Event::Text(s) | Event::InlineHtml(s) => (s, false, None),
                    Event::Code(s) => (s, true, None),
                    Event::InlineMath(s) => (s, false, Some(true)),
                    Event::DisplayMath(s) => (s, false, Some(false)),
                    _ => return None,
                };
                return Some(Span {
                    text,
                    math,
                    link: self.link.clone(),
                    style: Style {
                        bold: self.bold > 0,
                        italic: self.italic > 0,
                        strike: self.strike > 0,
                        underline: self.underline > 0,
                        code,
                    },
                });
            }
        }
        None
    }
}

pub fn spans(source: &str) -> impl Iterator<Item = Span<'_>> {
    let mut inline = Inline::default();
    // Preserve explicit blank lines in plain topic titles.
    source
        .split('\n')
        .enumerate()
        .flat_map(|(i, line)| {
            (i != 0)
                .then_some(Event::HardBreak)
                .into_iter()
                .chain(Parser::new_ext(
                    line,
                    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_MATH,
                ))
        })
        .filter_map(move |event| inline.span(event))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_combine_with_nested_and_surrounding_styles() {
        let spans: Vec<_> =
            spans("**[*styled*](#target)** [~~struck~~ `code`](https://example.com) plain")
                .collect();
        let styled = spans
            .iter()
            .find(|span| span.text.as_ref() == "styled")
            .unwrap();
        assert!(styled.style.bold && styled.style.italic);
        assert_eq!(styled.link.as_deref(), Some("#target"));
        let struck = spans
            .iter()
            .find(|span| span.text.as_ref() == "struck")
            .unwrap();
        assert!(struck.style.strike);
        let code = spans
            .iter()
            .find(|span| span.text.as_ref() == "code")
            .unwrap();
        assert!(code.style.code);
        assert_eq!(code.link.as_deref(), Some("https://example.com"));
        assert!(spans.last().unwrap().link.is_none());
        assert_eq!(spans.last().unwrap().style, Style::default());
    }
}
