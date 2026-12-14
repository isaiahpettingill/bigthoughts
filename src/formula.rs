use eframe::egui::{Vec2, vec2};
use latex_rust::{MathFont, SvgOptions};
use pulldown_cmark::{Event, Options, Parser};
use std::{cell::RefCell, collections::HashMap, sync::Arc};

pub fn expand(tex: &str) -> String {
    let mut expanded = String::new();
    let mut rest = tex;
    while let Some((prefix, tail)) = rest.split_once(r"\d") {
        expanded.push_str(prefix);
        expanded.push_str(if tail.starts_with(|c: char| c.is_ascii_alphabetic()) {
            r"\d"
        } else {
            r"\mathrm{d}"
        });
        rest = tail;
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
pub fn typeset(source: &str, font: f32, width: f32) -> Option<LineBox> {
    if !source.contains('$') {
        return None;
    }
    let mut runs = vec![];
    let mut rows = vec![];
    let mut start = 0;
    let mut x = 0_f32;
    let mut h = font * 1.25;
    let mut found = false;
    for (i, line) in source.split('\n').enumerate() {
        if i > 0 {
            rows.push((start, runs.len(), x, h));
            start = runs.len();
            x = 0.;
            h = font * 1.25;
        }
        for ev in Parser::new_ext(line, Options::ENABLE_MATH | Options::ENABLE_STRIKETHROUGH) {
            let (raw, math) = match ev {
                Event::InlineMath(s) => (s, Some(true)),
                Event::DisplayMath(s) => (s, Some(false)),
                Event::Text(s) | Event::Code(s) => (s, None),
                _ => continue,
            };
            let mut add = |text: &str, kind: Option<bool>, size: Vec2| {
                if x > 0. && x + size.x > width {
                    rows.push((start, runs.len(), x, h));
                    start = runs.len();
                    x = 0.;
                    h = font * 1.25;
                }
                h = h.max(size.y + 2.);
                runs.push(Run {
                    raw: text.into(),
                    math: kind,
                    offset: vec2(x, 0.),
                    size,
                });
                x += size.x;
            };
            if let Some(inline) = math
                && let Some((_, s)) = formula(&raw, inline)
            {
                found = true;
                let s = s * (font / 16.).min(width / s.x);
                add(&raw, math, s);
            } else {
                for word in raw.split_inclusive(char::is_whitespace) {
                    let w = word
                        .chars()
                        .map(|ch| {
                            if ch.is_whitespace() {
                                0.32
                            } else if ch.is_ascii() {
                                0.56
                            } else {
                                0.96
                            }
                        })
                        .sum::<f32>()
                        * font;
                    add(word, None, vec2(w, font * 1.25));
                }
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
    fn inline_and_code() {
        let b = typeset(r"Cost `a$b$` and $\frac{1}{2}$ plus $x^2$", 16., 200.).unwrap();
        assert_eq!(b.runs.iter().filter(|r| r.math.is_some()).count(), 2);
        assert!(b.size.y > 20.);
        assert!(typeset("`$x$`", 16., 220.).is_none());
    }
}
