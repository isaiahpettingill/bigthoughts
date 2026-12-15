use crate::{
    document::{self, Result},
    media,
};
use serde_json::Value;
#[cfg(test)]
use serde_json::json;
use std::io::Write;
use std::{
    collections::HashSet,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
use tempfile::TempDir;
use zip::ZipArchive;
use zip::{ZipWriter, write::SimpleFileOptions};
pub const RECORDS: &str = "map.records";
pub const MANIFEST: &str = "bigthoughts.json";
const TOTAL: u64 = 256 * 1024 * 1024;
pub fn scratch() -> std::io::Result<TempDir> {
    #[cfg(target_os = "android")]
    {
        tempfile::tempdir_in(crate::android_data())
    }
    #[cfg(not(target_os = "android"))]
    {
        tempfile::tempdir()
    }
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn flat_doc(s: &str) -> bool {
    !s.starts_with('.') && s.ends_with(".md") && s.len() > 3 && !s.contains(['/', '\\', ':', '\0'])
}
fn safe_entry(s: &str) -> bool {
    !s.starts_with('/')
        && !s.contains(['\\', ':', '\0'])
        && s.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}
pub fn manifest(root: &Path) -> Result<Value> {
    let v: Value =
        serde_json::from_slice(&media::read_file(&root.join(MANIFEST), 64 * 1024)?).map_err(err)?;
    doc_name(&v)?;
    Ok(v)
}
pub fn doc_name(v: &Value) -> Result<&str> {
    if v["format"] == "bigthoughts"
        && matches!(v["version"].as_u64(), Some(2 | 3))
        && v["document"] == RECORDS
    {
        return Ok(RECORDS);
    }
    if v["format"] != "bigthoughts" || v["version"].as_u64() != Some(1) {
        return Err("Unsupported BigThoughts project version".into());
    }
    v["document"]
        .as_str()
        .filter(|p| flat_doc(p))
        .ok_or_else(|| "Invalid project document path".into())
}
#[cfg(test)]
pub fn next_manifest(previous: Option<Value>, doc: &Path, title: &str) -> Result<Value> {
    let name = doc
        .file_name()
        .and_then(|p| p.to_str())
        .filter(|n| flat_doc(n))
        .ok_or("Expected a root Markdown filename")?;
    let mut v = previous.filter(Value::is_object).unwrap_or_else(|| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let id =
            media::digest(format!("{now}:{}:{}", std::process::id(), doc.display()).as_bytes());
        json!({"format":"bigthoughts","version":1,"projectId":&id[..24],"metadata":{}})
    });
    v["document"] = json!(name);
    v["title"] = json!(title);
    v["lastEditor"] = json!(crate::VERSION);
    Ok(v)
}
#[cfg(test)]
pub fn write_manifest(root: &Path, v: &Value) -> Result<()> {
    let path = root.join(MANIFEST);
    document::save(
        &path,
        &format!("{}\n", serde_json::to_string_pretty(v).map_err(err)?),
    )
    .map_err(err)
}
fn media_files(root: &Path) -> Result<Vec<PathBuf>> {
    if !root.exists() {
        return Ok(vec![]);
    }
    if fs::symlink_metadata(root)
        .map_err(err)?
        .file_type()
        .is_symlink()
    {
        return Err("Media folder may not be a symlink".into());
    }
    let mut dirs = vec![root.to_owned()];
    let mut files = Vec::new();
    while let Some(d) = dirs.pop() {
        for e in fs::read_dir(d).map_err(err)? {
            let e = e.map_err(err)?;
            let ty = e.file_type().map_err(err)?;
            if ty.is_dir() {
                dirs.push(e.path());
            } else if ty.is_file() {
                files.push(e.path());
            } else {
                return Err("Unsupported media entry".into());
            }
            if files.len() + dirs.len() > 10_000 {
                return Err("Project entry limit exceeded".into());
            }
        }
    }
    files.sort();
    Ok(files)
}
pub fn copy_assets(src_doc: &Path, dst_doc: &Path) -> Result<()> {
    let src = src_doc.with_file_name(document::media_name(src_doc));
    let dst = dst_doc.with_file_name(document::media_name(dst_doc));
    if src == dst {
        return Ok(());
    }
    let mut total = 0u64;
    for p in media_files(&src)? {
        let relative = p.strip_prefix(&src).map_err(err)?;
        let mut parent = dst.clone();
        for c in relative.parent().into_iter().flat_map(Path::components) {
            parent.push(c);
            if parent.exists()
                && fs::symlink_metadata(&parent)
                    .map_err(err)?
                    .file_type()
                    .is_symlink()
            {
                return Err("Media destination contains a symlink".into());
            }
        }
        if dst.exists()
            && fs::symlink_metadata(&dst)
                .map_err(err)?
                .file_type()
                .is_symlink()
        {
            return Err("Media destination contains a symlink".into());
        }
        fs::create_dir_all(&parent).map_err(err)?;
        let b = media::read_file(&p, media::MAX_FILE)?;
        total += b.len() as u64;
        if total > TOTAL {
            return Err("Total media limit exceeded".into());
        }
        media::write_asset(&dst.join(relative), &b)?;
    }
    Ok(())
}
pub fn pack(doc: &Path, v: &Value, out: &Path, fonts: &[&Value]) -> Result<()> {
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(err)?;
    let mut z = ZipWriter::new(tmp.as_file_mut());
    let opt = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let manifest = json_bytes(v)?;
    let name = doc_name(v)?;
    z.start_file(MANIFEST, opt).map_err(err)?;
    z.write_all(&manifest).map_err(err)?;
    z.start_file(name, opt).map_err(err)?;
    z.write_all(&media::read_file(doc, 16 * 1024 * 1024)?)
        .map_err(err)?;
    let m = doc.with_file_name(document::media_name(doc));
    let mut total = manifest.len() as u64 + fs::metadata(doc).map_err(err)?.len();
    // Keep previous fonts in the working directory for undo, not in the shared file.
    let font_dir = m.join(crate::map_font::ASSET_DIR);
    let kept_fonts: HashSet<_> = fonts
        .iter()
        .flat_map(|font| {
            ["file", "license"]
                .into_iter()
                .filter_map(|key| font[key].as_str())
        })
        .map(|rel| doc.parent().unwrap_or(Path::new(".")).join(rel))
        .collect();
    let files = media_files(&m)?
        .into_iter()
        .filter(|p| !p.starts_with(&font_dir) || kept_fonts.contains(p))
        .collect::<Vec<_>>();
    if files.len() + 2 > 10_000 || manifest.len() > 64 * 1024 {
        return Err("Project exceeds archive limits".into());
    }
    let mut names = HashSet::new();
    for p in files {
        let k = format!(
            "{}/{}",
            document::media_name(doc),
            p.strip_prefix(&m)
                .map_err(err)?
                .to_str()
                .ok_or("Non-UTF8 media name")?
                .replace('\\', "/")
        );
        if !safe_entry(&k) || !names.insert(k.to_lowercase()) {
            return Err("Invalid or duplicate media name".into());
        }
        let b = media::read_file(&p, media::MAX_FILE)?;
        total += b.len() as u64;
        if total > TOTAL {
            return Err("Total media limit exceeded".into());
        }
        z.start_file(k, opt).map_err(err)?;
        z.write_all(&b).map_err(err)?;
    }
    z.finish().map_err(err)?;
    tmp.as_file().sync_all().map_err(err)?;
    tmp.persist(out).map_err(err)?;
    Ok(())
}
fn json_bytes(v: &Value) -> Result<Vec<u8>> {
    let mut b = serde_json::to_vec_pretty(v).map_err(err)?;
    b.push(b'\n');
    Ok(b)
}
pub fn unpack(path: &Path) -> Result<(TempDir, PathBuf, Value)> {
    let mut z = ZipArchive::new(File::open(path).map_err(err)?).map_err(err)?;
    if z.len() > 10_000 {
        return Err("Project entry limit exceeded".into());
    }
    let v: Value = {
        let f = z.by_name(MANIFEST).map_err(err)?;
        if f.size() > 64 * 1024 {
            return Err("Project manifest too large".into());
        }
        serde_json::from_reader(f.take(64 * 1024 + 1)).map_err(err)?
    };
    let doc = doc_name(&v)?.to_owned();
    let m = format!("{}/", document::media_name(Path::new(&doc)));
    let dir = scratch().map_err(err)?;
    let mut seen = HashSet::new();
    let mut total = 0;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(err)?;
        let k = f.name().to_owned();
        let is_dir = f.is_dir();
        let clean = k.trim_end_matches('/');
        if !safe_entry(clean)
            || !seen.insert(clean.to_lowercase())
            || f.unix_mode().is_some_and(|n| n & 0o170000 == 0o120000)
        {
            return Err("Unsafe or duplicate project entry".into());
        }
        if is_dir {
            if k != m && !k.starts_with(&m) {
                return Err("Unexpected project directory".into());
            }
            continue;
        }
        let max = if k == MANIFEST {
            64 * 1024
        } else if k == doc {
            16 * 1024 * 1024
        } else if k.starts_with(&m) {
            media::MAX_FILE
        } else {
            return Err("Unexpected project file".into());
        };
        if f.size() > max {
            return Err("Project member exceeds size limit".into());
        }
        total += f.size();
        if total > TOTAL {
            return Err("Project archive exceeds total size limit".into());
        }
        let mut b = Vec::new();
        (&mut f).take(max + 1).read_to_end(&mut b).map_err(err)?;
        if b.len() as u64 > max || b.len() as u64 != f.size() {
            return Err("Invalid project member size".into());
        }
        let dest = dir.path().join(k);
        fs::create_dir_all(dest.parent().unwrap()).map_err(err)?;
        media::write_asset(&dest, &b)?;
    }
    let file = dir.path().join(doc);
    if !file.is_file() {
        return Err("Missing project document".into());
    }
    Ok((dir, file, v))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_archive_roundtrip() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("test.md");
        fs::write(&d, "example").unwrap();
        let rel = media::copy_into(&d, "document.bin", b"our own data").unwrap();
        let v = next_manifest(None, &d, "Test").unwrap();
        write_manifest(t.path(), &v).unwrap();
        assert_eq!(manifest(t.path()).unwrap(), v);
        let output = t.path().join("test.bigthoughts");
        pack(&d, &v, &output, &[]).unwrap();
        let (_tmp, f, new) = unpack(&output).unwrap();
        assert_eq!(new, v);
        assert_eq!(fs::read_to_string(&f).unwrap(), "example");
        assert_eq!(
            fs::read(document::resolve_media(&f, &rel).unwrap()).unwrap(),
            b"our own data"
        );
    }
    #[test]
    fn rejects_outside_media() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("bad.zip");
        let mut z = ZipWriter::new(File::create(&p).unwrap());
        let v = next_manifest(None, Path::new("test.md"), "Bad").unwrap();
        z.start_file(MANIFEST, SimpleFileOptions::default())
            .unwrap();
        z.write_all(&json_bytes(&v).unwrap()).unwrap();
        z.start_file("test.media/../outside", SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"no").unwrap();
        z.finish().unwrap();
        assert!(unpack(&p).is_err());
    }
}
