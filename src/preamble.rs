//! Workbook-wide math settings. The active rendering scope also covers nested
//! Markdown layout, and is explicitly propagated to background renderers.
use crate::{math_source::MAX_TEX_BYTES, workspace::Workspace};
use serde_json::json;
use std::{borrow::Cow, cell::RefCell, collections::HashMap, sync::Arc};

pub const LIMIT: usize = 16_384;
#[derive(Default)]
pub struct Settings {
    pub typst: String,
    latex: String,
    commands: HashMap<String, Command>,
    pub key: u64,
}
thread_local! { static ACTIVE: RefCell<Arc<Settings>> = RefCell::default(); }
pub fn current() -> Arc<Settings> {
    ACTIVE.with_borrow(Arc::clone)
}
pub fn key() -> u64 {
    ACTIVE.with_borrow(|s| s.key)
}
pub struct Scope(Arc<Settings>);
impl Drop for Scope {
    fn drop(&mut self) {
        ACTIVE.set(self.0.clone());
    }
}
pub fn enter(settings: Arc<Settings>) -> Scope {
    Scope(ACTIVE.replace(settings))
}

pub fn sources(work: &Workspace) -> (&str, &str) {
    let get = |name: &str| {
        work.manifest
            .as_ref()
            .and_then(|m| m["preambles"][name].as_str())
            .filter(|s| s.chars().count() <= LIMIT)
            .unwrap_or("")
    };
    (get("latex"), get("typst"))
}
pub fn store(work: &mut Workspace, latex: &str, typst: &str) {
    let meta = work.manifest.get_or_insert_with(|| json!({}));
    if latex.is_empty() && typst.is_empty() {
        if let Some(obj) = meta.as_object_mut() {
            obj.remove("preambles");
        }
    } else {
        meta["preambles"] = json!({"latex":latex,"typst":typst});
    }
}
pub fn activate(work: &Workspace) {
    let active = settings(work);
    ACTIVE.set(active);
}
pub fn settings(work: &Workspace) -> Arc<Settings> {
    let (latex, typst) = sources(work);
    let old = current();
    if old.latex == latex && old.typst == typst {
        return old;
    }
    Arc::new(Settings {
        key: if latex.is_empty() && typst.is_empty() {
            0
        } else {
            eframe::egui::Id::unique((latex, typst)).value()
        },
        commands: commands(latex),
        latex: latex.to_owned(),
        typst: typst.to_owned(),
    })
}

struct Command {
    args: usize,
    body: String,
}
fn group(s: &mut &str) -> Option<String> {
    let body = s.trim_start().strip_prefix('{')?;
    let mut depth = 1;
    let mut chars = body.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    *s = &body[i + 1..];
                    return Some(body[..i].into());
                }
            }
            _ => (),
        }
    }
    None
}
fn name<'a>(s: &mut &'a str) -> Option<&'a str> {
    let tail = s.trim_start().strip_prefix('\\')?;
    let n = tail.bytes().take_while(u8::is_ascii_alphabetic).count();
    if n == 0 {
        return None;
    }
    *s = &tail[n..];
    Some(&tail[..n])
}
// latex-rust implements math, not a TeX engine. Interpret only bounded math
// definitions; never run a document's preamble through a shell or TeX process.
fn commands(source: &str) -> HashMap<String, Command> {
    let mut out = HashMap::new();
    let mut s = source.trim_start();
    while !s.is_empty() {
        let line = s.split_once('\n').map_or("", |(_, rest)| rest.trim_start());
        let mut rest = s;
        s = line;
        let Some(
            kind @ ("newcommand"
            | "renewcommand"
            | "providecommand"
            | "DeclareMathOperator"
            | "def"),
        ) = name(&mut rest)
        else {
            continue;
        };
        rest = rest.trim_start_matches('*').trim_start();
        let key = if let Some(group) = group(&mut rest) {
            let mut text = group.as_str();
            let Some(k) = name(&mut text) else { continue };
            if !text.trim().is_empty() {
                continue;
            }
            k.to_owned()
        } else if let Some(k) = name(&mut rest) {
            k.to_owned()
        } else {
            continue;
        };
        rest = rest.trim_start();
        let mut args = 0;
        if kind == "def" {
            while args < 9 && rest.starts_with(&format!("#{}", args + 1)) {
                rest = &rest[2..];
                args += 1;
            }
        } else if let Some(tail) = rest.strip_prefix('[') {
            let Some((count, tail)) = tail.split_once(']') else {
                continue;
            };
            let Ok(n @ 0..=9) = count.parse::<usize>() else {
                continue;
            };
            args = n;
            rest = tail;
        }
        let Some(mut body) = group(&mut rest) else {
            continue;
        };
        if kind == "DeclareMathOperator" {
            body = format!(r"\operatorname{{{body}}}");
        }
        if kind != "providecommand" || !out.contains_key(&key) {
            out.insert(key, Command { args, body });
        }
        s = rest.trim_start();
    }
    out
}
impl Settings {
    pub fn expand<'a>(&self, input: &'a str) -> Option<Cow<'a, str>> {
        if self.commands.is_empty() || !input.contains('\\') {
            return Some(Cow::Borrowed(input));
        }
        let mut text = Cow::Borrowed(input);
        for _ in 0..16 {
            let mut rest = text.as_ref();
            let mut out = String::new();
            let mut changed = false;
            while let Some(at) = rest.find('\\') {
                out.push_str(&rest[..at]);
                rest = &rest[at..];
                let Some(key) = name(&mut rest) else {
                    let end = 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
                    out.push_str(&rest[..end]);
                    rest = &rest[end..];
                    continue;
                };
                let Some(cmd) = self.commands.get(key) else {
                    out.push('\\');
                    out.push_str(key);
                    continue;
                };
                let args = (0..cmd.args)
                    .map(|_| group(&mut rest))
                    .collect::<Option<Vec<_>>>()?;
                let mut chars = cmd.body.chars();
                while let Some(c) = chars.next() {
                    if c == '#' {
                        let i = chars.next()?.to_digit(10)?.checked_sub(1)? as usize;
                        out.push_str(args.get(i)?);
                    } else {
                        out.push(c);
                    }
                    if out.len() > MAX_TEX_BYTES {
                        return None;
                    }
                }
                changed = true;
            }
            if !changed {
                return Some(text);
            }
            out.push_str(rest);
            if out.len() > MAX_TEX_BYTES {
                return None;
            }
            text = Cow::Owned(out);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{document::Document, drawing, formula};
    #[test]
    fn preambles_survive_workbook_save_and_are_scoped_to_the_document() {
        let mut work = Workspace::fresh(Document::new()).unwrap();
        work.pages.add(Document::new()).unwrap();
        let latex = r"\newcommand{\sq}[1]{#1^2} \newcommand{\RR}{\mathbb{R}}";
        let typst = "#let pair(a,b) = math.vec(a,b)";
        store(&mut work, latex, typst);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("math.bts");
        work.copy_as(&path).unwrap();
        let loaded = Workspace::open(&path).unwrap();
        assert_eq!(sources(&loaded), (latex, typst));
        let math = "%%pair(a,b)%%";
        let block = "= Example\n$pair(a,b)$";
        {
            let _scope = enter(settings(&loaded));
            assert_eq!(formula::expand(r"\sq{\RR}"), r"\mathbb{R}^2");
            assert!(formula::formula(math, true).is_some());
            assert!(drawing::render_cached(drawing::Kind::Typst, block).is_ok());
        }
        assert!(formula::formula(math, true).is_none());
        assert!(drawing::render_cached(drawing::Kind::Typst, block).is_err());
    }
    #[test]
    fn recursive_macros_stop() {
        let settings = Settings {
            commands: commands(r"\newcommand{\loop}{\loop}"),
            ..Default::default()
        };
        assert!(settings.expand(r"\loop").is_none());
    }
}
