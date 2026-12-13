use crate::document::{Document, Note, Result, Topic};
use serde_json::{Value as V, json};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
};
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
#[derive(Default)]
struct Builder {
    doc: Document,
    ids: HashMap<String, String>,
}
impl Builder {
    fn add(&mut self, depth: usize, title: &str, external: Option<&str>) -> Result<usize> {
        let i = self.doc.topics.len();
        if i >= 19999 || depth > 256 || depth > self.doc.topics.last().map_or(0, |t| t.depth + 1) {
            return Err("Invalid or excessive outline depth/size".into());
        }
        let id = format!("i{i}");
        if let Some(key) = external
            && self.ids.insert(key.into(), id.clone()).is_some()
        {
            return Err("Duplicate node ID".into());
        }
        let (checked, title) = if depth > 0 && title.starts_with("[ ] ") {
            (Some(false), &title[4..])
        } else if depth > 0 && title.starts_with("[x] ") {
            (Some(true), &title[4..])
        } else {
            (None, title)
        };
        self.doc.topics.push(Topic {
            depth,
            title: title.replace(['\n', '\r'], " "),
            fields: json!({"id":id}).as_object().unwrap().clone(),
            checked,
        });
        Ok(i)
    }
    fn note(&mut self, i: usize, body: &str) {
        let t = &self.doc.topics[i];
        self.doc.notes.push(Note {
            id: t.id().into(),
            title: t.title.clone(),
            body: body.into(),
        });
    }
    fn relation(&mut self, a: &str, b: &str, label: &str) {
        if let (Some(a), Some(b)) = (self.ids.get(a), self.ids.get(b)) {
            self.doc.links.push(json!({"from":a,"to":b,"label":label}));
        }
    }
    fn tree(&mut self, v: &V, depth: usize) -> Result<()> {
        let text = v["text"]
            .as_str()
            .or(v["title"].as_str())
            .ok_or("Expected a text or title field")?;
        let i = self.add(depth, text, v["id"].as_str())?;
        if let Some(body) = v["notes"]
            .as_str()
            .or(v["notes"]["plain"]["content"].as_str())
        {
            self.note(i, body);
        }
        if let Some(kids) = v["children"]
            .as_array()
            .or(v["children"]["attached"].as_array())
        {
            for child in kids {
                self.tree(child, depth + 1)?;
            }
        }
        Ok(())
    }
    fn records(&mut self, header: &V, nodes: &[V]) -> Result<()> {
        let mut by_id = HashMap::new();
        for n in nodes {
            if let Some(id) = n["id"].as_str()
                && n["t"] != "rel"
                && by_id.insert(id, n).is_some()
            {
                return Err("Duplicate ID".into());
            }
        }
        let mut todo = vec![(header["root"].as_str().ok_or("Missing root")?, 0)];
        let mut seen = HashSet::new();
        while let Some((id, depth)) = todo.pop() {
            if !seen.insert(id) {
                return Err("Repeated child".into());
            }
            let n = by_id.get(id).ok_or("Unknown child")?;
            let i = self.add(depth, n["text"].as_str().unwrap_or(""), Some(id))?;
            if let Some(notes) = n["notes"].as_str() {
                self.note(i, notes);
            }
            let topic = &mut self.doc.topics[i];
            if i > 0 {
                topic.checked = n["done"].as_bool();
            }
            for key in ["due", "tags", "side", "pos", "link", "mapLink"] {
                if let Some(v) = n.get(key) {
                    topic.fields.insert(key.into(), v.clone());
                }
            }
            if n["collapsed"] == true {
                topic.fields.insert("folded".into(), true.into());
            }
            if let Some(kids) = n["children"].as_array() {
                for child in kids.iter().rev() {
                    todo.push((child.as_str().ok_or("Invalid child")?, depth + 1));
                }
            }
            if todo.is_empty() && seen.len() < by_id.len() {
                let mut extra = by_id
                    .keys()
                    .filter(|k| !seen.contains(**k) && by_id[**k]["parentId"].is_null())
                    .copied()
                    .collect::<Vec<_>>();
                extra.sort();
                todo.extend(extra.into_iter().map(|k| (k, 1)));
            }
        }
        if seen.len() != by_id.len() {
            return Err("Disconnected Mindroot map".into());
        }
        Ok(())
    }
    fn links(&mut self, links: &[V]) {
        for v in links {
            let get = |k: &str| v[k].as_str().unwrap_or("");
            self.relation(get("from"), get("to"), get("label"));
        }
    }
    fn xml(&mut self, s: &str, kind: &str, name: &str) -> Result<()> {
        let xml = roxmltree::Document::parse_with_options(
            s,
            roxmltree::ParsingOptions {
                nodes_limit: 200000,
                ..Default::default()
            },
        )
        .map_err(err)?;
        let tag = match kind {
            "opml" => "outline",
            "mm" => "node",
            _ => "topic",
        };
        let mut items = vec![];
        for n in xml.descendants().filter(|n| n.has_tag_name(tag)) {
            let depth = n
                .ancestors()
                .skip(1)
                .filter(|a| a.has_tag_name(tag))
                .take(257)
                .count();
            items.push((n, depth));
        }
        let multi = items.iter().filter(|(_, d)| *d == 0).count() > 1;
        if multi {
            self.add(0, name, None)?;
        }
        for (n, d) in items {
            let title = n
                .attribute("TEXT")
                .or(n.attribute("text"))
                .or(n.attribute("title"))
                .or_else(|| {
                    n.children()
                        .find(|c| c.has_tag_name("title"))
                        .and_then(|c| c.text())
                })
                .unwrap_or("");
            let i = self.add(
                d + usize::from(multi),
                title,
                n.attribute("ID").or(n.attribute("id")),
            )?;
            if let Some(link) = n.attribute("LINK").or(n.attribute("url")) {
                self.doc.topics[i].fields.insert("link".into(), json!(link));
            }
            if let Some(body) = n.attribute("_note") {
                self.note(i, body);
            }
        }
        for n in xml.descendants().filter(|n| n.has_tag_name("arrowlink")) {
            if let (Some(a), Some(b)) = (
                n.parent().and_then(|p| p.attribute("ID")),
                n.attribute("DESTINATION"),
            ) {
                self.relation(a, b, "");
            }
        }
        Ok(())
    }
    fn outline(&mut self, s: &str, name: &str) -> Result<()> {
        let mut lines = vec![];
        let mut heading = 0;
        let mut indent = vec![];
        for line in s.lines().filter(|l| !l.trim().is_empty()) {
            let t = line.trim_start();
            let h = t.bytes().take_while(|c| *c == b'#').count();
            let (depth, text) = if h > 0 && t[h..].starts_with(' ') {
                heading = h;
                indent.clear();
                (h - 1, t[h..].trim_start())
            } else {
                let spaces = line[..line.len() - t.len()]
                    .chars()
                    .map(|c| if c == '\t' { 4 } else { 1 })
                    .sum::<usize>();
                while indent.last().is_some_and(|a| *a > spaces) {
                    indent.pop();
                }
                if indent.last() != Some(&spaces) {
                    indent.push(spaces);
                }
                (
                    heading + indent.len() - 1,
                    ["- ", "* ", "+ "]
                        .iter()
                        .find_map(|s| t.strip_prefix(s))
                        .unwrap_or(t),
                )
            };
            lines.push((depth, text));
        }
        let first = lines.iter().map(|(d, _)| *d).min().unwrap_or(0);
        let multi = lines.iter().filter(|(d, _)| *d == first).count() > 1;
        if multi {
            self.add(0, name, None)?;
        }
        for (d, text) in lines {
            self.add(d - first + usize::from(multi), text, None)?;
        }
        Ok(())
    }
}
pub fn decode(ext: &str, name: &str, data: &[u8]) -> Result<Document> {
    let mut b = Builder::default();
    let text = || std::str::from_utf8(data).map_err(err);
    match ext {
        "mm" | "opml" => b.xml(text()?, ext, name)?,
        "md" | "txt" => b.outline(text()?, name)?,
        "xmind" => {
            let mut z = zip::ZipArchive::new(Cursor::new(data)).map_err(err)?;
            let modern = z.file_names().any(|k| k == "content.json");
            let mut content = String::new();
            z.by_name(if modern {
                "content.json"
            } else {
                "content.xml"
            })
            .map_err(err)?
            .take(16 * 1024 * 1024 + 1)
            .read_to_string(&mut content)
            .map_err(err)?;
            if content.len() > 16 * 1024 * 1024 {
                return Err("XMind content too large".into());
            }
            if modern {
                let sheets: Vec<V> = serde_json::from_str(&content).map_err(err)?;
                let multi = sheets.len() > 1;
                if multi {
                    b.add(0, name, None)?;
                }
                for sheet in sheets {
                    b.tree(&sheet["rootTopic"], usize::from(multi))?;
                    if let Some(links) = sheet["relationships"].as_array() {
                        for r in links {
                            if let (Some(a), Some(c)) = (r["end1Id"].as_str(), r["end2Id"].as_str())
                            {
                                b.relation(a, c, r["title"].as_str().unwrap_or(""));
                            }
                        }
                    }
                }
            } else {
                b.xml(&content, ext, name)?;
            }
        }
        "canvas" => {
            let v: V = serde_json::from_slice(data).map_err(err)?;
            b.add(0, name, None)?;
            let nodes = v["nodes"].as_array().ok_or("Expected Canvas nodes")?;
            for n in nodes {
                let title = ["text", "label", "file", "url"]
                    .iter()
                    .find_map(|k| n[k].as_str())
                    .unwrap_or("");
                let i = b.add(1, title, n["id"].as_str())?;
                if n["x"].is_number() && n["y"].is_number() {
                    let fields = &mut b.doc.topics[i].fields;
                    fields.insert("pos".into(), json!([n["x"], n["y"]]));
                    fields.insert("kind".into(), json!("floating"));
                }
            }
            if let Some(edges) = v["edges"].as_array() {
                for e in edges {
                    if let (Some(a), Some(c)) = (e["fromNode"].as_str(), e["toNode"].as_str()) {
                        b.relation(a, c, e["label"].as_str().unwrap_or(""));
                    }
                }
            }
        }
        "jsonl" => {
            let mut rows = text()?
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(serde_json::from_str::<V>)
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(err)?;
            if rows.is_empty() {
                return Err("Empty JSONL".into());
            }
            let h = rows.remove(0);
            if h["t"] != "map" || !matches!(h["v"].as_u64(), Some(2 | 3)) {
                return Err("Unsupported Mindroot version".into());
            }
            let rels: Vec<_> = rows.iter().filter(|v| v["t"] == "rel").cloned().collect();
            rows.retain(|v| v["t"] == "node");
            b.records(&h, &rows)?;
            b.links(&rels);
        }
        "json" => {
            let v: V = serde_json::from_slice(data).map_err(err)?;
            if let Some(nodes) = v["nodes"].as_object() {
                b.records(&v, &nodes.values().cloned().collect::<Vec<_>>())?;
                if let Some(links) = v["relations"].as_array() {
                    b.links(links);
                }
            } else {
                b.tree(&v, 0)?;
            }
        }
        _ => return Err("Unsupported import format".into()),
    }
    if b.doc.topics.is_empty() {
        return Err("No topics found".into());
    }
    Ok(b.doc)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outlines() {
        for (ext, s) in [
            ("md", "# A\n- B\n  - C"),
            ("txt", "A\n B\n  C"),
            (
                "mm",
                r#"<map><node TEXT="A"><node TEXT="B"><node TEXT="C"/></node></node></map>"#,
            ),
            (
                "opml",
                r#"<opml><body><outline text="A"><outline text="B"><outline text="C"/></outline></outline></body></opml>"#,
            ),
            (
                "json",
                r#"{"title":"A","children":[{"text":"B","children":[{"text":"C"}]}]}"#,
            ),
        ] {
            let d = decode(ext, "X", s.as_bytes()).unwrap();
            assert_eq!(d.topics[2].depth, 2);
            assert_eq!(d.topics[2].title, "C");
        }
    }
    #[test]
    fn relationships() {
        let c=decode("canvas","X",br#"{"nodes":[{"id":"a","text":"A"},{"id":"b","text":"B"}],"edges":[{"fromNode":"a","toNode":"b"}]}"#).unwrap();
        assert_eq!(c.links.len(), 1);
        let d=decode("jsonl","X",b"{\"t\":\"map\",\"v\":3,\"root\":\"r\"}\n{\"t\":\"node\",\"id\":\"r\",\"text\":\"Idea\"}").unwrap();
        assert_eq!(d.topics[0].title, "Idea");
    }
    #[test]
    fn xmind() {
        use std::io::Write;
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        z.start_file("content.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(
            br#"[{"rootTopic":{"title":"Top","children":{"attached":[{"title":"Leaf"}]}}}]"#,
        )
        .unwrap();
        let d = decode("xmind", "X", &z.finish().unwrap().into_inner()).unwrap();
        assert_eq!(d.topics[1].title, "Leaf");
    }
}
