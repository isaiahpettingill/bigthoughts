use super::*;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

fn text(out: &mut String, raw: &str) {
    for c in raw.chars() {
        out.push_str(match c {
            '\\' => r"\textbackslash{}",
            '{' => r"\{",
            '}' => r"\}",
            '#' => r"\#",
            '$' => r"\$",
            '%' => r"\%",
            '&' => r"\&",
            '_' => r"\_",
            '^' => r"\textasciicircum{}",
            '~' => r"\textasciitilde{}",
            c if c.is_control() => " ",
            c => {
                out.push(c);
                continue;
            }
        });
    }
}
fn safe_math(tex: &str) -> bool {
    if !crate::formula::allowed(tex) || tex.contains(['\0', '\u{7f}']) || tex.contains("^^") {
        return false;
    }
    // Don't emit active TeX control sequences from a map (including those hidden
    // inside a renderer's text group). Unknown syntax stays escaped as text.
    let mut rest = tex;
    while let Some((prefix, tail)) = rest.split_once('\\') {
        if prefix.contains(['#', '$', '%']) {
            return false;
        }
        let count = tail.bytes().take_while(u8::is_ascii_alphabetic).count();
        if count == 0 {
            let Some(ch) = tail.chars().next() else {
                return false;
            };
            if !r"\{} ,;!|:&_<>#%$".contains(ch) {
                return false;
            }
            rest = &tail[ch.len_utf8()..];
            continue;
        }
        let (name, suffix) = tail.split_at(count);
        if matches!(name, "begin" | "end") {
            if !crate::math_source::environment(suffix)
                .is_some_and(|(n, _)| crate::math_source::backend_environment(n).is_some())
            {
                return false;
            }
        } else if !matches!(
            name,
            "frac"
                | "dfrac"
                | "tfrac"
                | "binom"
                | "dbinom"
                | "tbinom"
                | "sqrt"
                | "left"
                | "right"
                | "middle"
                | "big"
                | "Big"
                | "bigg"
                | "Bigg"
                | "bigl"
                | "bigr"
                | "Bigl"
                | "Bigr"
                | "biggl"
                | "biggr"
                | "Biggl"
                | "Biggr"
                | "text"
                | "mbox"
                | "textasciicircum"
                | "mathrm"
                | "mathit"
                | "mathbf"
                | "mathsf"
                | "mathbb"
                | "mathcal"
                | "mathfrak"
                | "mathtt"
                | "boldsymbol"
                | "operatorname"
                | "limits"
                | "nolimits"
                | "sum"
                | "prod"
                | "int"
                | "iint"
                | "iiint"
                | "oint"
                | "lim"
                | "sin"
                | "cos"
                | "tan"
                | "sinh"
                | "cosh"
                | "tanh"
                | "arcsin"
                | "arccos"
                | "arctan"
                | "cot"
                | "sec"
                | "csc"
                | "exp"
                | "log"
                | "ln"
                | "det"
                | "gcd"
                | "max"
                | "min"
                | "hat"
                | "widehat"
                | "bar"
                | "overline"
                | "underline"
                | "tilde"
                | "widetilde"
                | "dot"
                | "ddot"
                | "vec"
                | "overbrace"
                | "underbrace"
                | "overset"
                | "underset"
                | "substack"
                | "quad"
                | "qquad"
                | "hspace"
                | "hline"
                | "cr"
                | "tag"
                | "notag"
                | "nonumber"
                | "intertext"
                | "displaystyle"
                | "textstyle"
                | "scriptstyle"
        ) && latex_rust::lookup(name).is_none()
        {
            return false;
        }
        rest = suffix;
    }
    !rest.contains(['#', '$', '%']) && latex_rust::parse(tex).is_ok()
}
fn math(out: &mut String, tex: &str, inline: bool, fallback: &str) {
    let cooked = crate::formula::expand(tex.trim());
    if !safe_math(&cooked) {
        text(out, fallback);
        return;
    }
    let outer_env = cooked
        .strip_prefix(r"\begin")
        .and_then(crate::math_source::environment)
        .is_some_and(|(n, _)| matches!(n, "align" | "gather" | "equation" | "multline"));
    if outer_env {
        let _ = writeln!(out, "\n{cooked}");
    } else if inline {
        let _ = write!(out, "\\({cooked}\\)");
    } else {
        let _ = writeln!(out, "\n\\[\n{cooked}\n\\]");
    }
}
fn markdown(out: &mut String, source: &str) {
    let mut end = 0;
    for r in crate::math_source::regions(source).0 {
        adjacent_markdown(out, &source[end..r.source.start]);
        if let Some(tex) = r.latex(source) {
            math(out, &tex, r.inline, &source[r.source.clone()]);
        } else {
            text(out, &source[r.source.clone()]);
        }
        end = r.source.end;
    }
    if end == 0 {
        commonmark(out, source);
    } else {
        adjacent_markdown(out, &source[end..]);
    }
}
fn adjacent_markdown(out: &mut String, source: &str) {
    let leading = source.trim_start_matches([' ', '\t']);
    let body = leading.trim_end_matches([' ', '\t']);
    if leading.len() < source.len() {
        out.push(' ');
    }
    commonmark(out, body);
    if body.len() < leading.len() {
        out.push(' ');
    }
}
fn commonmark(out: &mut String, source: &str) {
    for (e, r) in Parser::new_ext(source, Options::ENABLE_MATH | Options::ENABLE_STRIKETHROUGH)
        .into_offset_iter()
    {
        match e {
            Event::InlineMath(s) => math(out, &s, true, &source[r]),
            Event::DisplayMath(s) => math(out, &s, false, &source[r]),
            Event::Text(s) | Event::Html(s) | Event::InlineHtml(s) => text(out, &s),
            Event::Code(s) => {
                out.push_str(r"\texttt{");
                text(out, &s);
                out.push('}');
            }
            Event::Start(Tag::Strong) => out.push_str(r"\textbf{"),
            Event::Start(Tag::Emphasis) => out.push_str(r"\emph{"),
            Event::End(TagEnd::Strong | TagEnd::Emphasis) => out.push('}'),
            Event::Start(Tag::Item) => out.push_str("\\par\\textbullet{} "),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            Event::End(TagEnd::Paragraph) if r.end < source.trim_end().len() => {
                out.push_str("\n\n")
            }
            _ => (),
        }
    }
}
pub(super) fn document(d: &Document) -> String {
    let notes: HashMap<_, _> = d
        .notes
        .iter()
        .map(|n| (n.id.as_str(), n.body.as_str()))
        .collect();
    let mut out =
        "\\documentclass{article}\n\\usepackage{amsmath,amssymb}\n\\begin{document}\n".to_owned();
    for topic in &d.topics {
        let _ = writeln!(
            out,
            "\n\\par\\noindent\\hspace*{{{}em}}{{\\bfseries ",
            topic.depth.min(12)
        );
        markdown(&mut out, &topic.title);
        out.push_str("\\par}\n");
        if let Some(note) = notes.get(topic.id()) {
            markdown(&mut out, note);
            out.push_str("\n\n");
        }
    }
    out.push_str("\\end{document}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_group_punctuation_is_portable_in_latex_export() {
        let mut doc = Document::new();
        doc.topics[0].title = r"Fit $x_{\text{is_fish}}$ and $\text{50% & #1}$".to_owned();
        let out = document(&doc);
        assert!(out.contains(r"\(x_{\text{is\_fish}}\)"), "{out}");
        assert!(out.contains(r"\(\text{50\% \& \#1}\)"), "{out}");
        assert!(!safe_math("x % comment"));
        assert!(!safe_math(r"\text{\input{other}}"));
    }
    #[test]
    fn export_converts_typst_but_not_code_or_executable_tex() {
        let mut doc = Document::new();
        doc.topics[0].title = "Area %% frac(1, 2) %% and `%% alpha %%`".into();
        doc.notes.push(document::Note {
            id: doc.topics[0].id().into(),
            title: String::new(),
            body: "%%\nalpha + beta\n%%\n\n$\\text{\\input{secret}}$".into(),
        });
        let s = document(&doc);
        assert!(s.contains(r"\(\frac{1}{2}\)"), "{s}");
        assert!(s.contains("\\[\n\\alpha + \\beta\n\\]"), "{s}");
        assert!(s.contains(r"\texttt{\%\% alpha \%\%}"), "{s}");
        assert!(!s.contains(r"\input{secret}"), "{s}");
    }
}
