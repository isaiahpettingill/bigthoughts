//! Git working format. IDs, not array offsets or physical lines, are the merge keys.
use crate::document::{Document, Note, Result, Topic, safe_id};
use serde_json::{Value as V, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
pub type Table = BTreeMap<String, V>;
fn table(d: &Document) -> Result<Table> {
    let mut out = Table::new();
    let mut stack: Vec<String> = vec![];
    out.insert(
        "map".into(),
        json!({"t":"map","bigthoughts":1,"root":d.topics[0].id(),"style":d.style}),
    );
    for t in &d.topics {
        if t.depth > stack.len() {
            return Err("Missing parent".into());
        }
        stack.truncate(t.depth);
        let id = t.id();
        let key = format!("node:{id}");
        let mut attrs = t.fields.clone();
        attrs.remove("id");
        if let Some(parent) = stack.last() {
            out.get_mut(&format!("node:{parent}")).unwrap()["children"]
                .as_array_mut()
                .unwrap()
                .push(json!(id));
        }
        let row = json!({"t":"node","id":id,"parentId":stack.last(),"children":[],"text":t.title,"checked":t.checked,"fields":attrs});
        if out.insert(key, row).is_some() {
            return Err("Duplicate topic ID".into());
        }
        stack.push(id.into());
    }
    for note in &d.notes {
        if out
            .insert(
                format!("note:{}", note.id),
                json!({"t":"note","id":note.id,"title":note.title,"body":note.body}),
            )
            .is_some()
        {
            return Err("Multiple notes for one topic".into());
        }
    }
    for link in &d.links {
        let id = link["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{}:{}", link["from"], link["to"]));
        let mut key = id.clone();
        let mut i = 1;
        while out.contains_key(&format!("rel:{key}")) {
            i += 1;
            key = format!("{id}:{i}");
        }
        out.insert(
            format!("rel:{key}"),
            json!({"t":"rel","id":key,"link":link}),
        );
    }
    Ok(out)
}
#[cfg(test)]
pub fn encode(d: &Document) -> Result<String> {
    encode_project(d, None)
}
pub fn encode_project(d: &Document, project: Option<&V>) -> Result<String> {
    let mut rows = table(d)?;
    if let Some(p) = project {
        rows.get_mut("map").unwrap()["project"] = p.clone();
    }
    let mut s = String::new();
    for row in rows.values() {
        s.push_str(&row.to_string());
        s.push('\n');
    }
    parse(&s)?;
    Ok(s)
}
fn read(s: &str) -> Result<Table> {
    let mut rows = Table::new();
    for l in s.lines().filter(|l| !l.trim().is_empty()) {
        let row: V = serde_json::from_str(l).map_err(|e| e.to_string())?;
        let key = match row["t"].as_str() {
            Some("map") if matches!(row["bigthoughts"].as_u64(), Some(1 | 2)) => "map".into(),
            Some(k @ ("node" | "note" | "rel")) => {
                format!("{k}:{}", row["id"].as_str().ok_or("Missing record ID")?)
            }
            _ => return Err("Unknown JSONL format or record".into()),
        };
        if rows.insert(key, row).is_some() {
            return Err("Duplicate record".into());
        }
    }
    Ok(rows)
}
fn string(v: &V) -> Result<String> {
    v.as_str().map(str::to_owned).ok_or("Expected text".into())
}
fn build(rows: &Table, repair: bool) -> Result<(Document, usize)> {
    let h = rows.get("map").ok_or("Missing map header")?;
    let root = string(&h["root"])?;
    let mut d = Document {
        style: h["style"].as_object().ok_or("Invalid style")?.clone(),
        ..Default::default()
    };
    let mut nodes = BTreeMap::new();
    let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for v in rows.values().filter(|v| v["t"] == "node") {
        let id = string(&v["id"])?;
        if !safe_id(&id) {
            return Err("Invalid topic ID".into());
        }
        nodes.insert(id, v);
    }
    if !nodes.contains_key(&root) || nodes.len() > 20_000 {
        return Err("Missing root or too many topics".into());
    }
    let mut linked = HashSet::new();
    for (id, v) in &nodes {
        for child in v["children"].as_array().ok_or("Invalid children")? {
            let c = string(child)?;
            if c != root
                && nodes.get(&c).is_some_and(|n| n["parentId"] == *id)
                && linked.insert(c.clone())
            {
                children.entry(id.clone()).or_default().push(c);
            } else if !repair {
                return Err("Inconsistent child list".into());
            }
        }
    }
    let mut rescued = 0;
    for (id, v) in &nodes {
        if id != &root && !linked.contains(id) {
            if !repair {
                return Err("Disconnected topic".into());
            }
            let p = v["parentId"]
                .as_str()
                .filter(|p| nodes.contains_key(*p))
                .unwrap_or(&root);
            children.entry(p.into()).or_default().push(id.clone());
            rescued += 1;
        }
    }
    let mut remaining: BTreeSet<_> = nodes.keys().cloned().collect();
    let mut stack = vec![(root.clone(), 0)];
    loop {
        while let Some((id, depth)) = stack.pop() {
            if !remaining.remove(&id) {
                continue;
            }
            if depth > 256 {
                return Err("Too many topic levels".into());
            }
            let v = nodes[&id];
            let mut fields = v["fields"]
                .as_object()
                .ok_or("Invalid topic fields")?
                .clone();
            fields.insert("id".into(), json!(id));
            d.topics.push(Topic {
                depth,
                title: string(&v["text"])?,
                checked: v["checked"].as_bool(),
                fields,
            });
            if let Some(kids) = children.get(&id) {
                stack.extend(kids.iter().rev().map(|c| (c.clone(), depth + 1)));
            }
        }
        let Some(id) = remaining.first() else { break };
        if !repair {
            return Err("Topic cycle".into());
        }
        rescued += 1;
        stack.push((id.clone(), 1));
    }
    for v in rows.values() {
        match v["t"].as_str() {
            Some("note") => d.notes.push(Note {
                id: string(&v["id"])?,
                title: string(&v["title"])?,
                body: string(&v["body"])?,
            }),
            Some("rel") => {
                let l = &v["link"];
                if !l.is_object() {
                    return Err("Invalid relationship".into());
                }
                if !repair
                    || ["from", "to"]
                        .iter()
                        .all(|k| l[k].as_str().is_some_and(|id| nodes.contains_key(id)))
                {
                    d.links.push(l.clone());
                }
            }
            _ => {}
        }
    }
    Ok((d, rescued))
}
pub fn parse(s: &str) -> Result<Document> {
    build(&read(s)?, false).map(|p| p.0)
}

#[cfg(not(target_os = "android"))]
pub mod merge {
    use super::*;
    use serde_json::Map;
    #[derive(Debug, Clone)]
    pub struct Conflict {
        pub path: String,
        pub base: String,
        pub local: String,
        pub remote: String,
    }
    pub struct Outcome {
        pub doc: Document,
        pub conflicts: Vec<Conflict>,
        pub project: Option<V>,
        pub rescued: usize,
    }
    fn show(v: Option<&V>) -> String {
        v.map(|v| {
            v.as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| v.to_string())
        })
        .unwrap_or_else(|| "(deleted)".into())
    }
    fn field(
        path: &str,
        b: Option<&V>,
        l: Option<&V>,
        r: Option<&V>,
        choices: &[bool],
        conflicts: &mut Vec<Conflict>,
    ) -> Option<V> {
        if l == r || r == b {
            return l.cloned();
        }
        if l == b {
            return r.cloned();
        }
        if let (Some(V::Object(lo)), Some(V::Object(ro))) = (l, r) {
            let mut o = Map::new();
            for k in lo.keys().chain(ro.keys()).collect::<BTreeSet<_>>() {
                if let Some(v) = field(
                    &format!("{path}.{k}"),
                    b.and_then(|x| x.get(k)),
                    lo.get(k),
                    ro.get(k),
                    choices,
                    conflicts,
                ) {
                    o.insert(k.clone(), v);
                }
            }
            return Some(V::Object(o));
        }
        if (path.ends_with(".children")
            || path.ends_with(".attachments")
            || path.ends_with(".tags"))
            && let (Some(V::Array(lo)), Some(V::Array(ro))) = (l, r)
        {
            let old = b
                .and_then(V::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let mut result: Vec<_> = lo
                .iter()
                .filter(|x| !old.contains(x) || ro.contains(x))
                .cloned()
                .collect();
            for (i, x) in ro.iter().enumerate() {
                if !old.contains(x) && !result.contains(x) {
                    let at = ro[..i]
                        .iter()
                        .rev()
                        .find_map(|p| result.iter().position(|v| v == p))
                        .map_or(0, |i| i + 1);
                    result.insert(at, x.clone());
                }
            }
            return Some(V::Array(result));
        }
        let remote = choices.get(conflicts.len()).copied().unwrap_or(l.is_none());
        conflicts.push(Conflict {
            path: path.into(),
            base: show(b),
            local: show(l),
            remote: show(r),
        });
        if remote { r.cloned() } else { l.cloned() }
    }
    pub fn three_way(base: &str, local: &str, remote: &str, choices: &[bool]) -> Result<Outcome> {
        let (b, l, r) = (read(base)?, read(local)?, read(remote)?);
        let mut conflicts = vec![];
        let mut out = Table::new();
        if b.get("map").map(|m| &m["root"]) != l.get("map").map(|m| &m["root"])
            || b.get("map").map(|m| &m["root"]) != r.get("map").map(|m| &m["root"])
        {
            return Err("Different map roots".into());
        }
        for key in l.keys().chain(r.keys()).collect::<BTreeSet<_>>() {
            if let Some(v) = field(
                key,
                b.get(key),
                l.get(key),
                r.get(key),
                choices,
                &mut conflicts,
            ) {
                out.insert(key.clone(), v);
            }
        }
        let (doc, rescued) = build(&out, true)?;
        for c in &mut conflicts {
            if let Some((key, field)) = c.path.split_once('.')
                && let Some(title) = b
                    .get(key)
                    .and_then(|v| v["text"].as_str().or(v["title"].as_str()))
            {
                c.path = format!("{title}  ·  {field}");
            }
        }
        Ok(Outcome {
            doc,
            project: out["map"].get("project").cloned(),
            conflicts,
            rescued,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delete_vs_edit_is_reviewable_and_children_survive() {
        let mut base = Document::new();
        base.insert(1, 1, "Branch");
        let mut local = base.clone();
        local.topics.pop();
        let mut remote = base.clone();
        remote.topics[1].title = "Edited elsewhere".into();
        remote.insert(2, 2, "New child");
        let (b, l, r) = (
            encode(&base).unwrap(),
            encode(&local).unwrap(),
            encode(&remote).unwrap(),
        );
        let kept = merge::three_way(&b, &l, &r, &[true]).unwrap();
        assert_eq!(kept.conflicts.len(), 1);
        assert_eq!(kept.doc.topics[1].title, "Edited elsewhere");
        assert_eq!(kept.doc.topics[2].depth, 2);
        let deleted = merge::three_way(&b, &l, &r, &[false]).unwrap();
        assert_eq!(deleted.doc.topics.len(), 2);
        assert_eq!(deleted.doc.topics[1].title, "New child");
        assert_eq!(deleted.doc.topics[1].depth, 1);
        assert_eq!(deleted.rescued, 1);
    }
    #[test]
    fn merges_and_conflicts() {
        let d = Document::parse(include_str!("../docs/examples/estuary.md")).unwrap();
        let b = encode(&d).unwrap();
        assert_eq!(parse(&b).unwrap(), d);
        let mut l = d.clone();
        let mut r = d;
        l.topics[1].title = "Local".into();
        r.topics[1].fields.insert("tags".into(), json!(["blue"]));
        let ls = encode(&l).unwrap();
        assert_eq!(ls.lines().zip(b.lines()).filter(|(x, y)| x != y).count(), 1);
        let m = merge::three_way(&b, &ls, &encode(&r).unwrap(), &[]).unwrap();
        assert!(m.conflicts.is_empty());
        assert_eq!(m.doc.topics[1].fields["tags"][0], "blue");
        assert_eq!(m.doc.topics[1].title, "Local");
        r.topics[1].title = "Remote".into();
        l.insert(1, 1, "A");
        r.insert(1, 1, "B");
        let m = merge::three_way(&b, &encode(&l).unwrap(), &encode(&r).unwrap(), &[true]).unwrap();
        assert_eq!(m.doc.topics.len(), 25);
        assert_eq!(m.conflicts.len(), 1);
        assert_eq!(m.doc.topics[3].title, "Remote");
    }
}
