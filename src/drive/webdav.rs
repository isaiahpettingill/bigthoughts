//! WebDAV IDs are decoded paths relative to the account collection, never URLs.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::path::Path;
use ureq::http::{Request, Response};
use url::Url;

type Reply = Response<ureq::Body>;
pub(super) struct Server {
    base: Url,
    authorization: String,
    client: ureq::Agent,
}
fn http_error(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(401) => "WebDAV: check your username and password".into(),
        ureq::Error::StatusCode(403) => "WebDAV: permission denied".into(),
        ureq::Error::StatusCode(412) => CONFLICT.into(),
        ureq::Error::StatusCode(code) => format!("WebDAV: HTTP {code}"),
        _ => "WebDAV connection failed".into(),
    }
}
fn segment(s: &str) -> bool {
    !matches!(s, "" | "." | "..") && !s.contains(['/', '\\']) && !s.chars().any(char::is_control)
}
fn parts(url: &Url) -> Option<Vec<String>> {
    let path = url.path().strip_prefix('/')?.trim_end_matches('/');
    if path.is_empty() {
        return Some(vec![]);
    }
    path.split('/')
        .map(|s| {
            let decoded = percent_encoding::percent_decode_str(s).decode_utf8().ok()?;
            segment(&decoded).then(|| decoded.into_owned())
        })
        .collect()
}
fn tag(r: &Reply) -> Option<String> {
    // Weak validators cannot protect a write with If-Match.
    let value = r.headers().get("etag")?.to_str().ok()?.trim();
    let inner = value.strip_prefix('"')?.strip_suffix('"')?;
    (!inner.contains('"')).then(|| value.to_owned())
}
fn hash(path: &Path) -> Result<String> {
    Ok(format!(
        "sha256:{}",
        STANDARD.encode(crate::workspace::fingerprint(path)?)
    ))
}
impl Server {
    pub(super) fn new(endpoint: &str, user: &str, password: &str) -> Result<Self> {
        let mut base = Url::parse(endpoint.trim()).map_err(|_| "Invalid WebDAV URL")?;
        let local = matches!(base.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if base.scheme() != "https" && !(base.scheme() == "http" && local) {
            return Err("Use an HTTPS WebDAV URL".into());
        }
        if !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || parts(&base).is_none()
        {
            return Err(
                "Enter the WebDAV folder URL without credentials, query or fragment".into(),
            );
        }
        if user.is_empty() || user.contains(':') || user.chars().any(char::is_control) {
            return Err("Invalid WebDAV username".into());
        }
        if !base.path().ends_with('/') {
            base.path_segments_mut().unwrap().push("");
        }
        let authorization = format!("Basic {}", STANDARD.encode(format!("{user}:{password}")));
        let client = ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .allow_non_standard_methods(true)
                .max_redirects(0)
                .https_only(!local)
                .timeout_global(Some(Duration::from_secs(120)))
                .build(),
        );
        Ok(Self {
            base,
            authorization,
            client,
        })
    }
    pub(super) fn endpoint(&self) -> &str {
        self.base.as_str()
    }
    fn url(&self, id: &str, folder: bool) -> Result<Url> {
        if folder && id == "root" {
            return Ok(self.base.clone());
        }
        let path = id.strip_prefix('/').ok_or("Invalid WebDAV path")?;
        let mut url = self.base.clone();
        {
            let mut segments = url.path_segments_mut().unwrap();
            segments.pop_if_empty();
            for s in path.split('/') {
                if !segment(s) {
                    return Err("Invalid WebDAV path".into());
                }
                segments.push(s);
            }
            if folder {
                segments.push("");
            }
        }
        if !folder && !crate::workspace::native(Path::new(path)) {
            return Err("Expected a BigThoughts map".into());
        }
        Ok(url)
    }
    pub(super) fn list(&self, parent: &str, search: &str) -> Result<(Vec<Folder>, Vec<File>)> {
        let url = self.url(parent, true)?;
        let body =
            r#"<propfind xmlns="DAV:"><prop><resourcetype/><getlastmodified/></prop></propfind>"#;
        let req = Request::builder()
            .method("PROPFIND")
            .uri(url.as_str())
            .header("Depth", "1")
            .header("Authorization", &self.authorization)
            .header("Content-Type", "application/xml; charset=utf-8")
            .header("Content-Length", body.len())
            .body(body)
            .map_err(err)?;
        let mut r = self.client.run(req).map_err(http_error)?;
        if r.status() != 207 {
            return Err("Expected a WebDAV folder (HTTP 207)".into());
        }
        let xml = r
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_vec()
            .map_err(err)?;
        listing(
            &url,
            parent,
            std::str::from_utf8(&xml).map_err(|_| "Invalid WebDAV XML")?,
            search,
        )
    }
    fn fetch(&self, id: &str, path: &Path, previous: Option<&str>) -> Result<Option<File>> {
        let url = self.url(id, false)?;
        let mut req = self
            .client
            .get(url.as_str())
            .header("Authorization", &self.authorization);
        if let Some(etag) = previous.filter(|s| s.starts_with('"')) {
            req = req.header("If-None-Match", etag);
        }
        let mut r = req.call().map_err(http_error)?;
        if r.status() == 304 && previous.is_some() {
            return Ok(None);
        }
        if r.status() != 200 {
            return Err(format!("WebDAV download: HTTP {}", r.status()));
        }
        let etag = tag(&r);
        if etag.is_some() && etag.as_deref() == previous {
            return Ok(None);
        }
        let mut out = std::fs::File::create(path).map_err(err)?;
        if std::io::copy(&mut r.body_mut().as_reader().take(LIMIT + 1), &mut out).map_err(err)?
            > LIMIT
        {
            return Err("WebDAV map too large".into());
        }
        drop(out);
        let etag = match etag {
            Some(v) => v,
            None => hash(path)?,
        };
        if previous == Some(etag.as_str()) {
            return Ok(None);
        }
        Ok(Some(File {
            id: id.into(),
            name: id.rsplit('/').next().unwrap().into(),
            modified: String::new(),
            etag,
        }))
    }
    pub(super) fn open(&self, account: &Account, id: &str, password: String) -> Result<Workspace> {
        let dir = crate::project::scratch().map_err(err)?;
        let path = dir.path().join("map.bts");
        let file = self.fetch(id, &path, None)?.ok_or("Missing WebDAV file")?;
        account.open_download(&path, file, password)
    }
    fn put(&self, id: &str, path: &Path, previous: Option<&str>) -> Result<File> {
        let url = self.url(id, false)?;
        let req = self
            .client
            .put(url.as_str())
            .header("Authorization", &self.authorization)
            .header("Content-Type", "application/octet-stream");
        let req = match previous {
            Some(v) if v.starts_with('"') => req.header("If-Match", v),
            Some(_) => {
                return Err(
                    "WebDAV server did not supply a strong ETag. Save a copy instead.".into(),
                );
            }
            None => req.header("If-None-Match", "*"),
        };
        let f = std::fs::File::open(path).map_err(err)?;
        let len = f.metadata().map_err(err)?.len();
        if len > LIMIT {
            return Err("WebDAV map too large".into());
        }
        let r = req
            .header("Content-Length", len.to_string())
            .send(f)
            .map_err(|e| match e {
                ureq::Error::StatusCode(412) if previous.is_none() => {
                    "A map with that name already exists".into()
                }
                _ => http_error(e),
            })?;
        if !matches!(r.status().as_u16(), 200 | 201 | 204) {
            return Err(format!("WebDAV upload: HTTP {}", r.status()));
        }
        if let Some(etag) = tag(&r) {
            return Ok(File {
                id: id.into(),
                name: id.rsplit('/').next().unwrap().into(),
                modified: String::new(),
                etag,
            });
        }
        // An unqualified follow-up HEAD could pick up another writer's ETag.
        let check = path.with_file_name("verify.bts");
        let file = self.fetch(id, &check, None)?.ok_or(CONFLICT)?;
        if hash(&check)? != hash(path)? {
            return Err(CONFLICT.into());
        }
        Ok(file)
    }
    pub(super) fn create(
        &self,
        account: &Account,
        w: Workspace,
        mut name: String,
        parent: &str,
    ) -> Result<Workspace> {
        if !segment(&name) {
            return Err("Invalid WebDAV map name".into());
        }
        if !crate::workspace::native(Path::new(&name)) {
            name.push_str(".bts");
        }
        let id = child(parent, &name);
        let dir = crate::project::scratch().map_err(err)?;
        let path = dir.path().join("map.bts");
        let mut copy = w.copy_as(&path)?;
        account.bind(&mut copy, self.put(&id, &path, None)?);
        Ok(copy)
    }
    pub(super) fn sync(
        &self,
        account: &Account,
        file: File,
        upload: Option<Workspace>,
        password: String,
    ) -> Result<Change> {
        let dir = crate::project::scratch().map_err(err)?;
        let path = dir.path().join("map.bts");
        if let Some(w) = upload {
            w.copy_as(&path)?;
            return self
                .put(&file.id, &path, Some(&file.etag))
                .map(Change::Uploaded);
        }
        let Some(latest) = self.fetch(&file.id, &path, Some(&file.etag))? else {
            return Ok(Change::Same);
        };
        account
            .open_download(&path, latest, password)
            .map(Box::new)
            .map(Change::Downloaded)
    }
}
fn child(parent: &str, name: &str) -> String {
    if parent == "root" {
        format!("/{name}")
    } else {
        format!("{parent}/{name}")
    }
}
fn listing(url: &Url, parent: &str, xml: &str, search: &str) -> Result<(Vec<Folder>, Vec<File>)> {
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 200_000,
            ..Default::default()
        },
    )
    .map_err(|_| "Invalid WebDAV folder response")?;
    let root = doc.root_element();
    if !root.has_tag_name(("DAV:", "multistatus")) {
        return Err("Invalid WebDAV folder response".into());
    }
    let prefix = parts(url).ok_or("Invalid WebDAV folder")?;
    let search = search.trim().to_lowercase();
    let mut folders = Vec::new();
    let mut files = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for entry in root
        .children()
        .filter(|n| n.has_tag_name(("DAV:", "response")))
    {
        let Some(href) = entry
            .children()
            .find(|n| n.has_tag_name(("DAV:", "href")))
            .and_then(|n| n.text())
        else {
            continue;
        };
        let Ok(target) = url.join(href.trim()) else {
            continue;
        };
        if target.origin() != url.origin()
            || target.query().is_some()
            || target.fragment().is_some()
        {
            continue;
        }
        let Some(path) = parts(&target) else { continue };
        if path == prefix {
            if let Some(status) = entry
                .children()
                .find(|n| n.has_tag_name(("DAV:", "status")))
                .and_then(|n| n.text())
                .and_then(|s| s.split_whitespace().nth(1))
                && !status.starts_with('2')
            {
                return Err("WebDAV folder unavailable".into());
            }
            if let Some(kind) = entry
                .descendants()
                .find(|n| n.has_tag_name(("DAV:", "resourcetype")))
                && !kind
                    .children()
                    .any(|n| n.has_tag_name(("DAV:", "collection")))
            {
                return Err("Expected a WebDAV folder URL".into());
            }
            continue;
        }
        if !path.starts_with(&prefix) || path.len() != prefix.len() + 1 {
            continue;
        }
        let name = path.last().unwrap();
        let mut folder = false;
        let mut modified = "";
        let mut valid = false;
        for stat in entry
            .children()
            .filter(|n| n.has_tag_name(("DAV:", "propstat")))
        {
            if !stat
                .children()
                .find(|n| n.has_tag_name(("DAV:", "status")))
                .and_then(|n| n.text())
                .is_some_and(|s| s.split_whitespace().nth(1) == Some("200"))
            {
                continue;
            }
            valid = true;
            for prop in stat.descendants() {
                if prop.has_tag_name(("DAV:", "collection")) {
                    folder = true;
                }
                if prop.has_tag_name(("DAV:", "getlastmodified")) {
                    modified = prop.text().unwrap_or_default();
                }
            }
        }
        if !valid || !seen.insert(name.clone()) {
            continue;
        }
        let id = child(parent, name);
        if folder {
            folders.push(Folder {
                id,
                name: name.clone(),
            });
        } else if crate::workspace::native(Path::new(name)) && name.to_lowercase().contains(&search)
        {
            files.push(File {
                id,
                name: name.clone(),
                modified: modified.into(),
                etag: String::new(),
            });
        }
    }
    folders.sort_by_cached_key(|f| f.name.to_lowercase());
    files.sort_by_cached_key(|f| f.name.to_lowercase());
    Ok((folders, files))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webdav_paths_are_relative_to_one_secure_collection() {
        for endpoint in [
            "http://example.org/dav/",
            "https://user:pass@example.org/dav/",
            "https://example.org/dav/?token=123",
        ] {
            assert!(Server::new(endpoint, "user", "pass").is_err());
        }
        let s = Server::new("https://example.org/Files%20Here", "user", "pass").unwrap();
        assert_eq!(
            s.url("/A #1/100%.bts", false).unwrap().as_str(),
            "https://example.org/Files%20Here/A%20%231/100%25.bts"
        );
        for invalid in [
            "/../outside.bts",
            "//example.com/outside.bts",
            "/other.txt",
            "/a\\b.bts",
            "https://example.com/file.bts",
        ] {
            assert!(s.url(invalid, false).is_err());
        }
    }
    #[test]
    fn webdav_listing_accepts_only_immediate_children_and_decodes_once() {
        let url = Url::parse("https://example.org/dav/Notes/").unwrap();
        let mut xml = String::from(r#"<D:multistatus xmlns:D="DAV:">"#);
        for (href, kind) in [
            ("/dav/Notes/", "<D:collection/>"),
            ("Topics/", "<D:collection/>"),
            ("/dav/Notes/Fish%20%26%20Chips.bts", ""),
            ("100%2525.bigthoughts", ""),
            ("https://other.example.org/dav/Notes/escaped.bts", ""),
            ("/dav/Notes/Topics/sub.bts", ""),
            ("/dav/Notes/bad%2Fname.bts", ""),
            ("/outside.bts", ""),
            ("photo.png", ""),
        ] {
            xml.push_str(&format!("<D:response><D:href>{href}</D:href><D:propstat><D:prop><D:resourcetype>{kind}</D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"));
        }
        xml.push_str("</D:multistatus>");
        let (dirs, files) = listing(&url, "/Notes", &xml, "").unwrap();
        assert_eq!(dirs.len(), 1);
        assert_eq!(dirs[0].id, "/Notes/Topics");
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].id, "/Notes/100%25.bigthoughts");
        assert_eq!(files[1].name, "Fish & Chips.bts");
        assert_eq!(listing(&url, "/Notes", &xml, "CHIPS").unwrap().1.len(), 1);
    }
}
