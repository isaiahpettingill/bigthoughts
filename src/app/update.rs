//! Only stable releases from our own repository. Network and verification run off the UI thread.
use super::*;
use semver::Version;
use std::{
    fs,
    io::{Read, Write},
    process::Command,
    sync::mpsc,
};
const REPO: &str = "isaiahpettingill/bigthoughts";
const CURRENT: &str = crate::VERSION;
const IMAGE: &str = "BigThoughts-x86_64.AppImage";
const SETUP: &str = "BigThoughts-x64-Setup.exe";
const LIMIT: u64 = 256 * 1024 * 1024;
#[derive(Clone, Debug)]
struct Release {
    tag: String,
    asset: &'static str,
    sha: String,
    size: u64,
}
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn parse(v: &Value, current: &str, asset: &'static str) -> Result<Option<Release>> {
    let tag = v["tag_name"].as_str().ok_or("Missing release tag")?;
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).map_err(err)?;
    if v["draft"] == true
        || v["prerelease"] == true
        || !version.pre.is_empty()
        || !version.build.is_empty()
        || version <= Version::parse(current).map_err(err)?
    {
        return Ok(None);
    }
    let assets = v["assets"].as_array().ok_or("Release has no packages")?;
    let a = assets
        .iter()
        .find(|a| a["name"] == asset)
        .ok_or("No package for this platform")?;
    if asset == IMAGE && !assets.iter().any(|a| a["name"] == format!("{IMAGE}.asc")) {
        return Err("Missing AppImage signature".into());
    }
    let size = a["size"]
        .as_u64()
        .filter(|s| (1..=LIMIT).contains(s))
        .ok_or("Unexpected package size")?;
    let sha = a["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("Missing package SHA-256")?;
    Ok(Some(Release {
        tag: tag.into(),
        asset,
        sha: sha.into(),
        size,
    }))
}
fn fetch(url: &str, limit: u64) -> Result<Vec<u8>> {
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .user_agent(format!("BigThoughts/{CURRENT}"))
        .timeout_global(Some(Duration::from_secs(if limit > 1024 * 1024 {
            180
        } else {
            20
        })))
        .build();
    let mut r = ureq::Agent::new_with_config(config)
        .get(url)
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(404) if url.ends_with("releases/latest") => {
                "No public release is available yet.".into()
            }
            _ => err(e),
        })?;
    let mut bytes = Vec::new();
    r.body_mut()
        .as_reader()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(err)?;
    if bytes.len() as u64 > limit {
        return Err("Update exceeds size limit".into());
    }
    Ok(bytes)
}
fn latest() -> Result<Option<Release>> {
    let asset = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        IMAGE
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        SETUP
    } else {
        return Err("No signed update package for this platform".into());
    };
    let data = fetch(
        &format!("https://api.github.com/repos/{REPO}/releases/latest"),
        1024 * 1024,
    )?;
    parse(&serde_json::from_slice(&data).map_err(err)?, CURRENT, asset)
}
fn check_bytes(release: &Release, bytes: &[u8]) -> Result<()> {
    if bytes.len() as u64 != release.size
        || !media::digest(bytes).eq_ignore_ascii_case(&release.sha)
    {
        return Err("Package checksum mismatch".into());
    }
    Ok(())
}
#[cfg(target_os = "linux")]
fn keyring() -> Result<Vec<u8>> {
    use base64::Engine;
    let key = include_str!("../../packaging/signing/linux.asc")
        .lines()
        .skip_while(|s| !s.is_empty())
        .skip(1)
        .take_while(|s| !s.starts_with(['=', '-']))
        .collect::<String>();
    base64::engine::general_purpose::STANDARD
        .decode(key)
        .map_err(err)
}
fn running_appimage() -> Option<PathBuf> {
    // Other AppImages can pass their environment on to applications they launch.
    let appdir = PathBuf::from(std::env::var_os("APPDIR")?);
    if fs::canonicalize(appdir.join("usr/bin/bigthoughts")).ok()? != std::env::current_exe().ok()? {
        return None;
    }
    let path = PathBuf::from(std::env::var_os("APPIMAGE")?);
    (path.is_absolute()
        && path.is_file()
        && !path.is_symlink()
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("AppImage")))
    .then_some(path)
}
fn install(r: Release, target: PathBuf) -> Result<()> {
    let url = format!(
        "https://github.com/{REPO}/releases/download/{}/{}",
        r.tag, r.asset
    );
    let bytes = fetch(&url, r.size)?;
    check_bytes(&r, &bytes)?;
    let parent = target.parent().ok_or("Missing update folder")?;
    let dir = tempfile::tempdir_in(parent).map_err(err)?;
    let path = dir.path().join(r.asset);
    let mut file = fs::File::create_new(&path).map_err(err)?;
    file.write_all(&bytes).map_err(err)?;
    file.sync_all().map_err(err)?;
    drop(file);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let key = dir.path().join("release.gpg");
        let sig = dir.path().join("image.asc");
        fs::write(&key, keyring()?).map_err(err)?;
        fs::write(&sig, fetch(&format!("{url}.asc"), 65536)?).map_err(err)?;
        let ok = Command::new("gpgv")
            .arg("--keyring")
            .arg(&key)
            .arg(&sig)
            .arg(&path)
            .status()
            .map_err(|e| format!("Cannot verify update with gpgv: {e}"))?;
        if !ok.success() {
            return Err("Invalid AppImage signature".into());
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).map_err(err)?;
        fs::rename(path, target).map_err(err)?;
    }
    #[cfg(target_os = "windows")]
    {
        let pinned = media::digest(include_bytes!("../../packaging/signing/windows.cer"));
        let verify = r#"
            $ErrorActionPreference='Stop'
            $s=Get-AuthenticodeSignature -LiteralPath $env:BT_INSTALLER
            $sha=[Security.Cryptography.SHA256]::Create()
            $id=[BitConverter]::ToString($sha.ComputeHash($s.SignerCertificate.RawData)).Replace('-','')
            if ($s.Status -ne 'Valid' -or $id -ne $env:BT_SIGNER) {exit 1}
        "#;
        let status = crate::background_command("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", verify])
            .env("BT_INSTALLER", &path)
            .env("BT_SIGNER", pinned)
            .status()
            .map_err(err)?;
        if !status.success() {
            return Err("Windows signature could not be verified".into());
        }
        Command::new(&path).spawn().map_err(err)?;
        dir.keep();
    }
    Ok(())
}
#[derive(Default)]
pub(super) struct Updater {
    rx: Option<mpsc::Receiver<Result<Option<Release>>>>,
    available: Option<Release>,
    quiet: bool,
    installing: bool,
}
impl Updater {
    fn task(
        &mut self,
        ctx: &egui::Context,
        f: impl FnOnce() -> Result<Option<Release>> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint();
        });
    }
    pub(super) fn check(&mut self, ctx: &egui::Context, quiet: bool) {
        if self.rx.is_some() {
            self.quiet = false;
            return;
        }
        if quiet
            && (cfg!(debug_assertions) || !cfg!(any(target_os = "windows", target_os = "linux")))
        {
            return;
        }
        self.available = None;
        self.quiet = quiet;
        self.installing = false;
        self.task(ctx, latest);
    }
    pub(super) fn prompt(&self) -> bool {
        self.available.is_some() || self.rx.is_some() && !self.quiet
    }
    pub(super) fn poll(&mut self, ctx: &egui::Context) -> Option<String> {
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(result) => {
                    self.rx = None;
                    match result {
                        Ok(Some(r)) => self.available = Some(r),
                        Ok(None) if self.installing => {
                            return Some(
                                if cfg!(target_os = "windows") {
                                    "Installer started. Close BigThoughts to complete installation."
                                } else {
                                    "Update verified and saved. Launch the new AppImage to use it."
                                }
                                .into(),
                            );
                        }
                        Ok(None) if !self.quiet => {
                            return Some(format!("BigThoughts {CURRENT} is up to date."));
                        }
                        Err(e) if !self.quiet => return Some(format!("Update: {e}")),
                        _ => {}
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(_) => {
                    self.rx = None;
                    return Some("Update worker stopped".into());
                }
            }
        }
        if !self.prompt() {
            return None;
        }
        egui::Modal::new(egui::Id::unique("release")).show(ctx, |ui| {
            if let Some(r) = self.available.clone() {
                ui.heading(format!("BigThoughts {}", r.tag));
                ui.hyperlink_to(
                    "Release notes",
                    format!("https://github.com/{REPO}/releases/tag/{}", r.tag),
                );
                ui.horizontal(|ui| {
                    if ui.button("Later").clicked() || ctx.input(|i| i.key_pressed(Key::Escape)) {
                        self.available = None;
                    }
                    let image = running_appimage();
                    let download = r.asset == IMAGE && image.is_none();
                    if ui
                        .button(if download {
                            "Download AppImage…"
                        } else {
                            "Install update"
                        })
                        .clicked()
                    {
                        let target = if r.asset == SETUP {
                            Some(std::env::temp_dir().join(SETUP))
                        } else {
                            image
                                .or_else(|| rfd::FileDialog::new().set_file_name(IMAGE).save_file())
                        };
                        if let Some(target) = target {
                            self.available = None;
                            self.quiet = false;
                            self.installing = true;
                            self.task(ctx, move || install(r, target).map(|_| None));
                        }
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(if self.installing {
                        "Verifying update…"
                    } else {
                        "Checking for updates…"
                    });
                });
            }
        });
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_signed_packages_only() {
        let mut v = json!({"tag_name":"v1.10.0","assets":[{"name":IMAGE,"digest":format!("sha256:{}",media::digest(b"package")),"size":7},{"name":format!("{IMAGE}.asc")}]});
        let r = parse(&v, "1.9.9", IMAGE).unwrap().unwrap();
        assert!(check_bytes(&r, b"package").is_ok());
        assert!(check_bytes(&r, b"invalid").is_err());
        assert!(parse(&v, "1.10.0", IMAGE).unwrap().is_none());
        v["tag_name"] = json!("v2.0.0-rc.1");
        assert!(parse(&v, "1.9.0", IMAGE).unwrap().is_none());
        v["tag_name"] = json!("v2.0.0");
        v["assets"].as_array_mut().unwrap().pop();
        assert!(parse(&v, "1.0.0", IMAGE).is_err());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn public_key_is_embedded() {
        assert!(keyring().unwrap().len() > 100);
    }
}
