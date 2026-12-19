//! BigThoughts inline tags. They are data attributes, not browser HTML.
use eframe::egui::{Align, Color32, TextFormat};
use std::{borrow::Cow, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Name {
    Color,
    Size,
    Sub,
    Super,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tag {
    Color(Color32),
    Size(u16),
    Sub,
    Super,
    Close(Name),
}
impl Tag {
    pub fn name(self) -> Name {
        match self {
            Self::Color(_) => Name::Color,
            Self::Size(_) => Name::Size,
            Self::Sub => Name::Sub,
            Self::Super => Name::Super,
            Self::Close(n) => n,
        }
    }
}
pub(crate) fn tag(source: &str) -> Option<Tag> {
    let body = source
        .trim()
        .strip_prefix('<')?
        .strip_suffix('>')?
        .trim_end();
    match body {
        "sub" => return Some(Tag::Sub),
        "super" | "sup" => return Some(Tag::Super),
        "/sub" => return Some(Tag::Close(Name::Sub)),
        "/super" | "/sup" => return Some(Tag::Close(Name::Super)),
        "/size" => return Some(Tag::Close(Name::Size)),
        "/color" => return Some(Tag::Close(Name::Color)),
        _ => (),
    }
    let (name, value) = body.split_once(char::is_whitespace)?;
    let value = value.trim();
    let value = value
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| value.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .unwrap_or(value);
    match name {
        "color" if value.starts_with('#') || value.bytes().all(|c| c.is_ascii_alphabetic()) => {
            let [r, g, b, a] = value.parse::<csscolorparser::Color>().ok()?.to_rgba8();
            Some(Tag::Color(Color32::from_rgba_unmultiplied(r, g, b, a)))
        }
        "size" => value
            .parse::<u16>()
            .ok()
            .filter(|n| (6..=192).contains(n))
            .map(Tag::Size),
        _ => None,
    }
}
pub(crate) fn has(source: &str) -> bool {
    use pulldown_cmark::{Event, Options};
    ["<color", "<size", "<sub>", "<super>", "<sup>"]
        .iter()
        .any(|s| source.contains(s))
        && events(source, Options::ENABLE_MATH)
            .into_iter()
            .any(|(event, range)| {
                matches!(event, Event::Html(_) | Event::InlineHtml(_))
                    && tag(&source[range]).is_some_and(|t| !matches!(t, Tag::Close(_)))
            })
}

// Pulldown-cmark understands `<color >` but not `<color "red">`. Make
// the opening tag syntactically valid without moving any source offsets.
// The original spelling is used for both interpreting tags and editing.
pub(crate) fn normalized(source: &str) -> Cow<'_, str> {
    use pulldown_cmark::{Event, Options, Parser, Tag as MdTag};
    if !source.contains("<color ") && !source.contains("<size ") {
        return Cow::Borrowed(source);
    }
    let protected: Vec<_> = Parser::new_ext(source, Options::ENABLE_MATH)
        .into_offset_iter()
        .filter_map(|(e, r)| {
            matches!(
                e,
                Event::Code(_)
                    | Event::InlineMath(_)
                    | Event::DisplayMath(_)
                    | Event::Start(MdTag::CodeBlock(_))
            )
            .then_some(r)
        })
        .collect();
    let mut out = None;
    for (at, tail) in source.match_indices('<').map(|(i, _)| (i, &source[i..])) {
        if !(tail.starts_with("<color ") || tail.starts_with("<size "))
            || protected.iter().any(|range| range.contains(&at))
        {
            continue;
        }
        let Some(end) = tail.find('>').filter(|n| *n <= 64) else {
            continue;
        };
        if !matches!(tag(&tail[..=end]), Some(Tag::Size(_) | Tag::Color(_))) {
            continue;
        }
        let start = if tail.starts_with("<size") { 5 } else { 6 };
        out.get_or_insert_with(|| source.as_bytes().to_vec())[at + start..at + end].fill(b' ');
    }
    out.map_or(Cow::Borrowed(source), |data| {
        Cow::Owned(String::from_utf8(data).unwrap())
    })
}
pub(crate) fn events(
    source: &str,
    options: pulldown_cmark::Options,
) -> Vec<(pulldown_cmark::Event<'_>, Range<usize>)> {
    use pulldown_cmark::{Event, Parser};
    let mut input = normalized(source);
    // Shield math before Markdown splits table cells, headings and list items.
    // Equal byte lengths keep task checkboxes and editor positions intact.
    let mut equations = std::collections::HashMap::new();
    if options.contains(pulldown_cmark::Options::ENABLE_MATH) && source.contains(['%', '\\', '$']) {
        let regions =
            if source.contains('|') && options.contains(pulldown_cmark::Options::ENABLE_TABLES) {
                crate::math_source::all(source)
            } else {
                crate::math_source::regions(source).0
            };
        for region in regions {
            if source[region.source.clone()].starts_with('$')
                && !source[region.tex.clone()].contains('|')
            {
                continue;
            }
            let text = &source[region.tex.clone()];
            if text.is_empty() {
                continue;
            }
            let value = pulldown_cmark::CowStr::from(if region.typst {
                format!("%%{text}%%")
            } else {
                text.to_owned()
            });
            equations.insert(region.source.clone(), value);
            let fence = if region.inline { "$" } else { "$$" };
            let placeholder = format!(
                "{fence}{}{fence}",
                "x".repeat(region.source.len() - 2 * fence.len())
            );
            input.to_mut().replace_range(region.source, &placeholder);
        }
    }
    let parsed: Vec<_> = match input {
        Cow::Borrowed(source) => Parser::new_ext(source, options)
            .into_offset_iter()
            .collect(),
        Cow::Owned(adapted) => Parser::new_ext(&adapted, options)
            .into_offset_iter()
            .map(|(e, r)| {
                // The adapter must never change code or TeX snippets.
                let e = match e {
                    Event::Code(text) => Event::Code(recover_literal(
                        text,
                        &source[r.clone()],
                        &adapted[r.clone()],
                    )),
                    Event::Text(text) if text.as_ref() == &adapted[r.clone()] => {
                        Event::Text(source[r.clone()].into())
                    }
                    Event::InlineMath(_) if equations.contains_key(&r) => {
                        Event::InlineMath(equations.remove(&r).unwrap())
                    }
                    Event::DisplayMath(_) if equations.contains_key(&r) => {
                        Event::DisplayMath(equations.remove(&r).unwrap())
                    }
                    Event::InlineMath(text) => Event::InlineMath(recover_literal(
                        text,
                        &source[r.clone()],
                        &adapted[r.clone()],
                    )),
                    Event::DisplayMath(text) => Event::DisplayMath(recover_literal(
                        text,
                        &source[r.clone()],
                        &adapted[r.clone()],
                    )),
                    other => other.into_static(),
                };
                (e, r)
            })
            .collect(),
    };
    if !source.contains('<') {
        return parsed;
    }
    let mut output = Vec::with_capacity(parsed.len());
    for (event, range) in parsed {
        if !matches!(event, Event::Html(_)) {
            output.push((event, range));
            continue;
        }
        let raw = &source[range.clone()];
        let mut from = 0;
        for (start, _) in raw.match_indices('<') {
            let Some(end) = raw[start..]
                .find('>')
                .filter(|i| *i <= 64)
                .map(|i| start + i + 1)
            else {
                continue;
            };
            if start < from || tag(&raw[start..end]).is_none() {
                continue;
            }
            if from < start {
                output.push((
                    Event::Text(raw[from..start].into()),
                    range.start + from..range.start + start,
                ));
            }
            output.push((
                Event::InlineHtml(raw[start..end].into()),
                range.start + start..range.start + end,
            ));
            from = end;
        }
        if from == 0 {
            output.push((event, range));
        } else if from < raw.len() {
            output.push((
                Event::Text(raw[from..].into()),
                range.start + from..range.end,
            ));
        }
    }
    output
}
fn recover_literal<'a>(
    text: pulldown_cmark::CowStr<'_>,
    source: &'a str,
    adapted: &str,
) -> pulldown_cmark::CowStr<'a> {
    if let Some(at) = adapted.find(text.as_ref()) {
        return source[at..at + text.len()].into();
    }
    text.into_string().into()
}

pub(crate) fn apply(style: crate::inline::Style, format: &mut TextFormat, zoom: f32) {
    if let Some(color) = style.color {
        format.color = color;
    }
    if let Some(size) = style.size {
        format.font_id.size = f32::from(size) * zoom;
    }
    if style.script != 0 {
        format.font_id.size *= 0.72;
        format.valign = if style.script < 0 {
            Align::BOTTOM
        } else {
            Align::TOP
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_colors_sizes_and_scripts_restore_the_outer_styles() {
        let text = r#"A <color "red">red <color #00ff00>green</color> <size 48>large<super>2</super></size> red</color> H<sub>2</sub>O"#;
        let spans = crate::inline::spans(text).collect::<Vec<_>>();
        let styled = |s: &str| {
            spans
                .iter()
                .find(|p| p.text.as_ref().trim() == s)
                .unwrap()
                .style
        };
        assert_eq!(styled("red").color, Some(Color32::RED));
        assert_eq!(styled("green").color, Some(Color32::GREEN));
        assert_eq!(styled("large").size, Some(48));
        assert!(
            spans
                .iter()
                .any(|s| s.style.script == 1 && s.style.size == Some(48))
        );
        assert!(
            spans
                .iter()
                .any(|s| s.style.script == -1 && s.style.color.is_none())
        );
        assert!(spans.last().unwrap().style.color.is_none());
    }
    #[test]
    fn a_size_tag_can_wrap_several_lines() {
        let rich = crate::topic_markdown::parse("<size 48>\nLarge text\n</size>").unwrap();
        assert!(rich.0.iter().any(|block| matches!(block,crate::topic_markdown::Block::Line(line) if line.spans.iter().any(|s|s.style.size==Some(48) && s.text.contains("Large text")))));
    }
    #[test]
    fn inline_typst_keeps_original_offsets_in_rich_text() {
        let s = "**µ** % #calc.sqrt(9) % and 50%";
        let parsed = events(s, pulldown_cmark::Options::ENABLE_MATH);
        assert!(parsed.iter().any(|(e,r)| matches!(e,pulldown_cmark::Event::InlineMath(t) if t.as_ref()=="%% #calc.sqrt(9) %%") && &s[r.clone()]=="% #calc.sqrt(9) %"));
    }
    #[test]
    fn markup_leaves_code_and_math_spelling_unchanged() {
        let text = r#"`<color "red">` $\text{<size 48>}$"#;
        assert_eq!(normalized(text), text);
        assert!(
            crate::inline::spans(text)
                .any(|span| span.style.code && span.text.as_ref() == r#"<color "red">"#)
        );
    }
}
