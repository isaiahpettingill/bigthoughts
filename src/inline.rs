use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub code: bool,
    pub color: Option<eframe::egui::Color32>,
    pub size: Option<u16>,
    pub script: i8,
}

#[derive(Clone)]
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
    markup: Vec<crate::markup::Tag>,
}
impl Inline {
    pub fn span<'a>(
        &mut self,
        event: Event<'a>,
        tag: Option<crate::markup::Tag>,
    ) -> Option<Span<'a>> {
        use crate::markup::Tag as Mark;
        if let Some(tag) = tag {
            if let Mark::Close(name) = tag {
                if let Some(i) = self.markup.iter().rposition(|t| t.name() == name) {
                    self.markup.remove(i);
                }
            } else if self.markup.len() < 48 {
                self.markup.push(tag);
            }
            return None;
        }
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
                    Event::Text(s) | Event::InlineHtml(s) | Event::Html(s) => (s, false, None),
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
                        color: self.markup.iter().rev().find_map(|t| {
                            if let Mark::Color(c) = t {
                                Some(*c)
                            } else {
                                None
                            }
                        }),
                        size: self.markup.iter().rev().find_map(|t| {
                            if let Mark::Size(n) = t {
                                Some(*n)
                            } else {
                                None
                            }
                        }),
                        script: self
                            .markup
                            .iter()
                            .rev()
                            .find_map(|t| match t {
                                Mark::Sub => Some(-1),
                                Mark::Super => Some(1),
                                _ => None,
                            })
                            .unwrap_or(0),
                    },
                });
            }
        }
        None
    }
}

// Common uppercase Greek aliases that plain TeX spells as literal letters.
pub(crate) fn greek_alias(name: &str) -> Option<char> {
    Some(match name {
        "Alpha" => 'Α',
        "Beta" => 'Β',
        "Epsilon" => 'Ε',
        "Zeta" => 'Ζ',
        "Eta" => 'Η',
        "Iota" => 'Ι',
        "Kappa" => 'Κ',
        "Mu" => 'Μ',
        "Nu" => 'Ν',
        "Omicron" => 'Ο',
        "Rho" => 'Ρ',
        "Tau" => 'Τ',
        "Chi" => 'Χ',
        _ => return None,
    })
}

const OPTIONS: Options = Options::ENABLE_STRIKETHROUGH.union(Options::ENABLE_MATH);
fn plain_math(line: &str) -> Option<String> {
    if !line.contains('\\') || line.len() > 16_384 {
        return None;
    }
    let protected: Vec<_> = Parser::new_ext(line, OPTIONS)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(
                event,
                Event::Code(_)
                    | Event::InlineMath(_)
                    | Event::DisplayMath(_)
                    | Event::InlineHtml(_)
                    | Event::Html(_)
                    | Event::Start(Tag::CodeBlock(_) | Tag::Link { .. } | Tag::Image { .. })
            )
            .then_some(range)
        })
        .collect();
    let escaped = |at: usize| line[..at].bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1;
    let mut out = String::new();
    let mut from = 0;
    for (at, _) in line.match_indices('\\') {
        if at < from || escaped(at) || protected.iter().any(|r| r.contains(&at)) {
            continue;
        }
        let tail = &line[at + 1..];
        let matched = if let Some(body) = tail.strip_prefix('(') {
            body.match_indices(r"\)")
                .find(|(n, _)| !escaped(at + 2 + n))
                .map(|(n, _)| (at + 2 + n + 2, &body[..n]))
        } else {
            // Keep ordinary backslashes and paths literal. Recognize only a Greek
            // control word with an explicit superscript/subscript in bare text.
            let n = tail.bytes().take_while(u8::is_ascii_alphabetic).count();
            let name = &tail[..n];
            let greek = greek_alias(name).is_some()
                || matches!(
                    name,
                    "alpha"
                        | "beta"
                        | "gamma"
                        | "delta"
                        | "epsilon"
                        | "zeta"
                        | "eta"
                        | "theta"
                        | "iota"
                        | "kappa"
                        | "lambda"
                        | "mu"
                        | "nu"
                        | "xi"
                        | "pi"
                        | "rho"
                        | "sigma"
                        | "tau"
                        | "upsilon"
                        | "phi"
                        | "chi"
                        | "psi"
                        | "omega"
                        | "Gamma"
                        | "Delta"
                        | "Theta"
                        | "Lambda"
                        | "Xi"
                        | "Pi"
                        | "Sigma"
                        | "Upsilon"
                        | "Phi"
                        | "Psi"
                        | "Omega"
                );
            if !greek
                || line[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || c == '/' || c == ':' || c == '\\')
            {
                continue;
            }
            let mut end = n;
            while let Some(script) = tail[end..].strip_prefix(['^', '_']) {
                let size = if let Some(group) = script.strip_prefix('{') {
                    group.find('}').map_or(0, |n| n + 2)
                } else {
                    script
                        .as_bytes()
                        .first()
                        .filter(|b| b.is_ascii_alphanumeric())
                        .map_or(0, |_| 1)
                };
                if size == 0 {
                    break;
                }
                end += 1 + size;
            }
            (end > n).then(|| (at + 1 + end, &line[at..at + 1 + end]))
        };
        let Some((end, math)) = matched else {
            continue;
        };
        let math = math.trim();
        if math.is_empty()
            || math.contains('$')
            || protected.iter().any(|r| r.start < end && r.end > at)
        {
            continue;
        }
        out.push_str(&line[from..at]);
        out.push('$');
        out.push_str(math);
        out.push('$');
        from = end;
    }
    if from == 0 {
        return None;
    }
    out.push_str(&line[from..]);
    Some(out)
}

pub fn spans(source: &str) -> impl Iterator<Item = Span<'_>> {
    let mut end = 0;
    let mut parts = Vec::new();
    for region in crate::math_source::regions(source)
        .0
        .into_iter()
        .filter(|r| !r.inline)
    {
        if end < region.source.start {
            parts.push((end..region.source.start, None));
        }
        end = region.source.end;
        parts.push((region.source.clone(), Some(region)));
    }
    if end < source.len() {
        parts.push((end..source.len(), None));
    }
    parts.into_iter().flat_map(
        move |(range, region)| -> Box<dyn Iterator<Item = Span<'_>>> {
            if let Some(region) = region {
                let input = region.render_source(source);
                let math = input.as_ref().map(|_| region.inline);
                let text = match input {
                    Some(std::borrow::Cow::Owned(s)) => s.into(),
                    Some(std::borrow::Cow::Borrowed(s)) => s.into(),
                    None => (&source[range]).into(),
                };
                Box::new(std::iter::once(Span {
                    text,
                    style: Style::default(),
                    link: None,
                    math,
                }))
            } else {
                Box::new(plain_spans(&source[range]))
            }
        },
    )
}

fn inline_markdown(line: &str) -> Option<String> {
    let mut prepared = String::new();
    let mut end = 0;
    for region in crate::math_source::regions(line)
        .0
        .into_iter()
        .filter(|r| r.inline)
    {
        let Some(tex) = region
            .render_source(line)
            .filter(|s| !s.is_empty() && !s.contains('$'))
        else {
            continue;
        };
        prepared.push_str(&line[end..region.source.start]);
        prepared.push('$');
        prepared.push_str(&tex);
        prepared.push('$');
        end = region.source.end;
    }
    if end == 0 {
        return plain_math(line);
    }
    prepared.push_str(&line[end..]);
    Some(plain_math(&prepared).unwrap_or(prepared))
}

fn plain_spans(source: &str) -> impl Iterator<Item = Span<'_>> {
    let mut inline = Inline::default();
    // Preserve explicit blank lines in plain topic titles.
    source
        .split('\n')
        .enumerate()
        .flat_map(|(i, line)| {
            fn events(text: &str) -> Vec<(Event<'_>, Option<crate::markup::Tag>)> {
                crate::markup::events(text, OPTIONS)
                    .into_iter()
                    .map(|(event, range)| {
                        let tag = matches!(&event, Event::InlineHtml(_) | Event::Html(_))
                            .then(|| crate::markup::tag(&text[range]))
                            .flatten();
                        (event, tag)
                    })
                    .collect()
            }
            let events: Vec<_> = match inline_markdown(line) {
                Some(normalized) => events(&normalized)
                    .into_iter()
                    .map(|(e, t)| (e.into_static(), t))
                    .collect(),
                None => events(line),
            };
            (i != 0)
                .then_some((Event::HardBreak, None))
                .into_iter()
                .chain(events)
        })
        .filter_map(move |(event, tag)| inline.span(event, tag))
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
