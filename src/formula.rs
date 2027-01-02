use crate::inline;
use eframe::egui::{Align, Vec2, vec2};
use latex_rust::{MathFont, SvgOptions};
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{Arc, OnceLock},
};

pub fn expand(tex: &str) -> String {
    expand_tex(tex, true)
}
pub fn expand_symbols(tex: &str) -> String {
    expand_tex(tex, false)
}
fn expand_tex(tex: &str, normalize_environments: bool) -> String {
    let settings = crate::preamble::current();
    let Some(input) = settings.expand(tex) else {
        return String::new();
    };
    let mut expanded = String::new();
    let mut rest = input.as_ref();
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
type Cache = HashMap<(String, bool, u64), Option<Drawing>>;
static MATH_FONT: OnceLock<Option<MathFont>> = OnceLock::new();
thread_local! {static CACHE:RefCell<Cache>=RefCell::new(HashMap::new());}
// STIX Two Math supplies a fixed-height vertical bar here. Substitute rules
// with the same horizontal advance, centered on the matrix's real axis.
fn determinant_layout(b: &mut latex_rust::MathBox) {
    use latex_rust::{BoxContent as C, Dim, MathBox};
    fn bar(width: &Dim, height: &Dim, depth: &Dim, double: bool) -> MathBox {
        let stroke = Dim::ratio(1, 20);
        let ink = if double {
            Dim::ratio(1, 5)
        } else {
            stroke.clone()
        };
        let pad = (width - &ink).clamp_nonneg() / Dim::from_i64(2);
        let rule = || MathBox::rule(stroke.clone(), height.clone(), depth.clone());
        let mut parts = vec![MathBox::kern(pad.clone()), rule()];
        if double {
            parts.extend([MathBox::kern(Dim::ratio(1, 10)), rule()]);
        }
        parts.push(MathBox::kern(pad));
        MathBox::hpack(parts)
    }
    match &mut b.content {
        C::HList(items) => {
            for child in items.iter_mut() {
                determinant_layout(child);
            }
            if let [left, stack, right] = items.as_mut_slice()
                && let (C::Glyph { ch: l, .. }, C::Glyph { ch: r, .. }) =
                    (&left.content, &right.content)
                && l == r
                && matches!(l, '|' | '‖')
                && let C::VList(rows) = &mut stack.content
            {
                let double = *l == '‖';
                let mut extra = Dim::zero();
                // The backend's one-point inter-row glue makes successive
                // denominators and numerators look like a single expression.
                for gap in rows
                    .iter_mut()
                    .filter(|row| matches!(row.content, C::Empty))
                {
                    let depth = gap.depth.max(&Dim::ratio(1, 4));
                    extra = &extra + &(&depth - &gap.depth);
                    gap.depth = depth;
                }
                stack.depth = &stack.depth + &extra;
                stack.shift = &stack.shift + &(&extra / &Dim::from_i64(2));
                let height = &(&stack.height + &stack.shift) + &Dim::ratio(1, 16);
                let depth = &(&stack.depth - &stack.shift) + &Dim::ratio(1, 16);
                *left = bar(&left.width, &height, &depth, double);
                *right = bar(&right.width, &height, &depth, double);
            }
            for child in items {
                b.height = b.height.max(&(&child.height + &child.shift));
                b.depth = b.depth.max(&(&child.depth - &child.shift));
            }
        }
        C::VList(items) | C::Overlap(items) => {
            for item in items {
                determinant_layout(item);
            }
        }
        C::Color(_, inner) | C::BackColor(_, inner) | C::Frame { inner, .. } => {
            determinant_layout(inner)
        }
        _ => {}
    }
}

pub fn formula(tex: &str, inline: bool) -> Option<Drawing> {
    let typst = tex.strip_prefix("%%").and_then(|s| s.strip_suffix("%%"));
    if typst.map_or_else(
        || !allowed(tex),
        |s| !crate::math_source::valid_typst_math(s.trim()),
    ) {
        return None;
    }
    let key = (tex.to_owned(), inline, crate::preamble::key());
    if let Some(d) = CACHE.with_borrow(|c| c.get(&key).cloned()) {
        return d;
    }
    let drawing = (|| {
        if let Some(source) = typst {
            return std::panic::catch_unwind(|| crate::drawing::typst_math(source.trim(), inline))
                .ok()
                .flatten();
        }
        let options = SvgOptions {
            display: !inline,
            font_size_pt: latex_rust::Dim::from_i64(if inline { 13 } else { 17 }),
            color: latex_rust::Color::rgb(255, 255, 255),
        };
        let expanded = expand(tex);
        if expanded.is_empty() || !allowed(&expanded) {
            return None;
        }
        let ast = latex_rust::parse(&expanded).ok()?;
        let font = MATH_FONT
            .get_or_init(|| MathFont::stix_two_math().ok())
            .as_ref()?;
        let style = if inline {
            latex_rust::MathStyle::Text
        } else {
            latex_rust::MathStyle::Display
        };
        let mut layout =
            latex_rust::layout_with_em_size_pt(&ast, font, style, &options.font_size_pt).ok()?;
        if expanded.contains("vmatrix") || expanded.contains("Vmatrix") {
            determinant_layout(&mut layout);
        }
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
    shape(
        inline::spans(source),
        font,
        width,
        face,
        measure,
        Align::Center,
        true,
    )
}

pub(crate) fn typeset_shaped<'a>(
    spans: impl IntoIterator<Item = inline::Span<'a>>,
    font: f32,
    width: f32,
    face: Option<&crate::map_font::Metrics<'_>>,
    measure: Option<&TextWidth<'_>>,
    align: Align,
) -> Option<LineBox> {
    shape(spans, font, width, face, measure, align, false)
}
// A rich table also needs baseline boxes for cells with only prose.
fn shape<'a>(
    spans: impl IntoIterator<Item = inline::Span<'a>>,
    font: f32,
    width: f32,
    face: Option<&crate::map_font::Metrics<'_>>,
    measure: Option<&TextWidth<'_>>,
    align: Align,
    require_math: bool,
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
    if !found && require_math {
        return None;
    }
    if start < runs.len() || !breaks_after_display {
        rows.push((start, runs.len(), x, h));
    }
    let mut y = 0.;
    let widest = rows.iter().map(|row| row.2).fold(0_f32, f32::max);
    for (first, last, w, height) in rows {
        let line = &mut runs[first..last];
        // Run offsets are relative to the block center. Align each wrapped
        // row, not just the outer box, so list items keep a hanging indent.
        let left = if line.len() == 1 && line[0].math == Some(false) {
            -w / 2.
        } else {
            match align {
                Align::LEFT => -widest / 2.,
                Align::Center => -w / 2.,
                Align::RIGHT => widest / 2. - w,
            }
        };
        if line.len() <= 1 {
            for run in line {
                run.offset += vec2(left + run.size.x / 2., y + height / 2.);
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
                left + run.size.x / 2.,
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
    fn jacobian_bars_span_both_fraction_rows() {
        let source = r"\[
J=
\begin{vmatrix}
\frac{\partial x}{\partial u}&
\frac{\partial x}{\partial v}\\
\frac{\partial y}{\partial u}&
\frac{\partial y}{\partial v}
\end{vmatrix}
\]";
        let span = inline::spans(source)
            .find(|s| s.math == Some(false))
            .unwrap();
        let drawing = formula(&span.text, false).unwrap();
        let heights: Vec<f32> = drawing
            .svg
            .split("<rect ")
            .skip(1)
            .map(|rect| {
                rect.split_once("height=\"")
                    .unwrap()
                    .1
                    .split('"')
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap()
            })
            .collect();
        assert_eq!(heights.len(), 6);
        assert_eq!(heights[0], heights[5]);
        assert!(heights[0] > 60. && heights[1..5].iter().all(|h| *h < 2.));
    }

    #[test]
    fn escaped_percent_with_typst() {
        for src in [r"\% %50\%%", r"\% %%50\%%%"] {
            let spans: Vec<_> = inline::spans(src).collect();
            assert_eq!(spans[0].text.as_ref(), "% ");
            let math = spans.iter().find(|s| s.math.is_some()).unwrap();
            assert_eq!(math.text.as_ref(), r"%%50\%%%");
            assert!(formula(&math.text, true).is_some());
        }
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
    fn typst_vectors_are_columns_and_latex_vectors_keep_the_accent() {
        let source = "%% vec(1, 2, 3) dot vec(2, 3, 4) = 2 + 6 + 12 = 20 %%";
        let line = typeset(source, 16., 360., None).unwrap();
        assert_eq!(line.runs.len(), 1);
        let drawing = formula(&line.runs[0].raw, true).unwrap();
        assert!(drawing.svg.contains("typst-doc"));
        assert!(drawing.size.y > 2. * formula(r"\vec{x}", true).unwrap().size.y);
        assert!(drawing.ascent > 0. && drawing.ascent < drawing.size.y);
        let tex = crate::math_source::regions(source).0[0]
            .latex(source)
            .unwrap();
        assert_eq!(tex.matches(r"\begin{pmatrix}").count(), 2);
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
    fn bayes_theorem_braces_inside_the_fraction_render() {
        // `\overbrace` inside `\frac{…}` used to be read as the `\over`
        // infix fraction, leaking literal "brace" letters into the numerator.
        let tex = r"\underbrace{p(\theta\mid x)}_{\text{Posterior}} = \frac{\overbrace{p(x\mid\theta)}^{\text{Likelihood}}\overbrace{p(\theta)}^{\text{Prior}}}{\underbrace{p(x)}_{\text{Evidence}}}";
        let gold = latex_rust::parse(tex).unwrap().gold();
        assert_eq!(gold.matches("accent overbrace").count(), 2, "{gold}");
        assert_eq!(gold.matches("accent underbrace").count(), 2, "{gold}");
        assert!(formula(tex, false).is_some());
    }
    #[test]
    fn inline_and_code() {
        let b = typeset(r"Cost `a$b$` and $\frac{1}{2}$ plus $x^2$", 16., 200., None).unwrap();
        assert_eq!(b.runs.iter().filter(|r| r.math.is_some()).count(), 2);
        assert!(b.size.y > 20.);
        assert!(typeset("`$x$`", 16., 220., None).is_none());
    }
}
