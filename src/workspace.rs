use crate::{
    document::{self, Document, Result},
    itmz, media,
    pages::Pages,
    project, records,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::TempDir;
#[cfg(target_os = "linux")]
pub(crate) mod kde;
const LIMIT: u64 = 16 * 1024 * 1024;
#[derive(Clone)]
pub struct Workspace {
    pub doc: Document,
    pub pages: Pages,
    pub path: PathBuf,
    pub manifest: Option<Value>,
    pub dirty: bool,
    pub unsaved: bool,
    pub notice: Option<String>,
    _scratch: Option<Arc<TempDir>>,
    archive: Option<PathBuf>,
    reopen_url: Option<PathBuf>,
    pub drive: Option<crate::drive::Binding>,
    pub password: Option<age::secrecy::SecretString>,
    source_hash: Option<[u8; 32]>,
}
pub(crate) struct MediaSource {
    pub path: PathBuf,
    _scratch: Option<Arc<TempDir>>,
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub const DEFAULT_EXT: &str = "bts";
pub const MAP_EXTENSIONS: &[&str] = &[DEFAULT_EXT, "bigthoughts"];
pub fn native(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| MAP_EXTENSIONS.iter().any(|ext| x.eq_ignore_ascii_case(ext)))
}
// These desktop mounts can turn even a path lookup into network I/O.
// Do not resolve them on the UI thread or seek through remote ZIP members.
pub(crate) fn desktop_mount(path: &Path) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let relative = runtime
        .as_deref()
        .and_then(|dir| path.strip_prefix(dir).ok())
        .or_else(|| {
            let mut parts = path.strip_prefix("/run/user").ok()?.components();
            parts.next()?;
            Some(parts.as_path())
        });
    relative
        .and_then(|p| p.iter().next()?.to_str())
        .is_some_and(|part| part.starts_with("kio-fuse-") || matches!(part, "gvfs" | "doc"))
}

pub(crate) fn drive_url(path: &Path) -> bool {
    cfg!(target_os = "linux") && path.to_str().is_some_and(|s| s.starts_with("gdrive:/"))
}
pub(crate) fn document_path(path: &Path) -> PathBuf {
    if desktop_mount(path) || drive_url(path) {
        return path.to_owned();
    }
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

pub(crate) fn fingerprint(path: &Path) -> Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut hash = Sha256::new();
    let mut file = fs::File::open(path).map_err(err)?;
    let mut buf = [0; 32768];
    loop {
        let n = file.read(&mut buf).map_err(err)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().into())
}
fn metadata(previous: Option<Value>) -> Value {
    let mut v = previous
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({"format":"bigthoughts","version":1,"metadata":{}}));
    if v.get("projectId").is_none() {
        v["projectId"] = json!(format!(
            "{:016x}{:016x}",
            getrandom::u64().unwrap_or_default(),
            getrandom::u64().unwrap_or_default()
        ));
    }
    // Legacy archives duplicated the filename and root title in the manifest.
    if let Some(m) = v.as_object_mut() {
        m.shift_remove("document");
        m.shift_remove("title");
    }
    v["lastEditor"] = json!(crate::VERSION);
    v
}
impl Workspace {
    pub fn fresh(doc: Document) -> Result<Self> {
        let dir = project::scratch().map_err(err)?;
        Ok(Self {
            doc,
            pages: Pages::default(),
            path: dir.path().join(project::RECORDS),
            archive: None,
            reopen_url: None,
            drive: None,
            password: None,
            manifest: Some(metadata(None)),
            dirty: false,
            unsaved: true,
            notice: None,
            _scratch: Some(Arc::new(dir)),
            source_hash: None,
        })
    }
    pub fn protected(path: &Path) -> bool {
        use std::io::Read;
        let mut head = [0; 21];
        native(path)
            && std::fs::File::open(path)
                .and_then(|mut f| f.read_exact(&mut head))
                .is_ok()
            && head == *b"age-encryption.org/v1"
    }
    pub fn unlock(path: &Path, password: String) -> Result<Self> {
        #[cfg(target_os = "linux")]
        let (resolved, url) = kde::resolve(path)?;
        #[cfg(target_os = "linux")]
        let path = resolved.as_path();
        let secret = age::secrecy::SecretString::from(password);
        let mut identity = age::scrypt::Identity::new(secret.clone());
        identity.set_max_work_factor(17);
        let data = media::read_file(path, 270 * 1024 * 1024)?;
        let plain =
            age::decrypt(&identity, &data).map_err(|_| "Incorrect password or damaged file")?;
        let dir = project::scratch().map_err(err)?;
        let file = dir.path().join("unlocked.bts");
        std::fs::write(&file, plain).map_err(err)?;
        let mut w = Self::open(&file)?;
        w.password = Some(secret);
        w.archive = Some(path.to_owned());
        #[cfg(target_os = "linux")]
        {
            w.reopen_url = url;
        }
        use sha2::{Digest, Sha256};
        w.source_hash = Some(Sha256::digest(&data).into());
        Ok(w)
    }
    // None means the caller must prompt for a password. Run the probe on the
    // loading worker, not before the loading tab has been displayed.
    pub(crate) fn open_tab(path: &Path) -> Result<Option<Self>> {
        #[cfg(target_os = "linux")]
        let archive = native(path)
            || path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                ["zip", "itmz", "xmind"]
                    .iter()
                    .any(|ext| e.eq_ignore_ascii_case(ext))
            });
        #[cfg(target_os = "linux")]
        if drive_url(path) || (archive && desktop_mount(path)) {
            let (mounted, url) = kde::resolve(path)?;
            let input = fs::File::open(&mounted).map_err(err)?;
            let mut result = Self::open_stream(
                &mounted,
                std::io::BufReader::with_capacity(128 * 1024, input),
            )?;
            if let Some(work) = &mut result {
                work.reopen_url = url;
            }
            return Ok(result);
        }
        if Self::protected(path) {
            return Ok(None);
        }
        Self::open(path).map(Some)
    }

    #[cfg(any(target_os = "linux", test))]
    fn open_stream(path: &Path, mut input: impl std::io::Read) -> Result<Option<Self>> {
        use std::io::Write;
        const MAX_ARCHIVE: u64 = 270 * 1024 * 1024;
        let mut head = [0; 21];
        input.read_exact(&mut head).map_err(err)?;
        if native(path) && head == *b"age-encryption.org/v1" {
            return Ok(None);
        }
        let dir = project::scratch().map_err(err)?;
        let local = dir
            .path()
            .join(path.file_name().ok_or("Invalid archive name")?);
        let mut out = fs::File::create(&local).map_err(err)?;
        out.write_all(&head).map_err(err)?;
        let remaining = MAX_ARCHIVE - head.len() as u64;
        if std::io::copy(&mut input.take(remaining + 1), &mut out).map_err(err)? > remaining {
            return Err("Project archive exceeds size limit".into());
        }
        out.flush().map_err(err)?;
        drop(out);
        // ZIP seeks and the conflict-detection hash both use this exact
        // snapshot. Keep the unpacked workspace, not the staging directory.
        let mut work = Self::open(&local)?;
        if work.archive.is_some() {
            work.archive = Some(path.to_owned());
        }
        Ok(Some(work))
    }
    pub fn open(path: &Path) -> Result<Self> {
        let ext = path
            .extension()
            .and_then(|x| x.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "itmz" {
            let imported = itmz::read(path)?;
            let mut w = Self::fresh(imported.doc)?;
            for (rel, b) in imported.media {
                let p = w.path.parent().unwrap().join(rel);
                fs::create_dir_all(p.parent().unwrap()).map_err(err)?;
                media::write_asset(&p, &b)?;
            }
            w.notice = Some(imported.warnings.join("\n"));
            w.dirty = true;
            return Ok(w);
        }
        let (file, manifest, scratch) =
            if path.is_dir() || path.file_name().is_some_and(|n| n == project::MANIFEST) {
                let root = if path.is_dir() {
                    path
                } else {
                    path.parent().unwrap()
                };
                let v = project::manifest(root)?;
                let file = root.join(project::doc_name(&v)?);
                if file.is_symlink() {
                    return Err("Project document may not be a symlink".into());
                }
                (file, Some(v), None)
            } else if ext == "zip" || native(path) {
                let (dir, file, v) = project::unpack(path)?;
                (file, Some(v), Some(dir))
            } else {
                (path.to_path_buf(), None, None)
            };
        let data = media::read_file(
            &file,
            if ext == "xmind" {
                media::MAX_FILE
            } else {
                LIMIT
            },
        )?;
        let text = std::str::from_utf8(&data)
            .ok()
            .map(|s| s.trim_start_matches('\u{feff}'))
            .unwrap_or("");
        if (ext == "jsonl" || file.ends_with(project::RECORDS))
            && let Some(header) = text
                .lines()
                .find(|s| !s.trim().is_empty())
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .filter(|v| v.get("bigthoughts").is_some())
        {
            let (doc, pages) = Pages::decode(records::parse(text)?, &header)?;
            let project_meta = Some(metadata(header.get("project").cloned()));
            let packaged = native(path) && scratch.is_some();
            let git = path.ends_with(project::RECORDS)
                && path.parent().is_some_and(|p| p.join(".git").is_dir());
            if !packaged && !git {
                let mut w = Self::fresh(doc)?;
                project::copy_assets(&file, &w.path)?;
                rewrite_media(&mut w.doc, &file, &w.path);
                w.pages = pages;
                for page in &mut w.pages.items {
                    if let Some(doc) = &mut page.doc {
                        rewrite_media(doc, &file, &w.path);
                    }
                }
                w.manifest = project_meta;
                w.dirty = true;
                return Ok(w);
            }
            return Ok(Self {
                doc,
                pages,
                path: file,
                manifest: project_meta,
                dirty: false,
                unsaved: false,
                notice: None,
                _scratch: scratch.map(Arc::new),
                archive: packaged.then(|| path.to_owned()),
                reopen_url: None,
                drive: None,
                password: None,
                source_hash: Some(fingerprint(path)?),
            });
        }
        if manifest.is_some() || text.starts_with("<!-- bigthoughts:") {
            let doc = Document::parse(text)?;
            let mut w = Self::fresh(doc)?;
            project::copy_assets(&file, &w.path)?;
            rewrite_media(&mut w.doc, &file, &w.path);
            w.manifest = Some(metadata(manifest));
            w.dirty = true;
            drop(scratch);
            return Ok(w);
        }
        let name = file
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or("Imported map");
        let mut w = Self::fresh(crate::import::decode(&ext, name, &data)?)?;
        w.dirty = true;
        Ok(w)
    }
    pub(crate) fn media_source(&self) -> MediaSource {
        MediaSource {
            path: self.path.clone(),
            _scratch: self._scratch.clone(),
        }
    }
    pub fn reopen_path(&self) -> &Path {
        self.reopen_url
            .as_deref()
            .unwrap_or_else(|| self.destination())
    }
    pub fn destination(&self) -> &Path {
        self.archive.as_deref().unwrap_or(&self.path)
    }
    pub fn label(&self) -> String {
        if let Some(binding) = &self.drive {
            return binding.file.name.clone();
        }
        if self.unsaved {
            return "Untitled".into();
        }
        self.destination()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into()
    }
    pub fn save(&mut self) -> Result<()> {
        if self.drive.is_some() {
            return Err("Use cloud sync for this document".into());
        }
        if self.unsaved {
            return Err("Choose a BigThoughts destination first".into());
        }
        if let Some(old) = &self.source_hash
            && fingerprint(self.destination()).as_ref() != Ok(old)
        {
            return Err(
                "The file changed outside BigThoughts. Save As to keep both copies.".into(),
            );
        }
        let text = self.pages.encode(&self.doc, self.manifest.as_ref())?;
        if text.len() as u64 > LIMIT {
            return Err("Document exceeds 16 MiB".into());
        }
        document::save(&self.path, &text).map_err(err)?;
        if let Some(out) = &self.archive {
            let version = if self.pages.is_book() { 3 } else { 2 };
            let manifest =
                json!({"format":"bigthoughts","version":version,"document":project::RECORDS});
            let fonts: Vec<_> = self
                .pages
                .docs(&self.doc)
                .filter_map(|doc| doc.style.get(crate::map_font::KEY))
                .collect();
            if let Some(secret) = &self.password {
                use std::io::Write;
                let dir = project::scratch().map_err(err)?;
                let plain = dir.path().join("map.bts");
                project::pack(&self.path, &manifest, &plain, &fonts)?;
                let mut recipient = age::scrypt::Recipient::new(secret.clone());
                recipient.set_work_factor(16);
                let mut temp =
                    tempfile::NamedTempFile::new_in(out.parent().unwrap_or(Path::new(".")))
                        .map_err(err)?;
                let encryptor = age::Encryptor::with_recipients(std::iter::once(
                    &recipient as &dyn age::Recipient,
                ))
                .map_err(err)?;
                let mut stream = encryptor.wrap_output(temp.as_file_mut()).map_err(err)?;
                std::io::copy(&mut std::fs::File::open(plain).map_err(err)?, &mut stream)
                    .map_err(err)?;
                stream.finish().map_err(err)?.flush().map_err(err)?;
                temp.as_file().sync_all().map_err(err)?;
                temp.persist(out).map_err(err)?;
            } else {
                project::pack(&self.path, &manifest, out, &fonts)?;
            }
        }
        self.source_hash = Some(fingerprint(self.destination())?);
        self.dirty = false;
        Ok(())
    }
    #[cfg(not(target_os = "android"))]
    pub(crate) fn accept_autosave(&mut self, saved: &Self, unchanged: bool) {
        debug_assert_eq!(self.destination(), saved.destination());
        self.source_hash = saved.source_hash;
        if unchanged {
            self.dirty = false;
        }
    }
    #[cfg(any(not(target_os = "android"), test))]
    pub fn save_as(&mut self, dest: &Path) -> Result<()> {
        if !self.unsaved && dest == self.destination() {
            return self.save();
        }
        *self = self.copy_as(dest)?;
        Ok(())
    }
    pub fn copy_as(&self, dest: &Path) -> Result<Self> {
        if !native(dest) {
            return Err("Choose a .bts or .bigthoughts filename".into());
        }
        let mut next = Self::fresh(self.doc.clone())?;
        next.pages = self.pages.clone();
        project::copy_assets(&self.path, &next.path)?;
        next.manifest = self.manifest.clone();
        next.password = self.password.clone();
        next.unsaved = false;
        next.archive = Some(dest.to_owned());
        next.save()?;
        Ok(next)
    }
    #[cfg(not(target_os = "android"))]
    pub fn create_git_map(&mut self, dir: &Path) -> Result<()> {
        if self.password.is_some() {
            return Err("Protected maps cannot be exported to a plaintext Git workspace".into());
        }
        let dest = dir.join(project::RECORDS);
        project::copy_assets(&self.path, &dest)?;
        let mut next = Self {
            doc: self.doc.clone(),
            pages: self.pages.clone(),
            path: dest,
            manifest: self.manifest.clone(),
            dirty: true,
            unsaved: false,
            notice: None,
            _scratch: None,
            archive: None,
            reopen_url: None,
            drive: None,
            password: None,
            source_hash: None,
        };
        next.save()?;
        *self = next;
        Ok(())
    }
}
fn rewrite_media(doc: &mut Document, src: &Path, dest: &Path) {
    let old = format!("{}/", document::media_name(src));
    let new = format!("{}/", document::media_name(dest));
    if old == new {
        return;
    }
    fn change(v: &mut Value, old: &str, new: &str) {
        match v {
            Value::String(s) => {
                if let Some(suffix) = s.strip_prefix(old) {
                    *s = format!("{new}{suffix}")
                }
            }
            Value::Array(a) => {
                for v in a {
                    change(v, old, new)
                }
            }
            Value::Object(o) => {
                for v in o.values_mut() {
                    change(v, old, new)
                }
            }
            _ => {}
        }
    }
    let links = |s: &str| {
        let mut text = s.to_owned();
        for prefix in ["](", "]: "] {
            text = text
                .replace(
                    &format!("{prefix}{old}"),
                    &format!("{prefix}{}", new.replace(' ', "%20")),
                )
                .replace(
                    &format!("{prefix}{}", old.replace(' ', "%20")),
                    &format!("{prefix}{}", new.replace(' ', "%20")),
                );
        }
        text
    };
    for t in &mut doc.topics {
        for (k, v) in &mut t.fields {
            if matches!(
                k.as_str(),
                "graphic" | "icon" | "link" | "attachments" | "attachment"
            ) {
                change(v, &old, &new);
            }
        }
        t.title = links(&t.title);
    }
    for n in &mut doc.notes {
        n.body = links(&n.body);
    }
    if let Some(canvas) = doc.style.get_mut("canvas") {
        change(canvas, &old, &new);
    }
    if let Some(font) = doc
        .style
        .get_mut(crate::map_font::KEY)
        .and_then(Value::as_object_mut)
    {
        for key in ["file", "license"] {
            if let Some(path) = font.get_mut(key) {
                change(path, &old, &new);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn streamed_map_keeps_destination_and_detects_external_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Drive test.bts");
        let mut work = Workspace::fresh(Document::new()).unwrap();
        work.doc.insert(1, 1, "Child");
        work.save_as(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        let mut input = bytes.as_slice();
        let mut loaded = Workspace::open_stream(&path, &mut input).unwrap().unwrap();
        assert!(input.is_empty());
        assert_eq!(loaded.destination(), path);
        assert_eq!(loaded.doc.topics[1].title, "Child");
        assert_eq!(loaded.source_hash, Some(fingerprint(&path).unwrap()));
        fs::write(&path, b"changed elsewhere").unwrap();
        assert!(loaded.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"changed elsewhere");
        assert!(
            Workspace::open_stream(&path, &b"age-encryption.org/v1"[..])
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn protected_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private.bts");
        let mut w = Workspace::fresh(Document::new()).unwrap();
        w.password = Some(age::secrecy::SecretString::from(
            "test passphrase".to_string(),
        ));
        w.save_as(&path).unwrap();
        assert!(Workspace::protected(&path));
        assert!(Workspace::unlock(&path, "wrong".into()).is_err());
        let w = Workspace::unlock(&path, "test passphrase".into()).unwrap();
        assert_eq!(w.destination(), path);
        assert!(w.password.is_some());
    }
    #[test]
    fn imports_are_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["estuary.md", "estuary.zip", "estuary.jsonl"] {
            let mut w = Workspace::open(&Path::new("docs/examples").join(name)).unwrap();
            assert!(w.unsaved);
            assert!(w.save().is_err());
            assert!(w.save_as(&dir.path().join(name)).is_err());
            let dest = dir.path().join(format!("{name}.bts"));
            let id = w.manifest.as_ref().unwrap()["projectId"].clone();
            w.save_as(&dest).unwrap();
            let mut w = Workspace::open(&dest).unwrap();
            assert_eq!(w.manifest.as_ref().unwrap()["projectId"], id);
            assert_eq!(w.doc.topics.len(), 23);
            assert!(
                document::resolve_media(&w.path, w.doc.topics[0].string("graphic").unwrap())
                    .is_ok()
            );
            w.doc
                .style
                .insert("layout".into(), json!({"alignLevels":true}));
            w.save().unwrap();
            let reopened = Workspace::open(&dest).unwrap();
            assert_eq!(reopened.doc.style["layout"]["alignLevels"], true);
            assert!(
                reopened
                    .path
                    .with_extension("media")
                    .join("survey-log.csv")
                    .is_file()
            );
            fs::write(&dest, "external").unwrap();
            assert!(w.save().is_err());
        }
    }
}
