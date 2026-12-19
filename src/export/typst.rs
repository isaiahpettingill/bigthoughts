use super::*;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

// User text is data, not Typst source. In particular, never pass through raw
// HTML, # expressions, untrusted links, or code hidden in LaTeX commands.
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn math(s: &mut String, tex: &str, inline: bool) {
    if crate::formula::allowed(tex) && !tex.contains(['#', '$']) {
        let result = tylax::latex_to_typst(&crate::formula::expand_symbols(tex.trim()));
        let converted = result.trim();
        // Tylax wraps top-level AMS environments. Accept only the math payload,
        // never Typst code interpolated from a document.
        let converted = if !inline {
            let inner = converted
                .strip_prefix("#math.equation(block: true, numbering: none)[")
                .and_then(|s| s.strip_suffix(']'))
                .unwrap_or(converted)
                .trim();
            inner
                .strip_prefix('$')
                .and_then(|s| s.strip_suffix('$'))
                .map_or(inner, str::trim)
        } else {
            converted
        };
        if !converted.is_empty()
            && !converted.contains(['#', '$'])
            && (!inline || !converted.contains('\n'))
        {
            let gap = if inline { "" } else { " " };
            let _ = write!(s, "${gap}{converted}{gap}$");
            return;
        }
    }
    let _ = write!(s, "#raw({})", quoted(tex));
}
fn markdown(s: &mut String, source: &str) {
    let mut end = 0;
    for region in crate::math_source::regions(source).0 {
        adjacent_markdown(s, &source[end..region.source.start]);
        let tex = source[region.tex.clone()].trim();
        if region.typst {
            // The exported document may run outside our sandbox.
            if crate::math_source::valid_typst_math(tex) && !tex.contains('#') {
                let gap = if region.inline { "" } else { " " };
                let _ = write!(s, "${gap}{tex}{gap}$");
            } else {
                let _ = write!(s, "#raw({})", quoted(&source[region.source.clone()]));
            }
        } else {
            math(s, tex, region.inline);
        }
        end = region.source.end;
    }
    if end == 0 {
        commonmark(s, source);
    } else {
        adjacent_markdown(s, &source[end..]);
    }
}
fn adjacent_markdown(s: &mut String, source: &str) {
    let leading = source.trim_start_matches([' ', '\t']);
    let body = leading.trim_end_matches([' ', '\t']);
    if leading.len() < source.len() {
        s.push(' ');
    }
    commonmark(s, body);
    if body.len() < leading.len() {
        s.push(' ');
    }
}
fn commonmark(s: &mut String, source: &str) {
    let mut code = false;
    for (ev, range) in Parser::new_ext(
        source,
        Options::ENABLE_MATH
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_TABLES,
    )
    .into_offset_iter()
    {
        match ev {
            Event::InlineMath(tex) => math(s, &tex, true),
            Event::DisplayMath(tex) => math(s, &tex, false),
            Event::Text(t) if code => {
                let _ = writeln!(s, "#raw({}, block: true)", quoted(&t));
            }
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => {
                let _ = write!(s, "#text({})", quoted(&t));
            }
            Event::Code(t) => {
                let _ = write!(s, "#raw({})", quoted(&t));
            }
            Event::Start(Tag::CodeBlock(_)) => code = true,
            Event::End(TagEnd::CodeBlock) => code = false,
            Event::Start(Tag::Strong | Tag::Heading { .. } | Tag::TableHead) => {
                s.push_str("#strong[")
            }
            Event::Start(Tag::Emphasis) => s.push_str("#emph["),
            Event::Start(Tag::Strikethrough) => s.push_str("#strike["),
            Event::End(TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough) => s.push(']'),
            Event::End(TagEnd::Heading(_) | TagEnd::TableHead) => s.push_str("]\n\n"),
            Event::Start(Tag::Item) => s.push_str("\n- "),
            Event::TaskListMarker(done) => s.push_str(if done { "☑ " } else { "☐ " }),
            Event::End(TagEnd::TableCell) => s.push_str("  "),
            Event::End(TagEnd::Paragraph) if range.end < source.trim_end().len() => {
                s.push_str("\n\n")
            }
            Event::End(TagEnd::TableRow | TagEnd::List(_)) => s.push_str("\n\n"),
            Event::HardBreak | Event::SoftBreak => s.push_str("#linebreak()"),
            _ => {}
        }
    }
}
pub(super) fn document(d: &Document) -> String {
    let notes: HashMap<_, _> = d
        .notes
        .iter()
        .map(|n| (n.id.as_str(), n.body.as_str()))
        .collect();
    let mut out = String::from("#set page(margin: 22mm)\n#set text(size: 11pt)\n\n");
    for t in &d.topics {
        let _ = write!(out, "#heading(level: {})[", t.depth + 1);
        if let Some(done) = t.checked {
            out.push_str(if done { "☑ " } else { "☐ " });
        }
        let mut title = String::new();
        markdown(&mut title, &t.title);
        out.push_str(title.trim());
        out.push_str("]\n\n");
        if let Some(label) = t.string("connectorNote") {
            let _ = writeln!(out, "#emph[ #text({}) ]\n", quoted(label));
        }
        if let Some(body) = notes.get(t.id()) {
            markdown(&mut out, body);
            out.push_str("\n\n");
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn math_is_converted_only_outside_code() {
        let mut d = Document::new();
        d.topics[0].title = r"Area $\pi r^2$ and `code $x$`".into();
        d.notes.push(document::Note{id:d.topics[0].id().into(),title:String::new(),body:"# Fish\n\n$$ \\frac{1}{2} \\int_a^b r^2 \\d\\theta $$\n\n**Cost** $x^2$ and `#include`".into()});
        let s = document(&d);
        assert!(s.contains("integral") && s.contains("theta"));
        assert!(
            s.contains("pi") && s.contains("$x^(2)$") && s.contains("$ ") && !s.contains("\\frac")
        );
        assert!(s.contains("#raw(\"code $x$\")"));
    }
}
