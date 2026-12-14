use crate::document::{Document, Note, Obj, Result, Topic};
use crate::media::digest;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Cursor, Read, Seek},
    path::Path,
};
use zip::ZipArchive;

const XML_LIMIT: u64 = 16 * 1024 * 1024;
const MEDIA_LIMIT: u64 = 32 * 1024 * 1024;
const TOTAL_LIMIT: usize = 128 * 1024 * 1024;
pub struct Imported {
    pub doc: Document,
    pub media: HashMap<String, Vec<u8>>,
    pub warnings: Vec<String>,
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn member<R: Read + Seek>(z: &mut ZipArchive<R>, name: &str, limit: u64) -> Result<Vec<u8>> {
    let mut f = z.by_name(name).map_err(err)?;
    if f.size() > limit {
        return Err(format!("Archive member exceeds size limit: {name}"));
    }
    let mut b = Vec::new();
    (&mut f).take(limit + 1).read_to_end(&mut b).map_err(err)?;
    if b.len() as u64 > limit {
        return Err("Archive member exceeds size limit".into());
    }
    Ok(b)
}
fn mapped_color(s: &str) -> Option<String> {
    let h = s.trim_start_matches('#');
    if !h.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match h.len() {
        6 => Some(format!("#{h}")),
        8 => Some(format!("#{}{}", &h[2..], &h[..2])),
        _ => None,
    }
}
fn point(s: &str) -> Option<[f64; 2]> {
    let (x, y) = s.trim_matches(['{', '}']).split_once(',')?;
    let p = [x.trim().parse::<f64>().ok()?, y.trim().parse::<f64>().ok()?];
    p.iter()
        .all(|v| v.is_finite() && v.abs() < 1e7)
        .then_some(p)
}
fn ext(s: &str) -> String {
    Path::new(s)
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| s.len() <= 12 && !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric()))
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "bin".into())
}
fn archive_key(key: &str) -> bool {
    !key.starts_with('/')
        && !key.contains(['\\', ':', '\0'])
        && key
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..")
}
fn load_asset<R: Read + Seek>(
    z: &mut ZipArchive<R>,
    key: &str,
    media: &mut HashMap<String, Vec<u8>>,
    used: &mut usize,
) -> Result<String> {
    if !archive_key(key) {
        return Err("Unsafe archive member path".into());
    }
    let bytes = member(z, key, MEDIA_LIMIT)?;
    let dig = digest(&bytes);
    let name = format!("map.media/{}.{ext}", &dig[..24], ext = ext(key));
    if !media.contains_key(&name) {
        *used += bytes.len();
        if *used > TOTAL_LIMIT {
            return Err("Total imported media limit exceeded".into());
        }
        media.insert(name.clone(), bytes);
    }
    Ok(name)
}
pub fn read(path: &Path) -> Result<Imported> {
    read_archive(File::open(path).map_err(err)?)
}
fn read_archive<R: Read + Seek>(reader: R) -> Result<Imported> {
    let mut z = ZipArchive::new(reader).map_err(err)?;
    if z.len() > 20_000 {
        return Err("Too many archive entries".into());
    }
    let names: Vec<_> = z.file_names().map(str::to_owned).collect();
    let legacy = !names.iter().any(|n| n == "mapdata.xml");
    let (raw, style) = if legacy {
        let b = member(&mut z, "map.itm", XML_LIMIT)?;
        let d = plist::Value::from_reader(Cursor::new(b)).map_err(err)?;
        let dict = d
            .as_dictionary()
            .ok_or("Expected a legacy plist dictionary")?;
        (
            dict.get("MapData")
                .and_then(plist::Value::as_string)
                .ok_or("Missing legacy MapData")?
                .to_owned(),
            dict.get("MapStyle")
                .and_then(plist::Value::as_string)
                .map(str::to_owned),
        )
    } else {
        let raw = String::from_utf8(member(&mut z, "mapdata.xml", XML_LIMIT)?).map_err(err)?;
        let style = names
            .iter()
            .any(|n| n == "style.xml")
            .then(|| {
                member(&mut z, "style.xml", XML_LIMIT)
                    .and_then(|b| String::from_utf8(b).map_err(err))
            })
            .transpose()?;
        (raw, style)
    };
    let xml = roxmltree::Document::parse(raw.trim_start_matches('\u{feff}')).map_err(err)?;
    let root = xml.root_element();
    if !matches!(root.tag_name().name(), "iThoughts" | "iThoughtsRelative") {
        return Err("Unrecognized ITMZ document".into());
    }
    let topics = root
        .children()
        .find(|n| n.has_tag_name("topics"))
        .ok_or("Missing ITMZ topic tree")?;
    let mut doc = Document::default();
    let mut media = HashMap::new();
    let mut warnings =
        vec!["Some original styles, icons and query rules may not translate.".into()];
    let mut used = 0;
    if legacy {
        warnings
            .push("Legacy rich text archives were not decoded; plain text was imported.".into());
    }
    let mut ids = HashMap::<String, String>::new();
    let mut seen = HashSet::new();
    let roots: Vec<_> = topics
        .children()
        .filter(|n| n.has_tag_name("topic"))
        .collect();
    if roots.len() > 1 {
        doc = Document::new();
        doc.topics[0].title = "Imported map".into();
        seen.insert("central-idea".to_owned());
    }
    for n in topics.descendants().filter(|n| n.has_tag_name("topic")) {
        let depth = n
            .ancestors()
            .skip(1)
            .filter(|a| a.has_tag_name("topic"))
            .take(257)
            .count()
            + usize::from(roots.len() > 1);
        if depth > 256 || doc.topics.len() >= 20_000 {
            return Err("Imported topic limit exceeded".into());
        }
        let uuid = n.attribute("uuid").unwrap_or("");
        let normalized = uuid.to_ascii_lowercase();
        let mut id = if !normalized.is_empty()
            && normalized.len() <= 54
            && normalized
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            format!("t-{normalized}")
        } else {
            format!("topic-{}", doc.topics.len() + 1)
        };
        if !seen.insert(id.clone()) {
            id = format!("import-{}", doc.topics.len() + 1);
            seen.insert(id.clone());
        }
        if !normalized.is_empty() {
            ids.entry(normalized.clone()).or_insert(id.clone());
        }
        let title = n
            .attribute("text")
            .or(n.attribute("txt"))
            .unwrap_or("")
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let mut fields = Obj::new();
        fields.insert("id".into(), json!(id));
        let pos = n
            .attribute("position")
            .and_then(point)
            .or_else(|| point(&format!("{},{}", n.attribute("x")?, n.attribute("y")?)));
        if let Some(p) = pos {
            fields.insert("pos".into(), json!(p));
            if depth == 1 && p[0] != 0.0 {
                fields.insert(
                    "side".into(),
                    json!(if p[0] < 0.0 { "left" } else { "right" }),
                );
            }
        }
        if n.attribute("folded") == Some("1") {
            fields.insert("folded".into(), json!(true));
        }
        if n.attribute("floating") == Some("1") {
            fields.insert("kind".into(), json!("floating"));
        }
        if n.attribute("callout") == Some("1") {
            fields.insert("kind".into(), json!("callout"));
        }
        if let Some(link) = n.attribute("link") {
            fields.insert("link".into(), json!(link));
        }
        if n.attribute("boundary") == Some("1") {
            fields.insert("boundary".into(), true.into());
        }
        if let Some(icon) = n.attribute("icon1").filter(|s| !s.is_empty()) {
            fields.insert("sourceIcon".into(), json!(icon));
            let name = match icon {
                "alert" => "triangle-alert",
                "question" => "circle-help",
                "hand-thumb-up" => "thumbs-up",
                "view" => "eye",
                other => other.strip_prefix("lucide:").unwrap_or("bookmark"),
            };
            fields.insert("icon".into(), json!(format!("lucide:{name}")));
        }
        for key in ["shape", "text-font", "text-alignment", "task-progress"] {
            if let Some(value) = n.attribute(key) {
                fields.insert(format!("itmz:{key}"), json!(value));
            }
        }
        let mut s = Obj::new();
        for (old, new) in [
            ("color", "fill"),
            ("topcol", "fill"),
            ("text-color", "textColor"),
        ] {
            if let Some(c) = n.attribute(old).and_then(mapped_color) {
                s.insert(new.into(), json!(c));
            }
        }
        for (old, new) in [
            ("text-width", "textWidth"),
            ("image-width", "imageWidth"),
            ("text-size", "fontSize"),
        ] {
            if let Some(v) = n
                .attribute(old)
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v > 0.)
            {
                if new == "imageWidth" {
                    fields.insert(new.into(), json!(v));
                } else {
                    s.insert(new.into(), json!(v));
                }
            }
        }
        if !s.is_empty() {
            fields.insert("style".into(), Value::Object(s));
        }
        let mut task = Obj::new();
        let progress = n
            .attribute("task-progress")
            .and_then(|s| s.parse::<u16>().ok());
        if let Some(p) = progress.filter(|p| *p <= 100) {
            task.insert("progress".into(), json!(p));
        }
        if let Some(p) = n
            .attribute("task-priority")
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|p| (1..=5).contains(p))
        {
            task.insert("priority".into(), json!(p));
        }
        for (old, new) in [
            ("task-effort", "effort"),
            ("cost-type", "currency"),
            ("task-start", "start"),
            ("task-due", "due"),
            ("cost", "cost"),
        ] {
            if let Some(v) = n.attribute(old) {
                task.insert(new.into(), json!(v));
            }
        }
        if let Some(v) = n.attribute("resources") {
            task.insert(
                "resources".into(),
                json!(
                    v.split(',')
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .collect::<Vec<_>>()
                ),
            );
        }
        if !task.is_empty() {
            fields.insert("task".into(), Value::Object(task));
        }
        if let Some(a) = n.attribute("att-id").or(n.attribute("attID")) {
            let fname = n.attribute("att-name").or(n.attribute("attName"));
            let found = names
                .iter()
                .filter(|k| {
                    k.split_once('/')
                        .and_then(|(part, rest)| {
                            rest.split_once('/').map(|(id, file)| (part, id, file))
                        })
                        .is_some_and(|(part, id, file)| {
                            part == "assets" && id.eq_ignore_ascii_case(a) && !file.contains('/')
                        })
                })
                .collect::<Vec<_>>();
            let key = fname
                .and_then(|name| {
                    found
                        .iter()
                        .find(|k| k.rsplit('/').next() == Some(name))
                        .copied()
                })
                .or_else(|| (found.len() == 1).then(|| found[0]));
            if let Some(key) = key {
                match load_asset(&mut z, key, &mut media, &mut used) {
                    Ok(path) => {
                        if matches!(
                            ext(key).as_str(),
                            "svg" | "png" | "jpg" | "jpeg" | "webp" | "gif"
                        ) {
                            fields.insert("graphic".into(), json!(path));
                        } else {
                            fields.insert("attachments".into(), json!([path]));
                        }
                    }
                    Err(e) => warnings.push(e),
                }
            } else {
                warnings.push(format!("Could not resolve an attachment for {title}"));
            }
        }
        if let Some(note) = n.attribute("note") {
            let mut body = note.to_owned();
            for key in names.iter().filter(|key| {
                key.split_once('/')
                    .and_then(|(part, rest)| {
                        rest.split_once('/').map(|(id, file)| (part, id, file))
                    })
                    .is_some_and(|(p, id, f)| {
                        p == "notes" && id.eq_ignore_ascii_case(uuid) && !f.contains('/')
                    })
            }) {
                if let Ok(new) = load_asset(&mut z, key, &mut media, &mut used)
                    && let Some(old) = key.rsplit('/').next()
                {
                    body = body
                        .replace(&format!("]({old})"), &format!("]({new})"))
                        .replace(&format!("]: {old}"), &format!("]: {new}"));
                }
            }
            doc.notes.push(Note {
                id: id.clone(),
                title: if title.is_empty() {
                    "Note".into()
                } else {
                    title.clone()
                },
                body,
            });
        }
        let checked = if depth > 0 && (progress.is_some() || n.has_attribute("complete")) {
            Some(progress == Some(100) || n.attribute("complete") == Some("1"))
        } else {
            None
        };
        doc.topics.push(Topic {
            depth,
            title,
            checked,
            fields,
        });
    }
    if doc.topics.is_empty() {
        return Err("Empty ITMZ map".into());
    }
    let mut membership = HashMap::new();
    for (i, group) in root
        .descendants()
        .filter(|n| n.has_tag_name("group"))
        .enumerate()
    {
        for a in group
            .attributes()
            .filter(|a| a.name().starts_with("member"))
        {
            if let Some(id) = ids.get(&a.value().to_ascii_lowercase()) {
                membership.insert(id.clone(), format!("import-group-{i}"));
            }
        }
    }
    for t in &mut doc.topics {
        if let Some(group) = membership.get(t.id()) {
            t.fields.insert("group".into(), json!(group));
        }
        if let Some(Value::String(link)) = t.fields.get_mut("link")
            && let Some(id) = link
                .strip_prefix('#')
                .and_then(|s| ids.get(&s.to_ascii_lowercase()))
        {
            *link = format!("#{id}");
        }
    }
    for n in root
        .descendants()
        .filter(|n| n.has_tag_name("relationship"))
    {
        let from = n
            .attribute("end1-uuid")
            .and_then(|s| ids.get(&s.to_ascii_lowercase()));
        let to = n
            .attribute("end2-uuid")
            .and_then(|s| ids.get(&s.to_ascii_lowercase()));
        if let (Some(from), Some(to)) = (from, to) {
            let mut link = json!({"from":from,"to":to,"label":n.attribute("center-text").unwrap_or(""),"end":if n.attribute("end2-style")==Some("1"){"arrow"}else{"none"}});
            if let Some(c) = n.attribute("color").and_then(mapped_color) {
                link["color"] = json!(c);
            }
            if n.attribute("end1-style") == Some("1") {
                link["start"] = json!("arrow");
            }
            if let Some(kind) = n.attribute("type") {
                link["sourceType"] = json!(kind);
            }
            if let Some(b) = n.attribute("b-offset").and_then(point) {
                link["bend"] = json!(b);
            }
            doc.links.push(link);
        } else {
            warnings.push("Skipped a relationship with an unknown endpoint".into());
        }
    }
    if let Some(style) = style
        && let Ok(s) = roxmltree::Document::parse(style.trim_start_matches('\u{feff}'))
    {
        let s = s.root_element();
        if s.attribute("autoAlign") == Some("0") {
            doc.style
                .insert("layout".into(), json!({"balanced":false,"auto":"manual"}));
            for t in doc.topics.iter_mut().skip(1) {
                if t.fields.contains_key("pos") {
                    t.fields.insert("pinned".into(), true.into());
                }
            }
        }
        for level in s.children().filter(|n| n.has_tag_name("level")) {
            if let Some(n) = level
                .attribute("n")
                .and_then(|v| v.parse::<u8>().ok())
                .filter(|n| *n < 10)
            {
                let mut row = json!({});
                if let Some(size) = level
                    .attribute("textFontSize")
                    .and_then(|v| v.parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.)
                {
                    row["fontSize"] = json!(size);
                }
                for key in ["textFont", "topicShape"] {
                    if let Some(v) = level.attribute(key) {
                        row[format!("itmz:{key}")] = json!(v);
                    }
                }
                doc.style.entry("levels").or_insert_with(|| json!({}))[n.to_string()] = row;
            }
        }
        let mut rules = Vec::new();
        for r in s
            .descendants()
            .filter(|n| n.has_tag_name("conditionalFormat"))
        {
            let Some(q) = r.attribute("query") else {
                continue;
            };
            let mut set = json!({});
            if let Some(f) = r
                .attribute("fontSizeMultiplier")
                .and_then(|v| v.parse::<u32>().ok())
            {
                set["fontScale"] = json!(f as f64 / 100.);
            }
            if r.attribute("fontTraits") == Some("1") {
                set["bold"] = json!(true);
            }
            if q.strip_prefix("priority=")
                .is_some_and(|v| v.parse::<u8>().is_ok())
            {
                rules.push(json!({"when":q,"set":set}));
            }
        }
        if !rules.is_empty() {
            doc.style.insert("rules".into(), json!(rules));
        }
        for (old, new) in [("linkThickness", "width"), ("linkAlpha", "opacity")] {
            if let Some(v) = s
                .attribute(old)
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite())
            {
                doc.style.entry("connectors").or_insert_with(|| json!({}))[new] = json!(v);
            }
        }
        if let Some(c) = s.attribute("linkColor").and_then(mapped_color) {
            doc.style.entry("connectors").or_insert_with(|| json!({}))["color"] = json!(c);
        }
    }
    warnings.truncate(30);
    let substitutes = doc
        .topics
        .iter()
        .filter(|t| {
            t.string("icon") == Some("lucide:bookmark")
                && t.string("sourceIcon") != Some("lucide:bookmark")
        })
        .count();
    if substitutes > 0 {
        warnings.push(format!(
            "{substitutes} unknown icons shown as bookmarks; original names retained."
        ));
    }
    Ok(Imported {
        doc,
        media,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn original_synthetic_map() {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        z.start_file("mapdata.xml", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(br#"<iThoughts version="4.0"><topics><topic uuid="test-a" text="River"><topic uuid="test-b" text="Gauge" position="{-88,22}" att-id="test-c" att-name="gauge.txt" task-priority="2"/></topic></topics><relationships><relationship end1-uuid="test-a" end2-uuid="test-b" end2-style="1" center-text="tracks"/></relationships></iThoughts>"#).unwrap();
        z.start_file(
            "assets/test-c/gauge.txt",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        z.write_all(b"123").unwrap();
        let i = read_archive(Cursor::new(z.finish().unwrap().into_inner())).unwrap();
        assert_eq!(i.doc.topics[1].string("side"), Some("left"));
        assert_eq!(i.doc.links[0]["to"], "t-test-b");
        assert_eq!(i.media.len(), 1);
        i.doc.save_text(None).unwrap();
        assert!(i.doc.topics[1].attachments().next().is_some());
    }
}
