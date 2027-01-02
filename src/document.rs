use serde_json::{Map, Value, json};
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

pub type Obj = Map<String, Value>;
pub type Result<T> = std::result::Result<T, String>;
const HEADER: &str = "<!-- bigthoughts:1 -->";

#[derive(Clone, Debug, PartialEq)]
pub struct Topic {
    pub depth: usize,
    pub title: String,
    pub checked: Option<bool>,
    pub fields: Obj,
}
impl Topic {
    pub fn id(&self) -> &str {
        self.fields["id"].as_str().unwrap_or("")
    }
    pub fn string(&self, key: &str) -> Option<&str> {
        self.fields.get(key)?.as_str()
    }
    pub fn folded(&self) -> bool {
        self.fields.get("folded") == Some(&Value::Bool(true))
    }
    pub fn collection(&self) -> bool {
        self.fields.get("collection").is_some_and(|v| {
            v["columns"]
                .as_array()
                .is_some_and(|cols| (1..=128).contains(&cols.len()))
        })
    }
    pub fn graph(&self) -> bool {
        self.fields.get("graph").is_some_and(Value::is_object) && !self.collection()
    }
    pub fn graph_open(&self) -> bool {
        self.graph() && !self.folded()
    }
    pub fn embedded(&self) -> bool {
        self.collection() && !self.folded()
    }
    pub fn attachments(&self) -> impl Iterator<Item = &str> {
        self.fields
            .get("attachments")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .chain(self.string("attachment"))
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: String,
    pub title: String,
    pub body: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub topics: Vec<Topic>,
    pub links: Vec<Value>,
    pub style: Obj,
    pub notes: Vec<Note>,
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn parse_obj(s: &str) -> Result<Obj> {
    serde_json::from_str(s).map_err(err)
}
pub(crate) fn safe_id(s: &str) -> bool {
    s.len() <= 64
        && s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}
fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().take(52) {
        if c.is_ascii_alphanumeric() {
            if out.is_empty() && c.is_ascii_digit() {
                out.push_str("topic-");
            }
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "topic".into()
    } else {
        out.into()
    }
}
fn unique_id(ids: &HashSet<String>, title: &str) -> String {
    let base = slug(title);
    if !ids.contains(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| !ids.contains(id))
        .unwrap()
}
fn footer(line: &str) -> Result<(&str, Obj)> {
    if let Some((s, comment)) = line.rsplit_once(" <!-- node: ") {
        let comment = comment
            .strip_suffix(" -->")
            .ok_or("Invalid node metadata suffix")?;
        Ok((s, parse_obj(comment)?))
    } else {
        Ok((line, Obj::new()))
    }
}
fn note_heading(line: &str) -> Option<(&str, &str)> {
    let (title, id) = line.strip_prefix("## ")?.rsplit_once(" <!-- note: ")?;
    Some((title, id.strip_suffix(" -->")?))
}
fn fence_line(line: &str) -> Option<(char, usize, &str)> {
    let line = line
        .strip_prefix("   ")
        .or_else(|| line.strip_prefix("  "))
        .or_else(|| line.strip_prefix(' '))
        .unwrap_or(line);
    let ch = line.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let n = line.chars().take_while(|c| *c == ch).count();
    (n >= 3).then(|| (ch, n, line[n..].trim()))
}
impl Document {
    pub(crate) fn auto_balance(&self) -> bool {
        self.style
            .get("layout")
            .is_some_and(|v| v["balanced"] == true)
    }
    pub fn new() -> Self {
        let mut doc = Self::parse(
            "<!-- bigthoughts:1 -->\n\n# Central Idea <!-- node: {\"id\":\"central-idea\"} -->\n",
        )
        .unwrap();
        doc.style
            .insert("levels".into(), json!({"0":{"shape":"oval"}}));
        doc
    }
    pub fn parse(source: &str) -> Result<Self> {
        let mut lines = source.trim_start_matches('\u{feff}').lines().enumerate();
        if lines.next().is_none_or(|(_, l)| l != HEADER) {
            return Err("Not a BigThoughts v1 Markdown file".into());
        }
        let mut out = Self::default();
        let mut section = 0;
        let mut fence = None;
        let mut html_end = None;
        let mut payload = String::new();
        let mut payload_read = false;
        let mut ids = HashSet::new();
        for (n, line) in lines {
            if out.topics.len() >= 20_000 {
                return Err("Topic limit exceeded".into());
            }
            if section == 3 {
                if fence.is_none()
                    && html_end.is_none()
                    && let Some((title, id)) = note_heading(line)
                {
                    if !safe_id(id) {
                        return Err(format!("Invalid note ID on line {}", n + 1));
                    }
                    out.notes.push(Note {
                        id: id.into(),
                        title: title.into(),
                        body: String::new(),
                    });
                    continue;
                }
                if let Some(end) = html_end {
                    if line.to_ascii_lowercase().contains(end) {
                        html_end = None;
                    }
                } else if fence.is_none() && line.starts_with("<!--") && !line.contains("-->") {
                    html_end = Some("-->");
                } else if fence.is_none()
                    && let Some(end) = [
                        ("<pre", "</pre>"),
                        ("<script", "</script>"),
                        ("<style", "</style>"),
                        ("<textarea", "</textarea>"),
                        ("<![CDATA[", "]]>"),
                    ]
                    .into_iter()
                    .find_map(|(start, end)| {
                        (line.trim_start().starts_with(start)
                            && !line.to_ascii_lowercase().contains(end))
                        .then_some(end)
                    })
                {
                    html_end = Some(end);
                } else if let Some((ch, len, tail)) = fence_line(line) {
                    match fence {
                        None => fence = Some((ch, len)),
                        Some((c, k)) if c == ch && len >= k && tail.is_empty() => fence = None,
                        _ => {}
                    }
                }
                if let Some(note) = out.notes.last_mut() {
                    note.body.push_str(line);
                    note.body.push('\n');
                } else if !line.trim().is_empty() {
                    return Err(format!("Expected note owner heading on line {}", n + 1));
                }
                continue;
            }
            if section > 0
                && let Some((ch, len)) = fence
            {
                if fence_line(line).is_some_and(|(c, k, t)| ch == c && k >= len && t.is_empty()) {
                    if section == 1 {
                        out.links = payload
                            .lines()
                            .filter(|l| !l.trim().is_empty())
                            .map(|l| serde_json::from_str(l).map_err(err))
                            .collect::<Result<Vec<_>>>()?;
                        if out.links.iter().any(|v| !v.is_object()) {
                            return Err("Links must be JSON objects".into());
                        }
                    } else {
                        out.style = parse_obj(&payload)?;
                    }
                    payload.clear();
                    payload_read = true;
                    fence = None;
                } else {
                    payload.push_str(line);
                    payload.push('\n');
                }
                continue;
            }
            let marker = match line {
                "<!-- bigthoughts:links -->" => Some(1),
                "<!-- bigthoughts:style -->" => Some(2),
                "<!-- bigthoughts:notes -->" => Some(3),
                _ => None,
            };
            if let Some(next) = marker {
                if next <= section || (section > 0 && !payload_read) || out.topics.is_empty() {
                    return Err(format!("Invalid section order on line {}", n + 1));
                }
                section = next;
                payload_read = false;
                continue;
            }
            if line.trim().is_empty() {
                continue;
            }
            if section > 0 {
                let lang = if section == 1 {
                    "bigthoughts-links"
                } else {
                    "bigthoughts-style"
                };
                if !payload_read
                    && let Some((ch, len, _)) = fence_line(line).filter(|(_, _, tag)| *tag == lang)
                {
                    fence = Some((ch, len));
                    continue;
                }
                return Err(format!("Expected {lang} fence on line {}", n + 1));
            }
            let (depth, text) = if out.topics.is_empty() {
                (0, line.strip_prefix("# ").ok_or("Expected a root heading")?)
            } else {
                let indent = line.bytes().take_while(|b| *b == b' ').count();
                if indent % 2 != 0 {
                    return Err(format!("Use two spaces per topic level on line {}", n + 1));
                }
                let depth = 1 + indent / 2;
                if depth > 256 || depth > out.topics.last().unwrap().depth + 1 {
                    return Err(format!("Invalid topic depth on line {}", n + 1));
                }
                (
                    depth,
                    line[indent..]
                        .strip_prefix("- ")
                        .ok_or_else(|| format!("Expected a topic bullet on line {}", n + 1))?,
                )
            };
            let (title, mut fields) = footer(text)?;
            if let Some(raw) = fields.get("id") {
                let id = raw
                    .as_str()
                    .filter(|id| safe_id(id))
                    .ok_or_else(|| format!("Invalid topic ID on line {}", n + 1))?;
                if !ids.insert(id.to_string()) {
                    return Err(format!("Duplicate topic ID: {id}"));
                }
            }
            if let Some(old) = fields.remove("attachment") {
                let list = fields.entry("attachments").or_insert_with(|| json!([]));
                if let Some(list) = list.as_array_mut() {
                    list.push(old);
                }
            }
            let (checked, title) =
                if depth > 0 && fields.get("literalTaskPrefix") != Some(&Value::Bool(true)) {
                    if let Some(s) = title.strip_prefix("[x] ") {
                        (Some(true), s)
                    } else if let Some(s) = title.strip_prefix("[ ] ") {
                        (Some(false), s)
                    } else {
                        (None, title)
                    }
                } else {
                    (None, title)
                };
            fields.remove("literalTaskPrefix");
            out.topics.push(Topic {
                depth,
                title: title.into(),
                checked,
                fields,
            });
        }
        if out.topics.is_empty() || (section > 0 && section < 3 && !payload_read) {
            return Err("Incomplete BigThoughts document".into());
        }
        for t in &mut out.topics {
            if !t.fields.contains_key("id") {
                let id = unique_id(&ids, &t.title);
                ids.insert(id.clone());
                t.fields.insert("id".into(), json!(id));
            }
        }
        Ok(out)
    }
    #[cfg(test)]
    fn topic_line(t: &Topic) -> String {
        let mut s = String::new();
        if t.depth == 0 {
            s.push_str("# ");
        } else {
            s.push_str(&"  ".repeat(t.depth.saturating_sub(1)));
            s.push_str("- ");
        }
        match t.checked {
            Some(true) => s.push_str("[x] "),
            Some(false) => s.push_str("[ ] "),
            None => {}
        }
        s.push_str(&t.title.replace(['\n', '\r'], " "));
        s.push_str(" <!-- node: ");
        let mut fields = t.fields.clone();
        if t.depth > 0
            && t.checked.is_none()
            && (t.title.starts_with("[x] ") || t.title.starts_with("[ ] "))
        {
            fields.insert("literalTaskPrefix".into(), json!(true));
        }
        s.push_str(
            &Value::Object(fields)
                .to_string()
                .replace("--", "\\u002d\\u002d"),
        );
        s.push_str(" -->");
        s
    }
    // Preserve the original line endings, blank lines and all unedited records.
    #[cfg(test)]
    fn patch_topics(&self, source: &str) -> Option<String> {
        let old = Self::parse(source).ok()?;
        if self.links != old.links
            || self.style != old.style
            || self.notes != old.notes
            || self.topics.len() != old.topics.len()
        {
            return None;
        }
        let mut out = String::with_capacity(source.len());
        let mut index = 0;
        for (n, line) in source.split_inclusive('\n').enumerate() {
            if n == 0 || index == self.topics.len() || line.trim().is_empty() {
                out.push_str(line);
                continue;
            }
            let raw = line.trim_end_matches(['\r', '\n']);
            let topic = &self.topics[index];
            if old.topics[index] != *topic || !footer(raw).ok()?.1.contains_key("id") {
                out.push_str(&Self::topic_line(topic));
                out.push_str(&line[raw.len()..]);
            } else {
                out.push_str(line);
            }
            index += 1;
        }
        Some(out)
    }
    #[cfg(test)]
    pub fn save_text(&self, source: Option<&str>) -> Result<String> {
        let text = source
            .and_then(|s| self.patch_topics(s))
            .unwrap_or_else(|| self.markdown());
        let mut decoded = Self::parse(&text)?;
        for (a, b) in decoded.notes.iter_mut().zip(&self.notes) {
            if a.body.trim_matches('\n') == b.body.trim_matches('\n') {
                a.body.clone_from(&b.body);
            }
        }
        if decoded != *self {
            return Err(
                "Markdown would change the map. Check note headings, fences and topic metadata."
                    .into(),
            );
        }
        Ok(text)
    }
    #[cfg(test)]
    pub fn markdown(&self) -> String {
        let mut s = format!("{HEADER}\n\n");
        for (i, t) in self.topics.iter().enumerate() {
            s.push_str(&Self::topic_line(t));
            s.push('\n');
            if i == 0 {
                s.push('\n');
            }
        }
        if !self.links.is_empty() {
            s.push_str("\n<!-- bigthoughts:links -->\n\n```bigthoughts-links\n");
            for l in &self.links {
                s.push_str(&l.to_string());
                s.push('\n');
            }
            s.push_str("```\n");
        }
        if !self.style.is_empty() {
            s.push_str("\n<!-- bigthoughts:style -->\n\n```bigthoughts-style\n");
            s.push_str(&serde_json::to_string_pretty(&self.style).unwrap());
            s.push_str("\n```\n");
        }
        if !self.notes.is_empty() {
            s.push_str("\n<!-- bigthoughts:notes -->\n");
            for n in &self.notes {
                s.push_str(&format!(
                    "\n## {} <!-- note: {} -->\n\n{}\n",
                    n.title.replace(['\r', '\n'], " "),
                    n.id,
                    n.body.trim_matches('\n')
                ));
            }
        }
        s
    }
    pub fn branch_end(&self, at: usize) -> usize {
        let depth = self.topics[at].depth;
        (at + 1..self.topics.len())
            .find(|&i| self.topics[i].depth <= depth)
            .unwrap_or(self.topics.len())
    }
    /// Containment is independent of the relationships between graph vertices.
    pub fn graph_owner(&self, i: usize) -> Option<usize> {
        let mut depth = self.topics.get(i)?.depth;
        for j in (0..i).rev() {
            if depth == 0 {
                break;
            }
            let t = &self.topics[j];
            if t.depth < depth {
                if t.graph() {
                    return Some(j);
                }
                depth = t.depth;
            }
        }
        None
    }
    // Freeze legacy display-order colors before the first edit. Keep the
    // cursor on this page, not on whichever branch currently happens to be last.
    pub(crate) fn pin_branch_colors(&mut self) {
        let Some((root, topics)) = self.topics.split_first_mut() else {
            return;
        };
        if root.depth != 0 {
            return;
        }
        let mut next = root
            .fields
            .get("nextBranchOrder")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        for topic in topics.iter_mut().filter(|t| t.depth == 1) {
            if let Some(order) = topic.fields.get("branchOrder").and_then(Value::as_u64) {
                next = next.max(order.saturating_add(1));
            } else {
                topic.fields.insert("branchOrder".into(), json!(next));
                next = next.wrapping_add(1);
            }
        }
        if next != 0 && root.fields.get("nextBranchOrder").and_then(Value::as_u64) != Some(next) {
            root.fields.insert("nextBranchOrder".into(), json!(next));
        }
    }
    pub fn insert(&mut self, at: usize, depth: usize, title: &str) -> usize {
        // New ideas on two devices must not both become `topic-2`.
        let id = getrandom::u64()
            .map(|n| format!("n{n:016x}"))
            .unwrap_or_else(|_| {
                unique_id(&self.topics.iter().map(|t| t.id().into()).collect(), title)
            });
        let mut fields = json!({"id":id}).as_object().unwrap().clone();
        if depth == 1 && self.topics.first().is_some_and(|t| t.depth == 0) {
            if !self.topics[0].fields.contains_key("nextBranchOrder") {
                self.pin_branch_colors();
            }
            let root = &mut self.topics[0];
            let next = root
                .fields
                .get("nextBranchOrder")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            fields.insert("branchOrder".into(), json!(next));
            root.fields
                .insert("nextBranchOrder".into(), json!(next.wrapping_add(1)));
        }
        self.topics.insert(
            at,
            Topic {
                depth,
                title: title.into(),
                checked: None,
                fields,
            },
        );
        at
    }
    pub fn attach(&mut self, at: usize, path: String) {
        let entry = self.topics[at]
            .fields
            .entry("attachments")
            .or_insert_with(|| json!([]));
        if !entry.is_array() {
            *entry = json!([]);
        }
        let list = entry.as_array_mut().unwrap();
        if !list.iter().any(|v| v.as_str() == Some(path.as_str())) {
            list.push(json!(path));
        }
    }
}

pub fn media_name(path: &Path) -> String {
    format!(
        "{}.media",
        path.file_stem().and_then(|s| s.to_str()).unwrap_or("map")
    )
}
pub fn resolve_media(doc: &Path, relative: &str) -> Result<PathBuf> {
    if relative.contains(['\\', ':', '\0']) {
        return Err("Invalid local media path".into());
    }
    let p = Path::new(relative);
    if p.components().any(|c| !matches!(c, Component::Normal(_)))
        || p.components().count() < 2
        || p.components().next().unwrap().as_os_str() != media_name(doc).as_str()
    {
        return Err("File is outside the map media folder".into());
    }
    let parent = doc
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let dir = fs::canonicalize(parent).map_err(err)?;
    let expected = dir.join(media_name(doc));
    let root = fs::canonicalize(&expected).map_err(err)?;
    let file = fs::canonicalize(dir.join(p)).map_err(err)?;
    if root != expected || !file.starts_with(root) || !file.is_file() {
        return Err("File is outside the map media folder".into());
    }
    Ok(file)
}
pub fn save(path: &Path, text: &str) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(text.as_bytes())?;
    temp.as_file_mut().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn example_round_trip() {
        let d = Document::parse(include_str!("../docs/examples/estuary.md")).unwrap();
        assert_eq!(d.topics.len(), 23);
        assert_eq!(d.links.len(), 1);
        assert_eq!(d.notes.len(), 1);
        let text = d.markdown();
        assert_eq!(Document::parse(&text).unwrap().markdown(), text);
    }
    #[test]
    fn edits_preserve_unrelated_bytes() {
        let original = include_str!("../docs/examples/estuary.md").replace('\n', "\r\n");
        let mut d = Document::parse(&original).unwrap();
        assert_eq!(d.save_text(Some(&original)).unwrap(), original);
        d.topics[0].title = "Renamed".into();
        let saved = d.save_text(Some(&original)).unwrap();
        assert_eq!(
            original
                .lines()
                .zip(saved.lines())
                .filter(|(a, b)| a != b)
                .count(),
            1
        );
        assert_eq!(
            original.matches("\r\n").count(),
            saved.matches("\r\n").count()
        );
        assert_eq!(d, Document::parse(&saved).unwrap());
    }
    #[test]
    fn literal_task_and_ambiguous_note() {
        let mut d = Document::new();
        d.insert(1, 1, "[x] literal");
        assert_eq!(Document::parse(&d.save_text(None).unwrap()).unwrap(), d);
        d.notes.push(Note {
            id: "central-idea".into(),
            title: "Root".into(),
            body: "## Lookalike <!-- note: fake -->".into(),
        });
        assert!(d.save_text(None).is_err());
    }
    #[test]
    fn duplicate_and_skipped_depth_rejected() {
        assert!(Document::parse("<!-- bigthoughts:1 -->\n# Root <!-- node: {\"id\":\"a\"} -->\n- x <!-- node: {\"id\":\"a\"} -->").is_err());
        assert!(Document::parse("<!-- bigthoughts:1 -->\n# Root\n  - x").is_err());
    }
    #[test]
    fn note_fence_not_a_new_owner() {
        let s = "<!-- bigthoughts:1 -->\n# Root\n<!-- bigthoughts:notes -->\n## Note <!-- note: root -->\n~~~md\n## Not a note <!-- note: fake -->\n~~~\n";
        assert_eq!(Document::parse(s).unwrap().notes.len(), 1);
    }
    #[test]
    fn media_path_checks() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("map.md");
        fs::create_dir(dir.path().join("map.media")).unwrap();
        fs::write(dir.path().join("map.media/a.pdf"), b"x").unwrap();
        assert!(resolve_media(&p, "map.media/a.pdf").is_ok());
        assert!(resolve_media(&p, "map.media/../other.pdf").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc/passwd", dir.path().join("map.media/link")).unwrap();
            assert!(resolve_media(&p, "map.media/link").is_err());
        }
    }
}
