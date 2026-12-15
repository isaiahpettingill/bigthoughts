use super::*;
use pulldown_cmark::{Event, Parser, Tag};

const MAX: u64 = 64 * 1024 * 1024;
fn local_refs(text: &str) -> impl Iterator<Item = String> + '_ {
    Parser::new(text).filter_map(|event| match event {
        Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
            Some(dest_url.replace("%20", " "))
        }
        _ => None,
    })
}

pub(super) fn copy_media(forest: &Document, from: &Path, to: &Path) -> document::Result<()> {
    if from == to {
        return Ok(());
    }
    let mut files = HashSet::new();
    for t in &forest.topics {
        files.extend(t.attachments().map(str::to_owned));
        files.extend(local_refs(&t.title));
        files.extend(
            ["graphic", "icon", "link", "attachment"]
                .into_iter()
                .filter_map(|key| t.string(key))
                .map(str::to_owned),
        );
    }
    for n in &forest.notes {
        files.extend(local_refs(&n.body));
    }
    let prefix = format!("{}/", document::media_name(from));
    let scratch = crate::project::scratch().map_err(|e| e.to_string())?;
    let staging = scratch.path().join(crate::project::RECORDS);
    let media = scratch.path().join(document::media_name(&staging));
    let mut total = 0;
    for file in files {
        let Some(relative) = file.strip_prefix(&prefix) else {
            continue;
        };
        let Ok(src) = document::resolve_media(from, &file) else {
            continue;
        };
        let metadata = std::fs::metadata(&src).map_err(|e| e.to_string())?;
        total += metadata.len();
        if total > MAX {
            return Err("Clipboard media exceeds 64 MB".into());
        }
        let bytes = media::read_file(&src, MAX)?;
        let target = media.join(relative);
        std::fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
        media::write_asset(&target, &bytes)?;
    }
    crate::project::copy_assets(&staging, to)
}

fn packet_path() -> PathBuf {
    media::cache_dir().join("clipboard-branch.bts")
}

pub(super) fn publish(w: &Workspace, text: &str, forest: &Document) -> document::Result<()> {
    let out = packet_path();
    // Never leave an unencrypted copy of protected map material in the cache.
    let _ = std::fs::remove_file(&out);
    if w.password.is_some() {
        return Ok(());
    }
    let mut doc = Document::new();
    doc.topics[0].fields.insert(
        "id".into(),
        json!(format!(
            "clipboard-{:016x}",
            getrandom::u64().map_err(|e| e.to_string())?
        )),
    );
    for mut topic in forest.topics.clone() {
        topic.depth += 1;
        doc.topics.push(topic);
    }
    doc.style.insert(
        "clipboardText".into(),
        json!(media::digest(text.as_bytes())),
    );
    doc.style
        .insert("clipboardPage".into(), json!(w.pages.id()));
    doc.style.insert(
        "clipboardProject".into(),
        w.manifest
            .as_ref()
            .map(|m| m["projectId"].clone())
            .unwrap_or_default(),
    );
    doc.notes = forest.notes.clone();
    doc.links = forest.links.clone();
    let packet = Workspace::fresh(doc)?;
    copy_media(forest, &w.path, &packet.path)?;
    std::fs::create_dir_all(out.parent().unwrap()).map_err(|e| e.to_string())?;
    packet.copy_as(&out)?;
    Ok(())
}

pub(super) fn receive(text: &str) -> Option<Workspace> {
    let path = packet_path();
    let stamp = std::fs::metadata(&path).ok()?.modified().ok()?;
    if stamp.elapsed().ok()? > Duration::from_secs(45 * 60) {
        return None;
    }
    let mut packet = Workspace::open(&path).ok()?;
    if packet.doc.style["clipboardText"] != media::digest(text.as_bytes()) {
        return None;
    }
    packet.doc.topics.remove(0);
    for topic in &mut packet.doc.topics {
        topic.depth -= 1;
    }
    Some(packet)
}
