use crate::inline;
use eframe::egui::{Vec2, vec2};
use latex_rust::{MathFont, SvgOptions};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

pub fn expand(tex: &str) -> String {
    let mut expanded = String::new();
    let mut rest = tex;
    while let Some((prefix, tail)) = rest.split_once('\\') {
        expanded.push_str(prefix);
        let len = tail.bytes().take_while(u8::is_ascii_alphabetic).count();
        if len == 0 {
            expanded.push('\\');
            let n = tail.chars().next().map_or(0, char::len_utf8);
            expanded.push_str(&tail[..n]);
            rest = &tail[n..];
            continue;
        }
        let (command, suffix) = tail.split_at(len);
        if command == "d" {
            expanded.push_str(r"\mathrm{d}");
        } else if let Some(letter) = inline::greek_alias(command) {
            expanded.push(letter);
        } else {
            expanded.push('\\');
            expanded.push_str(command);
        }
        rest = suffix;
    }
    expanded.push_str(rest);
    expanded
}
pub fn allowed(tex: &str) -> bool {
    tex.len() <= 2048 && tex.matches('\\').count() <= 128 && tex.matches('{').count() <= 128
}
pub type Drawing = (Arc<str>, Vec2);
type Cache = HashMap<(String, bool), Option<Drawing>>;
thread_local! {static CACHE:RefCell<Cache>=RefCell::new(HashMap::new());}
pub fn formula(tex: &str, inline: bool) -> Option<Drawing> {
    if !allowed(tex) {
        return None;
    }
    let key = (tex.to_owned(), inline);
    if let Some(d) = CACHE.with_borrow(|c| c.get(&key).cloned()) {
        return d;
    }
    let drawing = (|| {
        let options = SvgOptions {
            display: !inline,
            font_size_pt: latex_rust::Dim::from_i64(if inline { 13 } else { 17 }),
            color: latex_rust::Color::rgb(255, 255, 255),
        };
        let svg =
            latex_rust::latex_to_svg(&expand(tex), &MathFont::stix_two_math().ok()?, &options)
                .ok()?;
        if svg.len() > 2_000_000 {
            return None;
        }
        let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).ok()?;
        Some((
            Arc::from(svg),
            vec2(tree.size().width(), tree.size().height()),
        ))
    })();
    CACHE.with_borrow_mut(|c| {
        if c.len() >= 96
            || c.values().flatten().map(|(s, _)| s.len()).sum::<usize>() > 8 * 1024 * 1024
        {
            c.clear();
        }
        c.insert(key, drawing.clone());
    });
    drawing
}
#[derive(Clone, Debug)]
pub struct Run {
    pub raw: String,
    pub math: Option<bool>,
    pub style: inline::Style,
    pub link: Option<Arc<str>>,
    pub offset: Vec2,
    pub size: Vec2,
}
#[derive(Clone, Debug)]
pub struct LineBox {
    pub size: Vec2,
    pub runs: Vec<Run>,
}
// Use the same baseline boxes for on-screen text and vector exports. Keep
// source delimiters in the document so editing and conversion stay lossless.
pub fn typeset(
    source: &str,
    font: f32,
    width: f32,
    face: Option<&crate::map_font::Metrics<'_>>,
) -> Option<LineBox> {
    if !source.contains(['$', '\\']) {
        return None;
    }
    typeset_spans(inline::spans(source), font, width, face)
}

pub(crate) fn typeset_spans<'a>(
    spans: impl IntoIterator<Item = inline::Span<'a>>,
    font: f32,
    width: f32,
    face: Option<&crate::map_font::Metrics<'_>>,
) -> Option<LineBox> {
    let mut runs = vec![];
    let mut rows = vec![];
    let mut start = 0;
    let mut x = 0_f32;
    let line_height = font * face.map_or(1.25, |m| m.line_height());
    let mut h = line_height;
    let mut found = false;
    for span in spans {
        if span.text.as_ref() == "\n" {
            rows.push((start, runs.len(), x, h));
            start = runs.len();
            x = 0.;
            h = line_height;
            continue;
        }
        let mut add = |text: &str, math, size: Vec2| {
            if x > 0. && x + size.x > width {
                rows.push((start, runs.len(), x, h));
                start = runs.len();
                x = 0.;
                h = line_height;
            }
            h = h.max(size.y + 2.);
            runs.push(Run {
                raw: text.into(),
                math,
                style: span.style,
                link: span.link.clone(),
                offset: vec2(x, 0.),
                size,
            });
            x += size.x;
        };
        if let Some(inline) = span.math
            && let Some((_, size)) = formula(&span.text, inline)
        {
            found = true;
            let size = size * (font / 16.).min(width / size.x);
            add(&span.text, span.math, size);
        } else {
            for word in span.text.split_inclusive(char::is_whitespace) {
                let w = if span.style.code {
                    word.chars().count() as f32 * 0.58
                } else {
                    face.map_or_else(
                        || word.chars().map(crate::map_font::approx_advance).sum(),
                        |m| m.width(word),
                    ) * if span.style.bold { 1.09 } else { 1. }
                } * font;
                add(word, None, vec2(w, line_height));
            }
        }
    }
    if !found {
        return None;
    }
    rows.push((start, runs.len(), x, h));
    let mut y = 0.;
    let mut widest = 0_f32;
    for (first, last, w, height) in rows {
        widest = widest.max(w);
        for run in &mut runs[first..last] {
            run.offset += vec2((run.size.x - w) / 2., y + height / 2.);
        }
        y += height;
    }
    for run in &mut runs {
        run.offset.y -= y / 2.;
    }
    Some(LineBox {
        size: vec2(widest, y),
        runs,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links_and_styles_survive_formula_layout() {
        let b = typeset(
            r"[*Graphormer*](#go) and [$x^2$](#math) [**bold**](#other)",
            16.,
            200.,
            None,
        )
        .unwrap();
        let link = b.runs.iter().find(|run| run.raw == "Graphormer").unwrap();
        assert_eq!(link.link.as_deref(), Some("#go"));
        assert!(link.style.italic);
        assert_eq!(
            b.runs
                .iter()
                .find(|run| run.math.is_some())
                .unwrap()
                .link
                .as_deref(),
            Some("#math")
        );
        assert!(
            b.runs
                .iter()
                .find(|run| run.raw == "bold")
                .unwrap()
                .style
                .bold
        );
    }
    #[test]
    fn chi_squared_renders_with_and_without_math_delimiters() {
        for title in [
            r"$\chi^2$ tests",
            r"$\Chi^2$ tests",
            r"\Chi^2 tests",
            r"\(\chi^2\) tests",
        ] {
            let box_ =
                typeset(title, 16., 200., None).unwrap_or_else(|| panic!("no math for {title}"));
            assert_eq!(
                box_.runs.iter().filter(|r| r.math.is_some()).count(),
                1,
                "{title}"
            );
            assert!(box_.runs.iter().any(|r| r.raw == "tests"));
        }
        assert!(typeset(r"`\Chi^2` is literal", 16., 200., None).is_none());
    }
    #[test]
    fn inline_and_code() {
        let b = typeset(r"Cost `a$b$` and $\frac{1}{2}$ plus $x^2$", 16., 200., None).unwrap();
        assert_eq!(b.runs.iter().filter(|r| r.math.is_some()).count(), 2);
        assert!(b.size.y > 20.);
        assert!(typeset("`$x$`", 16., 220., None).is_none());
    }
}
