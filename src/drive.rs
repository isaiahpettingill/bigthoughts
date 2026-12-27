//! Google Drive and WebDAV transports. All calls that touch credentials, disk or HTTP run on workers.
mod auth;
mod device;
mod webdav;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Provider {
    #[default]
    Google,
    WebDav,
}
impl Provider {
    pub fn of(account: &str) -> Self {
        if account.starts_with("dav:") {
            Self::WebDav
        } else {
            Self::Google
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Google => "Google Drive",
            Self::WebDav => "WebDAV",
        }
    }
    pub fn root(self) -> &'static str {
        match self {
            Self::Google => "My Drive",
            Self::WebDav => "WebDAV",
        }
    }
}
use crate::workspace::Workspace;
pub use auth::{Account, Vault};
use serde_json::{Value, json};
use std::{
    io::Read,
    time::{Duration, Instant},
};
type Result<T> = std::result::Result<T, String>;
const FILES: &str = "https://www.googleapis.com/drive/v2/files";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v2/files";
const FIELDS: &str = "id,title,etag,labels/trashed,modifiedDate";
const LIMIT: u64 = 270 * 1024 * 1024;
pub const CONFLICT: &str = "The map changed elsewhere. Save a copy or reload the remote map.";
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn http(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(412) => CONFLICT.into(),
        ureq::Error::StatusCode(s) => format!("Google Drive: HTTP {s}"),
        _ => "Google Drive connection failed".into(),
    }
}
fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Google response missing {k}"))
}
fn agent() -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .https_only(true)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(120)))
            .build(),
    )
}
fn json_response(mut r: ureq::http::Response<ureq::Body>) -> Result<Value> {
    if !r.status().is_success() {
        return Err(format!("Google Drive: {}", r.status()));
    }
    let bytes = r
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_to_vec()
        .map_err(err)?;
    serde_json::from_slice(&bytes).map_err(|_| "Invalid Google response".into())
}
fn get_json(url: &str, token: &str) -> Result<Value> {
    json_response(
        agent()
            .get(url)
            .header("Authorization", format!("Bearer {token}"))
            .call()
            .map_err(http)?,
    )
}
#[derive(Clone)]
pub struct Folder {
    pub id: String,
    pub name: String,
}
#[derive(Clone)]
pub struct File {
    pub id: String,
    pub name: String,
    pub modified: String,
    etag: String,
}
impl File {
    fn valid_id(id: &str) -> bool {
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    }
    fn parse(v: &Value) -> Result<Self> {
        let id = field(v, "id")?;
        let etag = field(v, "etag")?;
        if etag.trim() == "*" || !Self::valid_id(id) || v["labels"]["trashed"] == true {
            return Err("Drive file unavailable".into());
        }
        Ok(Self {
            id: id.into(),
            name: field(v, "title")?.into(),
            modified: v["modifiedDate"].as_str().unwrap_or_default().into(),
            etag: etag.into(),
        })
    }
}
#[derive(Clone)]
pub struct Binding {
    pub account: String,
    pub file: File,
    pub generation: u64,
    pub next: Instant,
    pub conflict: bool,
    pub error: Option<String>,
    pub uploading: bool,
}
impl Binding {
    pub fn edited(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.next = Instant::now() + Duration::from_secs(2);
    }
    // Commit the new remote baseline even if another local edit is waiting.
    // Only the exact revision included in the upload can be marked clean.
    pub fn uploaded(&mut self, file: File, generation: u64) -> bool {
        self.file = file;
        if generation != self.generation {
            return false;
        }
        self.defer();
        true
    }
    pub fn defer(&mut self) {
        self.next = Instant::now() + Duration::from_secs(30);
    }
}
#[test]
fn upload_completion_does_not_acknowledge_newer_edits() {
    let file = |tag: &str| File::parse(&json!({"id":"abc","title":"Study.bts","etag":tag}));
    assert!(file("*").is_err());
    let mut binding = Binding {
        account: "one".into(),
        file: file("v1").unwrap(),
        generation: 1,
        next: Instant::now(),
        uploading: true,
        conflict: false,
        error: None,
    };
    binding.edited();
    let deadline = binding.next;
    assert!(!binding.uploaded(file("v2").unwrap(), 1));
    assert_eq!(binding.file.etag, "v2");
    assert_eq!(binding.next, deadline);
    assert!(binding.uploaded(file("v3").unwrap(), 2));
    assert!(binding.next > deadline);
}
pub enum Change {
    Same,
    Uploaded(File),
    Downloaded(Box<Workspace>),
}
impl Account {
    pub fn folders(&self, parent: &str, page: &str) -> Result<(Vec<Folder>, String)> {
        if let Some(server) = self.webdav()? {
            return server
                .list(parent, "")
                .map(|(folders, _)| (folders, String::new()));
        }
        if !File::valid_id(parent) {
            return Err("Invalid Drive folder".into());
        }
        let mut url = form_urlencoded::Serializer::new(String::new());
        url.append_pair("q", &format!("'{parent}' in parents and trashed = false and mimeType = 'application/vnd.google-apps.folder'"))
            .append_pair("fields", "nextPageToken,items(id,title)")
            .append_pair("orderBy", "title")
            .append_pair("maxResults", "200");
        if !page.is_empty() {
            url.append_pair("pageToken", page);
        }
        let data = get_json(&format!("{FILES}?{}", url.finish()), &self.token()?)?;
        let mut folders = Vec::new();
        for item in data["items"].as_array().into_iter().flatten() {
            let id = field(item, "id")?;
            if File::valid_id(id) {
                folders.push(Folder {
                    id: id.into(),
                    name: field(item, "title")?.into(),
                });
            }
        }
        Ok((
            folders,
            data["nextPageToken"].as_str().unwrap_or_default().into(),
        ))
    }
    pub fn list(&self, search: &str, page: &str) -> Result<(Vec<File>, String)> {
        let token = self.token()?;
        let mut query =
            "trashed = false and mimeType != 'application/vnd.google-apps.folder'".to_string();
        if !search.trim().is_empty() {
            query.push_str(&format!(
                " and title contains '{}'",
                search.trim().replace('\\', "\\\\").replace('\'', "\\'")
            ));
        }
        let mut next = page.to_owned();
        let mut files = vec![];
        // Drive's title contains operator only matches prefixes, not extensions.
        for _ in 0..5 {
            let mut url = form_urlencoded::Serializer::new(String::new());
            url.append_pair("q", &query)
                .append_pair("fields", &format!("nextPageToken,items({FIELDS})"))
                .append_pair("orderBy", "modifiedDate desc")
                .append_pair("maxResults", "1000");
            if !next.is_empty() {
                url.append_pair("pageToken", &next);
            }
            let data = get_json(&format!("{FILES}?{}", url.finish()), &token)?;
            for item in data["items"].as_array().into_iter().flatten() {
                if let Ok(file) = File::parse(item)
                    && crate::workspace::native(std::path::Path::new(&file.name))
                {
                    files.push(file);
                }
            }
            next = data["nextPageToken"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            if next.is_empty() || files.len() >= 40 {
                break;
            }
        }
        Ok((files, next))
    }
    fn metadata(&self, id: &str, token: &str) -> Result<File> {
        File::parse(&get_json(
            &format!("{FILES}/{id}?fields={FIELDS}&supportsAllDrives=true"),
            token,
        )?)
    }
    pub fn open(&self, id: &str, password: String) -> Result<Workspace> {
        if let Some(server) = self.webdav()? {
            return server.open(self, id, password);
        }
        if !File::valid_id(id) {
            return Err("Invalid Drive file ID".into());
        }
        let token = self.token()?;
        let latest = self.metadata(id, &token)?;
        self.download(latest, password, &token)
    }
    fn download(&self, file: File, password: String, token: &str) -> Result<Workspace> {
        let dir = crate::project::scratch().map_err(err)?;
        // A Drive title is untrusted and may contain path separators.
        let path = dir.path().join("map.bts");
        let mut r = agent()
            .get(format!(
                "{FILES}/{}?alt=media&supportsAllDrives=true",
                file.id
            ))
            .header("Authorization", format!("Bearer {token}"))
            .call()
            .map_err(http)?;
        if !r.status().is_success() {
            return Err("Drive download failed".into());
        }
        let mut out = std::fs::File::create(&path).map_err(err)?;
        if std::io::copy(&mut r.body_mut().as_reader().take(LIMIT + 1), &mut out).map_err(err)?
            > LIMIT
        {
            return Err("Drive map too large".into());
        }
        drop(out);
        if self.metadata(&file.id, token)?.etag != file.etag {
            return Err("Drive changed during download. Retry.".into());
        }
        self.open_download(&path, file, password)
    }
    fn open_download(
        &self,
        path: &std::path::Path,
        file: File,
        password: String,
    ) -> Result<Workspace> {
        let mut w = if Workspace::protected(path) {
            Workspace::unlock(path, password)?
        } else {
            Workspace::open(path)?
        };
        if w.unsaved {
            return Err("Expected a native BigThoughts archive".into());
        }
        self.bind(&mut w, file);
        Ok(w)
    }
    fn bind(&self, w: &mut Workspace, file: File) {
        w.drive = Some(Binding {
            account: self.id.clone(),
            file,
            generation: 0,
            next: Instant::now() + Duration::from_secs(30),
            conflict: false,
            error: None,
            uploading: false,
        });
    }
    pub fn sync(&self, file: File, upload: Option<Workspace>, password: String) -> Result<Change> {
        if let Some(server) = self.webdav()? {
            return server.sync(self, file, upload, password);
        }
        let token = self.token()?;
        let latest = self.metadata(&file.id, &token)?;
        if latest.etag != file.etag {
            if upload.is_some() {
                return Err(CONFLICT.into());
            }
            return self
                .download(latest, password, &token)
                .map(Box::new)
                .map(Change::Downloaded);
        }
        let Some(w) = upload else {
            return Ok(Change::Same);
        };
        let dir = crate::project::scratch().map_err(err)?;
        let path = dir.path().join("map.bts");
        w.copy_as(&path)?;
        // Drive v2 exposes the resource ETag. A preflight alone cannot prevent a racing writer.
        let r = agent()
            .put(format!(
                "{UPLOAD}/{}?uploadType=media&supportsAllDrives=true&fields={FIELDS}",
                file.id
            ))
            .header("Authorization", format!("Bearer {token}"))
            .header("If-Match", file.etag)
            .header("Content-Type", "application/octet-stream")
            .send(std::fs::File::open(path).map_err(err)?)
            .map_err(http)?;
        Ok(Change::Uploaded(File::parse(&json_response(r)?)?))
    }
    pub fn create(&self, w: Workspace, name: String, parent: &str) -> Result<Workspace> {
        if let Some(server) = self.webdav()? {
            return server.create(self, w, name, parent);
        }
        if !File::valid_id(parent) {
            return Err("Invalid Drive folder".into());
        }
        let token = self.token()?;
        let dir = crate::project::scratch().map_err(err)?;
        let path = dir.path().join("map.bts");
        let mut uploaded = w.copy_as(&path)?;
        let name = if crate::workspace::native(std::path::Path::new(&name)) {
            name
        } else {
            format!("{name}.bts")
        };
        let boundary = format!("bt{}", getrandom::u64().map_err(err)?);
        let meta =
            json!({"title":name,"mimeType":"application/octet-stream","parents":[{"id":parent}]});
        let prefix = format!(
            "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n"
        );
        let suffix = format!("\r\n--{boundary}--\r\n");
        let f = std::fs::File::open(path).map_err(err)?;
        let len = f.metadata().map_err(err)?.len() + (prefix.len() + suffix.len()) as u64;
        let mut body = prefix.as_bytes().chain(f).chain(suffix.as_bytes());
        let r = agent()
            .post(format!("{UPLOAD}?uploadType=multipart&fields={FIELDS}"))
            .header("Authorization", format!("Bearer {token}"))
            .header(
                "Content-Type",
                format!("multipart/related; boundary={boundary}"),
            )
            .header("Content-Length", len.to_string())
            .send(ureq::SendBody::from_reader(&mut body))
            .map_err(http)?;
        let file = File::parse(&json_response(r)?)?;
        // The local snapshot already matches the uploaded bytes. A second
        // download could fail after creation and cause duplicate retries.
        self.bind(&mut uploaded, file);
        Ok(uploaded)
    }
}
