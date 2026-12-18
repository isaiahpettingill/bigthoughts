use super::*;
use std::os::unix::ffi::OsStringExt;

// %u may still arrive as a local path. Decode only local file URLs; the
// original escaping of a gdrive: URL belongs to KIO, not to the filesystem.
pub(crate) fn local_url(url: &str) -> Option<PathBuf> {
    let path = url.strip_prefix("file://")?;
    let path = if path.starts_with("localhost/") {
        &path["localhost".len()..]
    } else {
        path
    };
    if !path.starts_with('/') {
        return None;
    }
    Some(std::ffi::OsString::from_vec(percent_encoding::percent_decode_str(path).collect()).into())
}

fn kio(method: &str, argument: &Path) -> Result<PathBuf> {
    let output = std::process::Command::new("busctl")
        .args([
            "--user",
            "--json=short",
            "--timeout=120s",
            "call",
            "org.kde.KIOFuse",
            "/org/kde/KIOFuse",
            "org.kde.KIOFuse.VFS",
            method,
            "s",
        ])
        .arg(argument)
        .output()
        .map_err(|e| format!("Cannot start busctl for KIO Fuse: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "KIO Fuse: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let reply: Value = serde_json::from_slice(&output.stdout).map_err(err)?;
    reply["data"][0]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| "Invalid KIO Fuse response".into())
}

pub(super) fn resolve(source: &Path) -> Result<(PathBuf, Option<PathBuf>)> {
    if drive_url(source) {
        let path = kio("mountUrl", source)?;
        if !path.is_absolute() {
            return Err("Invalid KIO Fuse mount path".into());
        }
        return Ok((path, Some(source.to_owned())));
    }
    // A portal file picker may provide a session-specific FUSE path instead.
    let url = if desktop_mount(source) && source.iter().any(|p| p == "gdrive") {
        kio("remoteUrl", source).ok().filter(|url| drive_url(url))
    } else {
        None
    };
    Ok((source.to_owned(), url))
}

#[test]
fn launcher_preserves_drive_urls_and_decodes_file_urls_once() {
    assert_eq!(
        local_url("file:///tmp/Map%20%231%2520.bts").unwrap(),
        Path::new("/tmp/Map #1%20.bts")
    );
    assert!(local_url("file://host/map.bts").is_none());
    let source = Path::new("gdrive:/account/a%20b.bts");
    assert_eq!(document_path(source), source);
    assert!(desktop_mount(Path::new(
        "/run/user/1000/kio-fuse-AbC123/gdrive/account/map.bts"
    )));
    assert!(!desktop_mount(Path::new("/home/user/doc/map.bts")));
}
