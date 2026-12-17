use super::*;
use pulldown_cmark::{Event, Parser, Tag};
use std::{collections::HashSet, io::Cursor};

fn references(text: &str) -> impl Iterator<Item = String> + '_ {
    Parser::new(text).filter_map(|ev| match ev {
        Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
            Some(dest_url.replace("%20", " "))
        }
        _ => None,
    })
}
pub(super) fn branch(w: &Workspace, roots: &[usize], ext: &str) -> Result<Workspace> {
    let mut d = Document {
        style: w.doc.style.clone(),
        ..Default::default()
    };
    let first = *roots.first().ok_or("Select a branch")?;
    let multiple = roots.len() > 1;
    // A map needs one central idea. Don't include the original root's notes,
    // links or attachments when exporting a selection of disjoint branches.
    if multiple {
        d.insert(0, 0, &w.doc.topics[0].title);
    }
    let mut end = 0;
    for &i in roots {
        let base = w.doc.topics.get(i).ok_or("Select a branch")?.depth;
        if i < end {
            return Err("Overlapping export branches".into());
        }
        end = w.doc.branch_end(i);
        for mut topic in w.doc.topics[i..end].iter().cloned() {
            topic.depth = topic.depth - base + usize::from(multiple);
            d.topics.push(topic);
        }
    }
    let depth = if multiple {
        0
    } else {
        w.doc.topics[first].depth
    };
    let ids: HashSet<_> = d.topics.iter().map(|t| t.id().to_owned()).collect();
    let internal = |v: &Value| v.as_str().is_some_and(|id| ids.contains(id));
    d.notes = w
        .doc
        .notes
        .iter()
        .filter(|n| ids.contains(&n.id))
        .cloned()
        .collect();
    d.links = w
        .doc
        .links
        .iter()
        .filter(|l| internal(&l["from"]) && internal(&l["to"]))
        .cloned()
        .collect();
    for key in ["view", "slides", "filter", "groups"] {
        d.style.remove(key);
    }
    if let Some(levels) = d.style.get_mut("levels").and_then(Value::as_object_mut) {
        let old = std::mem::take(levels);
        levels.extend(old.into_iter().filter_map(|(key, value)| {
            let n = key.parse::<usize>().ok()?.checked_sub(depth)?;
            Some((n.to_string(), value))
        }));
    }
    for t in &mut d.topics {
        if let Some(members) = t.fields.get_mut("members").and_then(Value::as_array_mut) {
            members.retain(internal);
        }
        if t.string("link")
            .and_then(|s| s.strip_prefix('#'))
            .is_some_and(|id| !ids.contains(id))
        {
            t.fields.remove("link");
        }
        if let Some(jumps) = t.fields.get_mut("jumpLinks").and_then(Value::as_array_mut) {
            jumps.retain(|jump| jump["page"] == w.pages.id() && internal(&jump["topic"]));
            for jump in jumps {
                jump["page"] = json!("page-1");
            }
        }
        if t.depth == 0 {
            for k in [
                "side",
                "sideLocked",
                "members",
                "group",
                "frozen",
                "kind",
                "pos",
                "pinned",
                "connectorNote",
                "folded",
            ] {
                t.fields.remove(k);
            }
        }
        if !matches!(ext, "bts" | "itmz") {
            t.fields.remove("folded");
        }
    }
    let mut out = Workspace::fresh(d)?;
    let (latex, typst) = crate::preamble::sources(w);
    crate::preamble::store(&mut out, latex, typst);
    out.password = w.password.clone();
    let mut assets = HashSet::new();
    for t in &out.doc.topics {
        if let Some(file) = t.string("graphic") {
            assets.insert(file.to_string());
        }
        if matches!(ext, "bts" | "itmz") {
            assets.extend(t.attachments().map(str::to_owned));
            assets.extend(references(&t.title));
            for key in ["link", "icon", "attachment"] {
                if let Some(s) = t.string(key) {
                    assets.insert(s.to_string());
                }
            }
        }
    }
    for note in &out.doc.notes {
        assets.extend(references(&note.body));
    }
    if !matches!(ext, "json" | "opml" | "md" | "typ") {
        if let Some(font) = out.doc.style.get(crate::map_font::KEY) {
            for rel in ["file", "license"]
                .into_iter()
                .filter_map(|key| font[key].as_str())
            {
                if document::resolve_media(&w.path, rel).is_ok() {
                    assets.insert(rel.to_owned());
                }
            }
        }
        for rel in assets.into_iter().filter(|s| s.starts_with("map.media/")) {
            let file = document::resolve_media(&w.path, &rel)?;
            let dest = out.path.parent().unwrap().join(&rel);
            std::fs::create_dir_all(dest.parent().unwrap()).map_err(err)?;
            std::fs::copy(file, dest).map_err(err)?;
        }
    }
    Ok(out)
}
fn uuid(id: &str) -> String {
    let s = media::digest(id.as_bytes());
    format!(
        "{}-{}-4{}-8{}-{}",
        &s[..8],
        &s[8..12],
        &s[13..16],
        &s[17..20],
        &s[20..32]
    )
}
fn attr(xml: &mut String, key: &str, v: &str) {
    let _ = write!(
        xml,
        " {key}=\"{}\"",
        esc(v).replace('\r', "&#13;").replace('\t', "&#9;")
    );
}
pub(super) fn itmz(w: &Workspace) -> Result<Vec<u8>> {
    let d = &w.doc;
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><iThoughts version=\"4.0\"><topics>",
    );
    let l = Layout::with_typeface(d, 0, None, Some(d.topics.len()), None);
    let mut depth = 0;
    let mut total = 0;
    let notes: HashMap<_, _> = d
        .notes
        .iter()
        .map(|n| (n.id.as_str(), n.body.as_str()))
        .collect();
    for (i, t) in d.topics.iter().enumerate() {
        while depth > t.depth {
            xml.push_str("</topic>");
            depth -= 1;
        }
        depth += 1;
        xml.push_str("<topic");
        let id = uuid(t.id());
        attr(&mut xml, "uuid", &id);
        attr(&mut xml, "text", &t.title);
        if let Some(n) = l.nodes.get(i) {
            let off = n.rect.center()
                - n.parent
                    .map_or(eframe::egui::Pos2::ZERO, |p| l.nodes[p].rect.center());
            attr(
                &mut xml,
                "position",
                &format!("{{{:.2},{:.2}}}", off.x, off.y),
            );
        }
        if t.folded() {
            attr(&mut xml, "folded", "1");
        }
        if let Some(k @ ("floating" | "callout")) = t.string("kind") {
            attr(&mut xml, k, "1");
        }
        if t.fields.get("boundary") == Some(&Value::Bool(true)) {
            attr(&mut xml, "boundary", "1");
        }
        if let Some(link) = t.string("link") {
            if let Some(local) = link.strip_prefix('#') {
                attr(&mut xml, "link", &format!("#{}", uuid(local)));
            } else {
                attr(&mut xml, "link", link);
            }
        }
        for k in ["shape", "text-font", "text-alignment"] {
            if let Some(value) = t.string(&format!("itmz:{k}")) {
                attr(&mut xml, k, value);
            }
        }
        if let Some(ic) = t.string("sourceIcon").or(t.string("icon")) {
            attr(&mut xml, "icon1", ic);
        }
        if let Some(v) = t.fields.get("imageWidth") {
            attr(&mut xml, "image-width", &v.to_string());
        }
        for (key, name) in [
            ("fontSize", "text-size"),
            ("textWidth", "text-width"),
            ("fill", "color"),
            ("textColor", "text-color"),
        ] {
            if let Some(v) = canvas::style(d, t, key) {
                attr(
                    &mut xml,
                    name,
                    v.as_str().unwrap_or(&v.to_string()).trim_start_matches('#'),
                );
            }
        }
        if let Some(task) = t.fields.get("task") {
            for (key, name) in [
                ("priority", "task-priority"),
                ("progress", "task-progress"),
                ("start", "task-start"),
                ("due", "task-due"),
                ("effort", "task-effort"),
                ("cost", "cost"),
            ] {
                if let Some(v) = task.get(key) {
                    attr(&mut xml, name, v.as_str().unwrap_or(&v.to_string()));
                }
            }
            if let Some(rs) = task["resources"].as_array() {
                attr(
                    &mut xml,
                    "resources",
                    &rs.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(","),
                );
            }
        }
        if let Some(done) = t.checked
            && t.fields
                .get("task")
                .and_then(|v| v.get("progress"))
                .is_none()
        {
            attr(&mut xml, "task-progress", if done { "100" } else { "0" });
        }
        let mut note = notes.get(t.id()).copied().unwrap_or_default().to_owned();
        let mut files = t.string("graphic").into_iter().chain(t.attachments());
        let main = files.next();
        let mut seen = HashSet::new();
        for (file, primary) in main
            .into_iter()
            .map(|s| (s.to_string(), true))
            .chain(files.map(|s| (s.to_string(), false)))
            .chain(
                references(&note)
                    .filter(|s| s.starts_with("map.media/"))
                    .map(|s| (s, false)),
            )
            .collect::<Vec<_>>()
        {
            if !seen.insert((file.clone(), primary)) {
                continue;
            }
            let path = document::resolve_media(&w.path, &file)?;
            let name = path.file_name().unwrap().to_string_lossy();
            let key = if primary {
                let aid = uuid(&format!("asset:{id}"));
                attr(&mut xml, "att-id", &aid);
                attr(&mut xml, "att-name", &name);
                format!("assets/{aid}/{name}")
            } else {
                if note.contains(&file) {
                    note = note.replace(&file, &name);
                } else {
                    let _ = write!(note, "\n\n[{name}]({name})");
                }
                format!("notes/{id}/{name}")
            };
            let data = media::read_file(&path, media::MAX_FILE)?;
            total += data.len();
            if total > 128 * 1024 * 1024 {
                return Err("ITMZ media limit exceeded".into());
            }
            z.start_file(key, options).map_err(err)?;
            z.write_all(&data).map_err(err)?;
        }
        if !note.is_empty() {
            attr(&mut xml, "note", &note);
        }
        xml.push('>');
    }
    xml.push_str(&"</topic>".repeat(depth));
    xml.push_str("</topics><relationships>");
    for (i, link) in d.links.iter().enumerate() {
        xml.push_str("<relationship type=\"0\"");
        attr(&mut xml, "uuid", &uuid(&format!("rel:{i}")));
        for (key, name) in [("from", "end1-uuid"), ("to", "end2-uuid")] {
            attr(
                &mut xml,
                name,
                &uuid(link[key].as_str().ok_or("Invalid relationship")?),
            );
        }
        attr(
            &mut xml,
            "center-text",
            link["label"].as_str().unwrap_or_default(),
        );
        attr(
            &mut xml,
            "end2-style",
            if link["end"] == "arrow" { "1" } else { "0" },
        );
        if link["start"] == "arrow" {
            attr(&mut xml, "end1-style", "1");
        }
        if let (Some(x), Some(y)) = (link["bend"][0].as_f64(), link["bend"][1].as_f64()) {
            attr(&mut xml, "b-offset", &format!("{{{x},{y}}}"));
        }
        if let Some(c) = link["color"].as_str() {
            attr(&mut xml, "color", c.trim_start_matches('#'));
        }
        xml.push_str("/>");
    }
    xml.push_str("</relationships>");
    let mut groups = std::collections::BTreeMap::new();
    for t in &d.topics {
        if let Some(group) = t.string("group") {
            groups.entry(group).or_insert_with(Vec::new).push(t.id());
        }
    }
    if !groups.is_empty() {
        xml.push_str("<groups>");
        for (g, items) in groups {
            xml.push_str("<group type=\"0\"");
            attr(&mut xml, "uuid", &uuid(g));
            for (n, item) in items.iter().enumerate() {
                attr(&mut xml, &format!("member{n}"), &uuid(item));
            }
            xml.push_str("/>");
        }
        xml.push_str("</groups>");
    }
    xml.push_str("</iThoughts>");
    let mut style = String::from("<style version=\"2\"");
    if let Some(v) = d.style.get("connectors").and_then(|v| v["width"].as_f64()) {
        attr(&mut style, "linkThickness", &v.to_string());
    }
    style.push('>');
    if let Some(levels) = d.style.get("levels").and_then(Value::as_object) {
        for (n, level) in levels {
            style.push_str("<level");
            attr(&mut style, "n", n);
            if let Some(sz) = level["fontSize"].as_f64() {
                attr(&mut style, "textFontSize", &sz.to_string());
            }
            style.push_str("/>");
        }
    }
    style.push_str("</style>");
    z.start_file("style.xml", options).map_err(err)?;
    z.write_all(style.as_bytes()).map_err(err)?;
    roxmltree::Document::parse(&xml).map_err(err)?;
    z.start_file("mapdata.xml", options).map_err(err)?;
    z.write_all(xml.as_bytes()).map_err(err)?;
    Ok(z.finish().map_err(err)?.into_inner())
}
