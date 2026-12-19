//! Explicit, device-local Typst Universe installs. No networking in World::file.
use super::{Bytes, Files, PACKAGES};
use std::{
    collections::{HashMap, HashSet},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, RwLock},
    time::Duration,
};
use typst::syntax::{
    SyntaxNode, ast,
    package::{PackageManifest, PackageSpec},
};
type Result<T> = std::result::Result<T, String>;
const MIB: usize = 1024 * 1024;
const MAX_CACHE: usize = 96 * MIB;
static INSTALLED: LazyLock<RwLock<HashMap<PackageSpec, Files>>> = LazyLock::new(Default::default);
static INSTALL: Mutex<()> = Mutex::new(());
fn directory() -> PathBuf {
    crate::media::cache_dir().join("typst-packages")
}
fn filename(spec: &PackageSpec) -> String {
    format!("{}-{}.tar.gz", spec.name, spec.version)
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub(super) fn file(spec: &PackageSpec, path: &Path) -> Option<Bytes> {
    INSTALLED.read().ok()?.get(spec)?.get(path).cloned()
}
fn imports(source: &str, queue: &mut Vec<PackageSpec>) -> Result<()> {
    let tree = typst::syntax::parse(source);
    let mut nodes: Vec<&SyntaxNode> = vec![&tree];
    while let Some(node) = nodes.pop() {
        let expr = node
            .cast::<ast::ModuleImport>()
            .map(|n| n.source())
            .or_else(|| node.cast::<ast::ModuleInclude>().map(|n| n.source()));
        if let Some(ast::Expr::Str(s)) = expr {
            let name = s.get();
            if name.starts_with('@') {
                let spec = name.parse::<PackageSpec>().map_err(err)?;
                if spec.namespace != "preview" {
                    return Err(format!("Unsupported Typst package: {spec}"));
                }
                queue.push(spec);
            }
        }
        nodes.extend(node.children());
    }
    Ok(())
}
fn unpack(blob: &[u8]) -> Result<(PackageSpec, Files)> {
    // Archive members stay virtual. Never extract paths or follow links.
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(blob).take(36 * MIB as u64));
    let mut files = Files::new();
    let mut remaining = 32 * MIB as u64;
    for item in archive.entries().map_err(err)? {
        let mut item = item.map_err(err)?;
        if item.header().entry_type().is_dir() {
            continue;
        }
        let path: PathBuf = item.path().map_err(err)?.components().collect();
        let path = path.strip_prefix(".").unwrap_or(&path);
        if !item.header().entry_type().is_file()
            || !path
                .components()
                .all(|p| matches!(p, std::path::Component::Normal(_)))
            || files.len() >= 4096
            || item.size() > remaining
        {
            return Err("Invalid or oversized Typst package".into());
        }
        remaining -= item.size();
        let mut data = vec![];
        item.read_to_end(&mut data).map_err(err)?;
        if files.insert(path.into(), Bytes::new(data)).is_some() {
            return Err("Duplicate package member".into());
        }
    }
    let manifest = files
        .get(Path::new("typst.toml"))
        .ok_or("Missing typst.toml")?;
    let manifest: PackageManifest =
        toml::from_str(std::str::from_utf8(manifest.as_slice()).map_err(err)?).map_err(err)?;
    let spec = format!(
        "@preview/{}:{}",
        manifest.package.name, manifest.package.version
    )
    .parse()
    .map_err(err)?;
    manifest.validate(&spec).map_err(err)?;
    Ok((spec, files))
}
fn size(files: &Files) -> usize {
    files.values().map(|b| b.as_slice().len() + 128).sum()
}
fn builtin(spec: &PackageSpec) -> bool {
    PACKAGES
        .iter()
        .any(|(name, v, _)| spec.name == *name && spec.version.to_string() == *v)
}

pub(crate) fn restore() -> bool {
    let Ok(_lock) = INSTALL.lock() else {
        return false;
    };
    let Ok(entries) = std::fs::read_dir(directory()) else {
        return false;
    };
    let mut used = 0;
    let mut changed = false;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.to_string_lossy().ends_with(".tar.gz")
            || !entry.file_type().is_ok_and(|t| t.is_file())
        {
            continue;
        }
        if let Ok(blob) = crate::media::read_file(&path, 12 * MIB as u64)
            && let Ok((spec, files)) = unpack(&blob)
            && !builtin(&spec)
            && entry.file_name() == filename(&spec).as_str()
            && used + size(&files) <= MAX_CACHE
        {
            used += size(&files);
            INSTALLED.write().unwrap().insert(spec, files);
            changed = true;
        }
    }
    changed
}

pub(crate) fn install(header: &str) -> Result<String> {
    let _lock = INSTALL.lock().map_err(err)?;
    let mut queue = vec![];
    imports(header, &mut queue)?;
    if queue.is_empty() {
        return Err("No @preview imports in Typst preamble".into());
    }
    let mut seen = HashSet::new();
    let mut pending = vec![];
    let mut used: usize = INSTALLED.read().unwrap().values().map(size).sum();
    let dir = directory();
    std::fs::create_dir_all(&dir).map_err(err)?;
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .https_only(true)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(30)))
            .build(),
    );
    while let Some(spec) = queue.pop() {
        if !seen.insert(spec.clone()) || builtin(&spec) {
            continue;
        }
        if seen.len() > 32 {
            return Err("Too many package dependencies".into());
        }
        if let Some(files) = INSTALLED.read().unwrap().get(&spec) {
            dependencies(files, &mut queue)?;
            continue;
        }
        let name = filename(&spec);
        let mut response = agent
            .get(format!("https://packages.typst.org/preview/{name}"))
            .call()
            .map_err(|e| format!("{spec}: {e}"))?;
        let blob = response
            .body_mut()
            .with_config()
            .limit(12 * MIB as u64)
            .read_to_vec()
            .map_err(err)?;
        let (actual, files) = unpack(&blob).map_err(|e| format!("{spec}: {e}"))?;
        if spec != actual {
            return Err(format!("Expected {spec}, got {actual}"));
        }
        used += size(&files);
        if used > MAX_CACHE {
            return Err("Typst package storage limit reached".into());
        }
        dependencies(&files, &mut queue)?;
        let mut temp = tempfile::NamedTempFile::new_in(&dir).map_err(err)?;
        temp.write_all(&blob).map_err(err)?;
        pending.push((spec, files, temp));
    }
    for (spec, _, temp) in &pending {
        temp.as_file()
            .sync_all()
            .map_err(|e| format!("{spec}: {e}"))?;
    }
    let mut ready = vec![];
    for (spec, files, temp) in pending {
        temp.persist(dir.join(filename(&spec))).map_err(err)?;
        ready.push((spec, files));
    }
    INSTALLED.write().unwrap().extend(ready);
    let mut names: Vec<_> = seen.iter().map(ToString::to_string).collect();
    names.sort();
    Ok(format!("Installed: {}", names.join(", ")))
}
fn dependencies(files: &Files, queue: &mut Vec<PackageSpec>) -> Result<()> {
    for (path, bytes) in files {
        if path.extension().is_some_and(|s| s == "typ")
            && let Ok(src) = std::str::from_utf8(bytes.as_slice())
            && src.contains('@')
        {
            imports(src, queue)?;
        }
    }
    Ok(())
}
#[test]
fn only_literal_imports_are_installed() {
    let mut queue = vec![];
    imports(
        "// #import \"@preview/ignored:1.0.0\"\n#import \"@preview/cetz-plot:0.1.4\": plot",
        &mut queue,
    )
    .unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].name, "cetz-plot");
}
