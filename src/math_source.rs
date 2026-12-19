//! Display math boundaries that CommonMark doesn't handle as a block.
use pulldown_cmark::{Event, Options, Parser, Tag};
use std::{borrow::Cow, cell::RefCell, collections::HashMap, ops::Range};

pub(crate) const MAX_TEX_BYTES: usize = 8192;

pub(crate) fn environment(input: &str) -> Option<(&str, usize)> {
    let tail = input.trim_start();
    let group = tail.strip_prefix('{')?;
    let (name, _) = group.split_once('}')?;
    if name.is_empty()
        || name.len() > 24
        || !name.bytes().all(|c| c.is_ascii_alphabetic() || c == b'*')
    {
        return None;
    }
    Some((name, input.len() - tail.len() + name.len() + 2))
}

pub(crate) fn backend_environment(name: &str) -> Option<(&str, bool)> {
    Some(match name {
        "align*" => ("align", true),
        "gather*" | "gathered" => ("gather", true),
        "multline*" => ("multline", true),
        "equation*" => ("equation", true),
        "align" | "aligned" | "gather" | "multline" | "equation" | "split" | "array" | "cases"
        | "matrix" | "pmatrix" | "bmatrix" | "Bmatrix" | "vmatrix" | "Vmatrix" => (name, false),
        _ => return None,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Display {
    pub source: Range<usize>,
    pub tex: Range<usize>,
    pub typst: bool,
    pub inline: bool,
}

impl Display {
    // Preserve the language through Markdown's math events, including a
    // partially typed expression in the live preview. Never convert for display.
    pub fn render_source<'a>(&self, source: &'a str) -> Option<Cow<'a, str>> {
        let text = source[self.tex.clone()].trim();
        if self.typst {
            valid_typst_math(text).then(|| Cow::Owned(format!("%%{text}%%")))
        } else {
            Some(Cow::Borrowed(text))
        }
    }

    // Conversion is only for editable LaTeX export.
    pub fn latex<'a>(&self, source: &'a str) -> Option<Cow<'a, str>> {
        let text = source[self.tex.clone()].trim();
        if self.typst {
            typst_to_latex(text, self.inline).map(Cow::Owned)
        } else {
            Some(Cow::Borrowed(text))
        }
    }
}

type ConversionCache = HashMap<(String, bool), Option<String>>;
thread_local! { static CONVERSIONS: RefCell<ConversionCache> = RefCell::new(HashMap::new()); }
pub(crate) fn valid_typst_math(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_TEX_BYTES && !text.contains('$')
}
fn typst_to_latex(text: &str, inline: bool) -> Option<String> {
    if !valid_typst_math(text) {
        return None;
    }
    let key = (text.to_owned(), inline);
    if let Some(result) = CONVERSIONS.with_borrow(|c| c.get(&key).cloned()) {
        return result;
    }
    let options = if inline {
        tylax::T2LOptions::inline_math()
    } else {
        tylax::T2LOptions::block_math()
    };
    // Tylax reserves bare `vec` for LaTeX's arrow accent. Qualify only real
    // Typst calls when producing a .tex file (never rewrite quoted text).
    let mut converted = text.to_owned();
    if text.contains("vec(") {
        use typst::syntax::{LinkedNode, SyntaxKind, parse_math};
        let tree = parse_math(text);
        let mut stack = vec![LinkedNode::new(&tree)];
        let mut offsets = Vec::new();
        while let Some(node) = stack.pop() {
            if node.kind() == SyntaxKind::FuncCall
                && let Some(name) = node.children().next()
                && name.kind() == SyntaxKind::MathIdent
                && name.text() == "vec"
            {
                offsets.push(name.offset());
            }
            stack.extend(node.children());
        }
        offsets.sort_unstable();
        for at in offsets.into_iter().rev() {
            converted.insert_str(at, "math.");
        }
    }
    let raw = tylax::typst_to_latex_with_options(&converted, &options);
    let raw = raw.trim();
    let result = (!raw.is_empty() && crate::formula::allowed(raw)).then(|| raw.to_owned());
    CONVERSIONS.with_borrow_mut(|c| {
        if c.len() >= 96 {
            c.clear();
        }
        c.insert(key, result.clone());
    });
    result
}

/// Also include CommonMark's `$…$` spans for editing.
pub(crate) fn all(source: &str) -> Vec<Display> {
    let mut items = regions(source).0;
    if source.contains('$') {
        let mut spans: Vec<_> =
            // Recognize math before GFM interprets absolute values as cell separators.
            Parser::new_ext(source, Options::ENABLE_MATH)
                .into_offset_iter()
                .filter_map(|(event, source)| {
                    let (inline, fence) = match event {
                        Event::InlineMath(_) => (true, 1),
                        Event::DisplayMath(_) => (false, 2),
                        _ => return None,
                    };
                    if items
                        .iter()
                        .any(|r| r.source.start < source.end && source.start < r.source.end)
                    {
                        return None;
                    }
                    let tex = source.start + fence..source.end - fence;
                    Some(Display {
                        source,
                        tex,
                        typst: false,
                        inline,
                    })
                })
                .collect();
        items.append(&mut spans);
        items.sort_unstable_by_key(|r| r.source.start);
    }
    items
}

pub(crate) fn open_at(prefix: &str) -> Option<Display> {
    let anchor = prefix.len();
    let (_, open) = regions(prefix);
    if let Some(start) = open {
        let text = &prefix[start..];
        let typst = text.starts_with('%');
        let inline = text.starts_with(r"\(") || (typst && !text.contains(['\n', '\r']));
        let from = start
            + if text.starts_with(r"\begin") {
                0
            } else if typst && !text.starts_with("%%") {
                1
            } else {
                2
            };
        return Some(Display {
            source: start..anchor,
            tex: from..anchor,
            typst,
            inline,
        });
    }
    let line = prefix.rsplit('\n').next()?;
    let offset = anchor - line.len();
    let start = line
        .match_indices('$')
        .map(|(s, _)| offset + s)
        .rfind(|&s| {
            !escaped(prefix, s)
                && prefix.as_bytes().get(s + 1) != Some(&b'$')
                && (s == 0 || prefix.as_bytes()[s - 1] != b'$')
        })?;
    if start + 1 == anchor
        || prefix[start + 1..].starts_with(char::is_whitespace)
        || all(prefix).iter().any(|r| r.source.contains(&start))
    {
        return None;
    }
    if line[..start - offset].matches('`').count() % 2 != 0
        || Parser::new_ext(prefix, Options::empty())
            .into_offset_iter()
            .any(|(event, range)| {
                range.contains(&start)
                    && matches!(
                        event,
                        Event::Start(Tag::CodeBlock(_))
                            | Event::Code(_)
                            | Event::Html(_)
                            | Event::InlineHtml(_)
                    )
            })
    {
        return None;
    }
    Some(Display {
        source: start..anchor,
        tex: start + 1..anchor,
        typst: false,
        inline: true,
    })
}

fn escaped(source: &str, at: usize) -> bool {
    source.as_bytes()[..at]
        .iter()
        .rev()
        .take_while(|&&c| c == b'\\')
        .count()
        % 2
        != 0
}
fn pair(source: &str, at: usize, delimiter: u8) -> bool {
    let bytes = source.as_bytes();
    bytes.get(at..at + 2) == Some(&[delimiter; 2][..])
        && (at == 0 || bytes[at - 1] != delimiter || escaped(source, at - 1))
        && bytes.get(at + 2) != Some(&delimiter)
        && !escaped(source, at)
}
fn env_end(source: &str, from: usize, name: &str) -> Option<usize> {
    let mut names = vec![name];
    for (at, _) in source[from..].match_indices('\\') {
        let at = at + from;
        if escaped(source, at) {
            continue;
        }
        let tail = &source[at + 1..];
        if let Some(rest) = tail.strip_prefix("begin").and_then(environment) {
            if names.len() >= 24 {
                return None;
            }
            names.push(rest.0);
        } else if let Some((end, len)) = tail.strip_prefix("end").and_then(environment) {
            if names.pop()? != end {
                return None;
            }
            if names.is_empty() {
                return Some(at + 4 + len);
            }
        }
    }
    None
}

/// `(complete blocks, an open block at the end)`. Byte offsets always refer to the original source.
pub(crate) fn regions(source: &str) -> (Vec<Display>, Option<usize>) {
    if !source.contains("$$")
        && !source.contains(r"\[")
        && !source.contains(r"\(")
        && !source.contains(r"\begin")
        && !source.contains('%')
    {
        return (vec![], None);
    }
    let mut protected: Vec<_> = Parser::new_ext(source, Options::ENABLE_MATH)
        .into_offset_iter()
        .filter_map(|(e, range)| {
            // A link's visible label can contain math; keep URLs opaque.
            if matches!(e, Event::Start(Tag::Link { .. })) {
                let raw = &source[range.clone()];
                return Some(match raw.rfind("](").or_else(|| raw.rfind("][")) {
                    Some(at) => range.start + at..range.end,
                    None if raw.starts_with('[') => return None,
                    None => range,
                });
            }
            matches!(
                e,
                Event::Code(_)
                    | Event::InlineMath(_)
                    | Event::Html(_)
                    | Event::InlineHtml(_)
                    | Event::Start(Tag::CodeBlock(_) | Tag::Image { .. })
            )
            .then_some(range)
        })
        .collect();
    protected.sort_unstable_by_key(|r| (r.start, r.end));
    let mut shields: Vec<Range<usize>> = Vec::new();
    for range in protected {
        if let Some(last) = shields.last_mut().filter(|r| r.end >= range.start) {
            last.end = last.end.max(range.end);
        } else {
            shields.push(range);
        }
    }
    let protected = |at| {
        shields
            .get(shields.partition_point(|r| r.end <= at))
            .is_some_and(|r| r.contains(&at))
    };
    let mut result = Vec::new();
    let mut from = 0;
    let mut open = None;
    for (at, _) in source.match_indices(['$', '\\', '%']) {
        if at < from || protected(at) {
            continue;
        }
        let end_limit = source.floor_char_boundary((at + MAX_TEX_BYTES + 4).min(source.len()));
        let limited = &source[..end_limit];
        let tail = &limited[at..];
        let block = if pair(source, at, b'%') {
            // In `%%50\%%%` the escaped percent precedes the closing pair.
            tail[2..]
                .match_indices('%')
                .map(|(n, _)| at + 2 + n)
                .find(|&n| pair(source, n, b'%'))
                .map(|end| Display {
                    source: at..end + 2,
                    tex: at + 2..end,
                    typst: true,
                    inline: !source[at + 2..end].contains(['\n', '\r']),
                })
        } else if tail.starts_with('%')
            && !tail.starts_with("%%")
            && !escaped(source, at)
            && !source[..at].ends_with(|c: char| c == '%' || c.is_alphanumeric())
        {
            // Single-percent math is line-local. Never take the percent sign
            // after a number as an opener, or consume another math delimiter.
            let body = &tail[1..];
            let mut quoted = false;
            let mut end = None;
            let mut incomplete = end_limit == source.len();
            for (offset, c) in body.char_indices() {
                let pos = at + 1 + offset;
                if matches!(c, '\n' | '\r' | '$') || protected(pos) {
                    incomplete = false;
                    break;
                }
                if c == '"' && !escaped(source, pos) {
                    quoted = !quoted;
                }
                if c == '%' && !quoted && !escaped(source, pos) {
                    incomplete = false;
                    if !source[pos..].starts_with("%%")
                        && !body[..offset].trim().is_empty()
                        && !source[pos + 1..].starts_with(|c: char| c.is_ascii_digit())
                    {
                        end = Some(pos);
                    }
                    break;
                }
            }
            if end.is_none() && !incomplete {
                continue;
            }
            end.map(|end| Display {
                source: at..end + 1,
                tex: at + 1..end,
                typst: true,
                inline: true,
            })
        } else if pair(source, at, b'$') {
            tail[2..]
                .match_indices("$$")
                .map(|(n, _)| at + 2 + n)
                .find(|&n| pair(source, n, b'$'))
                .map(|end| Display {
                    source: at..end + 2,
                    tex: at + 2..end,
                    typst: false,
                    inline: false,
                })
        } else if let Some(body) = tail.strip_prefix(r"\(").filter(|_| !escaped(source, at)) {
            body.match_indices(r"\)")
                .map(|(n, _)| at + 2 + n)
                .find(|&n| !escaped(source, n))
                .map(|end| Display {
                    source: at..end + 2,
                    tex: at + 2..end,
                    typst: false,
                    inline: true,
                })
        } else if let Some(body) = tail.strip_prefix(r"\[").filter(|_| !escaped(source, at)) {
            body.match_indices(r"\]")
                .map(|(n, _)| at + 2 + n)
                .find(|&n| !escaped(source, n))
                .map(|end| Display {
                    source: at..end + 2,
                    tex: at + 2..end,
                    typst: false,
                    inline: false,
                })
        } else if let Some((name, len)) = tail
            .strip_prefix(r"\begin")
            .filter(|_| !escaped(source, at))
            .and_then(environment)
            && backend_environment(name).is_some()
        {
            env_end(limited, at + 6 + len, name).map(|end| Display {
                source: at..end,
                tex: at..end,
                typst: false,
                inline: false,
            })
        } else {
            continue;
        };
        if let Some(block) = block {
            from = block.source.end;
            result.push(block);
        } else if end_limit == source.len() {
            open = Some(at);
            break;
        }
    }
    (result, open)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn single_percent_is_inline_and_preserves_percentages_and_code() {
        let s = "25% to 50% and % #calc.sqrt(9) % + %x^2% and %% beta %%";
        let spans = all(s);
        assert_eq!(spans.len(), 3);
        assert!(spans.iter().all(|m| m.inline && m.typst));
        assert_eq!(
            spans[0].render_source(s).as_deref(),
            Some("%%#calc.sqrt(9)%%")
        );
        let partial = "a % #calc.sqrt(4)";
        assert_eq!(
            open_at(partial).unwrap().render_source(partial).as_deref(),
            Some("%%#calc.sqrt(4)%%")
        );
        for literal in [
            "10% and 90%",
            "`%x%`",
            "```typst\n#let x = 50%\n%x%\n```",
            r"\%x\%",
            "% x\ny %",
            "[a](https://example.org/a%20b%20c)",
        ] {
            assert!(all(literal).is_empty(), "{literal}");
        }
    }
    #[test]
    fn display_offsets_protect_literals_and_accept_nested_environments() {
        let s = "`\\begin{align*}a\\end{align*}`\n\n```tex\n\\[x\\]\n```\n\\begin{align*}\r\nf &= \\begin{cases}1 & x>0 \\\\ 0 & x=0\\end{cases} \\\\ \r\ng &= 0\r\n\\end{align*}\n\n\\[y=2\\]";
        let (blocks, open) = regions(s);
        assert_eq!(open, None);
        assert_eq!(blocks.len(), 2);
        assert!(s[blocks[0].tex.clone()].contains(r"\end{cases}"));
        assert_eq!(&s[blocks[1].tex.clone()], "y=2");
        assert_eq!(regions("Prelude\n\\begin{gather*}\nx\n").1, Some(8));
    }
    #[test]
    fn display_dollars_can_cross_blank_lines_without_eating_inline_math() {
        let s = "$x$ and $$\ny\\\\\n\nz\n$$ then $w$";
        let (blocks, open) = regions(s);
        assert!(open.is_none());
        assert_eq!(blocks.len(), 1);
        assert_eq!(s[blocks[0].tex.clone()].trim(), "y\\\\\n\nz");
    }
}
