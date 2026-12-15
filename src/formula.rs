use crate::inline;
use eframe::egui::{Vec2, vec2};
use latex_rust::{MathFont, SvgOptions};
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{Arc, OnceLock},
};

pub fn expand(tex: &str) -> String {
    expand_tex(tex, true, false)
}
pub fn expand_symbols(tex: &str) -> String {
    expand_tex(tex, false, false)
}

// latex-rust lexes a text group with the same tokenizer as the surrounding
// math. Escape its literal punctuation before parsing; leave every actual
// subscript and alignment tab outside of the group untouched.
fn text_group(input: &str, for_renderer: bool) -> Option<(usize, String)> {
    let tail = input.trim_start();
    let body = tail.strip_prefix('{')?;
    let mut chars = body.char_indices();
    let mut depth = 1;
    let mut cooked = String::from("{");
    while let Some((index, c)) = chars.next() {
        match c {
            '\\' => {
                cooked.push(c);
                cooked.push(chars.next()?.1);
            }
            '{' => {
                depth += 1;
                cooked.push(c);
            }
            '}' => {
                depth -= 1;
                cooked.push(c);
                if depth == 0 {
                    return Some((input.len() - body.len() + index + 1, cooked));
                }
            }
            '_' | '&' | '%' | '#' | '$' => {
                cooked.push('\\');
                cooked.push(c);
            }
            '^' if for_renderer => cooked.push_str(r"\^"),
            '^' => cooked.push_str(r"\textasciicircum{}"),
            '\n' | '\t' | '\r' => {
                if !cooked.ends_with(' ') {
                    cooked.push(' ');
                }
            }
            _ => cooked.push(c),
        }
    }
    None
}

fn expand_tex(tex: &str, normalize_environments: bool, for_renderer: bool) -> String {
    let mut expanded = String::new();
    let mut rest = tex;
    // The renderer knows the unstarred AMS environments. Mark their rows
    // unnumbered without changing the original source or the column layout.
    let mut envs: Vec<(&str, bool, bool, bool)> = vec![];
    while let Some((prefix, tail)) = rest.split_once('\\') {
        expanded.push_str(prefix);
        if !prefix.trim().is_empty()
            && let Some(row) = envs.last_mut()
        {
            row.2 = true;
        }
        let len = tail.bytes().take_while(u8::is_ascii_alphabetic).count();
        if len == 0 {
            if tail.starts_with('\\')
                && let Some((_, star, has_text, tagged)) = envs.last_mut()
            {
                if *star && !*tagged {
                    expanded.push_str(r"\notag");
                }
                *has_text = false;
                *tagged = false;
            }
            expanded.push('\\');
            let n = tail.chars().next().map_or(0, char::len_utf8);
            expanded.push_str(&tail[..n]);
            rest = &tail[n..];
            continue;
        }
        let (command, suffix) = tail.split_at(len);
        if matches!(command, "text" | "mbox" | "intertext" | "operatorname")
            && let Some((consumed, group)) = text_group(suffix, for_renderer)
        {
            if let Some(row) = envs.last_mut() {
                row.2 = true;
            }
            expanded.push('\\');
            expanded.push_str(command);
            expanded.push_str(&group);
            rest = &suffix[consumed..];
            continue;
        }
        if normalize_environments
            && matches!(command, "begin" | "end")
            && let Some((name, consumed)) = crate::math_source::environment(suffix)
        {
            let (base, star) =
                crate::math_source::backend_environment(name).unwrap_or((name, false));
            if command == "begin" {
                if let Some(row) = envs.last_mut() {
                    row.2 = true;
                }
                envs.push((name, star, false, false));
            } else if let Some((began, star, has_text, tagged)) = envs.pop()
                && began == name
                && star
                && has_text
                && !tagged
            {
                expanded.push_str(r"\notag");
            }
            expanded.push('\\');
            expanded.push_str(command);
            expanded.push('{');
            expanded.push_str(base);
            expanded.push('}');
            rest = &suffix[consumed..];
            continue;
        }
        if let Some(row) = envs.last_mut() {
            if command == "cr" {
                if row.1 && !row.3 {
                    expanded.push_str(r"\notag");
                }
                row.2 = false;
                row.3 = false;
            } else {
                row.2 = true;
                row.3 |= matches!(command, "tag" | "notag" | "nonumber");
            }
        }
        if command == "d" {
            expanded.push_str(r"\mathrm{d}");
        } else if command == "bighat" {
            expanded.push_str(r"\widehat");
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
    tex.len() <= crate::math_source::MAX_TEX_BYTES
        && tex.matches('\\').count() <= 512
        && tex.matches('{').count() <= 512
        && tex.matches('&').count() <= 256
        && tex.matches(r"\\").count() <= 96
}
#[derive(Clone, Debug)]
pub struct Drawing {
    pub svg: Arc<str>,
    pub size: Vec2,
    pub ascent: f32,
}
type Cache = HashMap<(String, bool), Option<Drawing>>;
static MATH_FONT: OnceLock<Option<MathFont>> = OnceLock::new();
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
        let ast = latex_rust::parse(&expand_tex(tex, true, true)).ok()?;
        let font = MATH_FONT
            .get_or_init(|| MathFont::stix_two_math().ok())
            .as_ref()?;
        let style = if inline {
            latex_rust::MathStyle::Text
        } else {
            latex_rust::MathStyle::Display
        };
        let layout =
            latex_rust::layout_with_em_size_pt(&ast, font, style, &options.font_size_pt).ok()?;
        let svg = latex_rust::render_svg(&layout, font, &options).ok()?;
        if svg.len() > 2_000_000 {
            return None;
        }
        let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).ok()?;
        let size = vec2(tree.size().width(), tree.size().height());
        let ratio = &layout.height / &(&layout.height + &layout.depth);
        let ascent = (f32::from_bits(ratio.to_ieee32_bits()) * size.y).clamp(0., size.y);
        (ascent.is_finite()).then(|| Drawing {
            svg: Arc::from(svg),
            size,
            ascent,
        })
    })();
    CACHE.with_borrow_mut(|c| {
        if c.len() >= 96
            || c.values().flatten().map(|d| d.svg.len()).sum::<usize>() > 8 * 1024 * 1024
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
pub(crate) type TextWidth<'a> = dyn Fn(&str, f32, inline::Style) -> f32 + 'a;
// Use the same baseline boxes for on-screen text and vector exports. Keep
// source delimiters in the document so editing and conversion stay lossless.
pub fn typeset(
    source: &str,
    font: f32,
    width: f32,
    face: Option<&crate::map_font::Metrics<'_>>,
) -> Option<LineBox> {
    if !source.contains(['$', '\\', '%']) {
        return None;
    }
    typeset_measured(source, font, width, face, None)
}
pub(crate) fn typeset_measured(
    source: &str,
    font: f32,
    width: f32,
    face: Option<&crate::map_font::Metrics<'_>>,
    measure: Option<&TextWidth<'_>>,
) -> Option<LineBox> {
    if !source.contains(['$', '\\', '%']) {
        return None;
    }
    typeset_shaped(inline::spans(source), font, width, face, measure)
}

pub(crate) fn typeset_spans<'a>(
    spans: impl IntoIterator<Item = inline::Span<'a>>,
    font: f32,
    width: f32,
    face: Option<&crate::map_font::Metrics<'_>>,
) -> Option<LineBox> {
    typeset_shaped(spans, font, width, face, None)
}

pub(crate) fn typeset_shaped<'a>(
    spans: impl IntoIterator<Item = inline::Span<'a>>,
    font: f32,
    width: f32,
    face: Option<&crate::map_font::Metrics<'_>>,
    measure: Option<&TextWidth<'_>>,
) -> Option<LineBox> {
    let text_width = |text: &str, style: inline::Style| {
        if let Some(m) = measure {
            return m(text, font, style);
        }
        if style.code {
            return text.chars().count() as f32 * font * 0.58;
        }
        let em = face.map_or_else(
            || {
                text.chars()
                    .map(|c| match c {
                        ',' | '.' | ':' | ';' | '!' | '\'' => 0.27,
                        'i' | 'l' | 'I' => 0.31,
                        'm' | 'w' | 'M' | 'W' => 0.79,
                        _ => crate::map_font::approx_advance(c),
                    })
                    .sum()
            },
            |m| m.width(text),
        );
        em * font * if style.bold { 1.09 } else { 1. }
    };
    let mut runs: Vec<Run> = vec![];
    let mut rows = vec![];
    let mut start = 0;
    let mut x = 0_f32;
    let line_height = font * face.map_or(1.25, |m| m.line_height());
    let mut h = line_height;
    let mut found = false;
    let mut breaks_after_display = false;
    for span in spans {
        if span.text.as_ref() == "\n" {
            if std::mem::take(&mut breaks_after_display) {
                continue;
            }
            rows.push((start, runs.len(), x, h));
            start = runs.len();
            x = 0.;
            h = line_height;
            continue;
        }
        breaks_after_display = false;
        if span.math == Some(false)
            && let Some(drawing) = formula(&span.text, false)
        {
            if runs.len() > start {
                rows.push((start, runs.len(), x, h));
            }
            let size = drawing.size * (font / 16.).min(width / drawing.size.x);
            let index = runs.len();
            runs.push(Run {
                raw: span.text.into_string(),
                math: span.math,
                style: span.style,
                link: span.link,
                offset: Vec2::ZERO,
                size,
            });
            rows.push((index, index + 1, size.x, size.y + 4.));
            found = true;
            breaks_after_display = true;
            start = runs.len();
            x = 0.;
            h = line_height;
            continue;
        }
        if let Some(inline) = span.math
            && let Some(drawing) = formula(&span.text, inline)
        {
            let size = drawing.size * (font / 16.).min(width / drawing.size.x);
            if x > 0. && x + size.x > width {
                rows.push((start, runs.len(), x, h));
                start = runs.len();
                x = 0.;
                h = line_height;
            }
            h = h.max(size.y + 2.);
            runs.push(Run {
                raw: span.text.into_string(),
                math: span.math,
                style: span.style,
                link: span.link.clone(),
                offset: vec2(x, 0.),
                size,
            });
            x += size.x;
            found = true;
        } else {
            for word in span.text.split_inclusive(char::is_whitespace) {
                // Keep prose contiguous. Measuring and centering each word separately
                // inserts a visible artificial gap at every word boundary.
                if runs.len() > start
                    && let Some(previous) = runs.last_mut()
                    && previous.math.is_none()
                    && previous.style == span.style
                    && previous.link == span.link
                    && previous.raw.len() + word.len() <= 2048
                {
                    let old_len = previous.raw.len();
                    previous.raw.push_str(word);
                    let w = text_width(&previous.raw, span.style);
                    let new_x = x - previous.size.x + w;
                    if new_x <= width {
                        previous.size.x = w;
                        x = new_x;
                        continue;
                    }
                    previous.raw.truncate(old_len);
                }
                let w = text_width(word, span.style);
                if x > 0. && x + w > width {
                    rows.push((start, runs.len(), x, h));
                    start = runs.len();
                    x = 0.;
                    h = line_height;
                    if word.trim().is_empty() {
                        continue;
                    }
                }
                runs.push(Run {
                    raw: word.to_owned(),
                    math: None,
                    style: span.style,
                    link: span.link.clone(),
                    offset: vec2(x, 0.),
                    size: vec2(w, line_height),
                });
                x += w;
            }
        }
    }
    if !found {
        return None;
    }
    if start < runs.len() || !breaks_after_display {
        rows.push((start, runs.len(), x, h));
    }
    let mut y = 0.;
    let mut widest = 0_f32;
    for (first, last, w, height) in rows {
        widest = widest.max(w);
        let line = &mut runs[first..last];
        if line.len() <= 1 {
            for run in line {
                run.offset += vec2((run.size.x - w) / 2., y + height / 2.);
            }
            y += height;
            continue;
        }
        let ascent = |run: &Run| {
            run.math
                .and_then(|i| formula(&run.raw, i))
                .map_or((run.size.y / 2. + font * 0.33).min(run.size.y), |d| {
                    d.ascent * run.size.y / d.size.y
                })
        };
        let (above, below) = line.iter().fold((0_f32, 0_f32), |(a, d), r| {
            let top = ascent(r);
            (a.max(top), d.max(r.size.y - top))
        });
        let height = height.max(above + below);
        let baseline = y + (height - above - below) / 2. + above;
        for run in line {
            run.offset += vec2(
                (run.size.x - w) / 2.,
                baseline - ascent(run) + run.size.y / 2.,
            );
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
    fn text_groups_render_categorical_identifiers_without_changing_math_subscripts() {
        let expr = r"\hat y = \beta_0 + \beta_1 x_{\text{is_fish}}";
        assert_eq!(
            expand(expr),
            r"\hat y = \beta_0 + \beta_1 x_{\text{is\_fish}}"
        );
        let drawing = formula(expr, true).unwrap();
        assert_eq!(drawing.svg, formula(&expand(expr), true).unwrap().svg);
        let title = format!("Given categorical variable `is_fish`, we get an lm with ${expr}$");
        let box_ = typeset(&title, 16., 220., None).unwrap();
        assert_eq!(
            box_.runs
                .iter()
                .filter(|run| run.math == Some(true))
                .count(),
            1
        );
        assert!(formula(r"\text{50% & #1 ^ score}", true).is_some());
        assert!(
            formula(
                r"\begin{cases}1 & \text{is_fish} \\ 0 & \text{otherwise}\end{cases}",
                false
            )
            .is_some()
        );
    }
    #[test]
    fn bighat_uses_the_stretching_widehat_accent() {
        let wide = formula(r"\widehat{ABC}", true).unwrap();
        let big = formula(r"\bighat{ABC}", true).unwrap();
        assert_eq!(big.svg, wide.svg);
        assert_eq!(expand_symbols(r"\bighat{ABC}"), r"\widehat{ABC}");
        assert!(typeset(r"Estimate $\bighat{ABC}$", 16., 200., None).is_some());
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
            assert!(box_.runs.iter().any(|r| r.raw.trim() == "tests"));
        }
        assert!(typeset(r"`\Chi^2` is literal", 16., 200., None).is_none());
    }
    #[test]
    fn ams_environments_and_nested_arrays_render_as_display_math() {
        let align = r"\begin{align*}
\operatorname{Var}(X) &= \mathbb{E}[X^2] - \mu^2 \\
                      &= \sigma^2
\end{align*}";
        let title = format!("Variance\n{align}\nTwo formulas");
        let b = typeset(&title, 16., 300., None).unwrap();
        let eq = b.runs.iter().find(|r| r.math == Some(false)).unwrap();
        assert!(eq.raw.contains(r"\begin{align*}"));
        assert!(eq.offset.y > b.runs.first().unwrap().offset.y);
        assert!(eq.offset.y < b.runs.last().unwrap().offset.y);
        let numbered = align.replace("align*", "align");
        assert!(formula(align, false).unwrap().size.x < formula(&numbered, false).unwrap().size.x);
        for tex in [
            r"\begin{gather*}x^2 + y^2 = 1 \\ x,y\in\mathbb{R}\end{gather*}",
            r"\begin{multline*} a+b+c+d \\ {} +e+f \end{multline*}",
            r"\begin{equation*}\frac{d}{dx}e^x=e^x\end{equation*}",
            r"\begin{cases}1 & x\ge0 \\ 0 & x<0\end{cases}",
            r"\begin{pmatrix}1 & \frac{1}{2} \\ \sqrt{3} & 4\end{pmatrix}",
        ] {
            assert!(formula(tex, false).is_some(), "{tex}");
        }
    }
    #[test]
    fn mixed_inline_math_and_text_share_a_baseline_and_typst_multiline_is_display() {
        let b = typeset(
            r"$\sigma$, $\sigma^2$ and %% hat(p)_1 - hat(p)_2 %%",
            16.,
            260.,
            None,
        )
        .unwrap();
        let baselines: Vec<_> = b
            .runs
            .iter()
            .filter_map(|r| {
                let d = formula(&r.raw, r.math?)?;
                Some(r.offset.y - r.size.y / 2. + d.ascent * r.size.y / d.size.y)
            })
            .collect();
        assert_eq!(baselines.len(), 3);
        assert!(baselines.iter().all(|b| (b - baselines[0]).abs() < 0.001));
        assert!(
            typeset("%%\nalpha^2 +\nbeta^2\n%%", 16., 200., None)
                .unwrap()
                .runs
                .iter()
                .any(|r| r.math == Some(false))
        );
        assert!(typeset("`%% alpha %%`", 16., 200., None).is_none());
    }
    #[test]
    fn prose_is_shaped_contiguously_and_math_preserves_the_adjacent_space() {
        let prose = "Same tests. We can test alternatives for ";
        let source = format!(r"{prose}$\ne$, $<$, $>$");
        let measure = |s: &str, _: f32, _: inline::Style| {
            s.chars()
                .map(|c| if c == ' ' { 2.5 } else { 7. })
                .sum::<f32>()
        };
        let lines = typeset_measured(&source, 16., 600., None, Some(&measure)).unwrap();
        let first = &lines.runs[0];
        let math = &lines.runs[1];
        assert_eq!(first.raw, prose);
        assert_eq!(first.size.x, measure(prose, 16., inline::Style::default()));
        assert!(
            (first.offset.x + first.size.x / 2. - (math.offset.x - math.size.x / 2.)).abs() < 0.001
        );
        let wrapped = typeset_measured(&source, 16., 220., None, Some(&measure)).unwrap();
        assert!(wrapped.runs[0].raw.contains("Same tests."));
        assert!(
            wrapped
                .runs
                .iter()
                .any(|r| r.raw.contains("alternatives for"))
        );
    }
    #[test]
    fn inline_and_code() {
        let b = typeset(r"Cost `a$b$` and $\frac{1}{2}$ plus $x^2$", 16., 200., None).unwrap();
        assert_eq!(b.runs.iter().filter(|r| r.math.is_some()).count(), 2);
        assert!(b.size.y > 20.);
        assert!(typeset("`$x$`", 16., 220., None).is_none());
    }
}
