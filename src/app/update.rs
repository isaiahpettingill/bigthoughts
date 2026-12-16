//! Only stable releases from our own repository. Network and verification run off the UI thread.
use super::*;
use semver::Version;
use std::{
    fs,
    io::{Read, Write},
    sync::mpsc,
};
#[cfg(target_os = "windows")]
mod windows_signature;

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
    let signature = if asset == IMAGE {
        "BigThoughts-x86_64.AppImage.asc"
    } else {
        "BigThoughts-x64-Setup.exe.sig"
    };
    if !assets.iter().any(|a| a["name"] == signature) {
        return Err("Missing update signature".into());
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
pub(super) fn running_appimage() -> Option<PathBuf> {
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
const STAGING_PREFIX: &str = "bigthoughts-update-";

enum Target {
    #[cfg(target_os = "windows")]
    Windows(PathBuf),
    #[cfg(target_os = "linux")]
    AppImage(PathBuf),
    #[cfg(not(target_os = "windows"))]
    Download(PathBuf),
}

struct Prepared {
    _dir: tempfile::TempDir,
    asset: PathBuf,
    target: Target,
}

impl Prepared {
    fn apply(self, map: Option<PathBuf>) -> Result<()> {
        match self.target {
            #[cfg(target_os = "windows")]
            Target::Windows(exe) => {
                crate::background_command(&self.asset)
                    .args(["/S", "/BTUPDATE=1"])
                    .env("BIGTHOUGHTS_UPDATE_PID", std::process::id().to_string())
                    .env("BIGTHOUGHTS_UPDATE_EXE", exe)
                    .env(
                        "BIGTHOUGHTS_UPDATE_MAP",
                        map.as_deref().unwrap_or(Path::new("")),
                    )
                    .spawn()
                    .map_err(err)?;
                // NSIS is using this file until the update and restart have finished.
                self._dir.keep();
            }
            #[cfg(target_os = "linux")]
            Target::AppImage(path) => {
                fs::rename(&self.asset, &path).map_err(err)?;
                *RESTART.lock().expect("restart lock") = Some((path, map));
            }
            #[cfg(not(target_os = "windows"))]
            Target::Download(_) => unreachable!(),
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub(super) fn startup_update_status() -> Option<String> {
    if let Some(dir) = std::env::var_os("BIGTHOUGHTS_UPDATE_CLEANUP").map(PathBuf::from) {
        std::thread::spawn(move || {
            let parent = dir.parent().and_then(|p| fs::canonicalize(p).ok());
            if parent.is_none()
                || parent != fs::canonicalize(std::env::temp_dir()).ok()
                || !dir
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.starts_with(STAGING_PREFIX))
                || !fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_dir())
            {
                return;
            }
            // The previous process can still have the installer open briefly.
            for _ in 0..30 {
                match fs::remove_file(dir.join(SETUP)) {
                    Ok(()) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            }
            let _ = fs::remove_dir(dir);
        });
    }
    (std::env::var_os("BIGTHOUGHTS_UPDATE_FAILED").as_deref() == Some(std::ffi::OsStr::new("1")))
        .then(|| {
            "Update could not be installed. Close other BigThoughts windows and try again.".into()
        })
}

#[cfg(target_os = "linux")]
static RESTART: std::sync::Mutex<Option<(PathBuf, Option<PathBuf>)>> = std::sync::Mutex::new(None);

#[cfg(target_os = "linux")]
pub(crate) fn restart_appimage() {
    use std::os::unix::process::CommandExt;
    let Some((exe, map)) = RESTART.lock().expect("restart lock").take() else {
        return;
    };
    let mut command = std::process::Command::new(exe);
    if let Some(map) = map {
        command.arg(map);
    }
    // An AppImage runtime must populate these for its own mounted image.
    for name in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        command.env_remove(name);
    }
    let error = command.exec();
    eprintln!("Could not restart BigThoughts: {error}");
}

fn prepare(r: Release, target: Target) -> Result<Outcome> {
    let url = format!(
        "https://github.com/{REPO}/releases/download/{}/{}",
        r.tag, r.asset
    );
    let bytes = fetch(&url, r.size)?;
    check_bytes(&r, &bytes)?;
    #[cfg(target_os = "windows")]
    if !windows_signature::verify(&bytes, &fetch(&format!("{url}.sig"), 4096)?) {
        return Err("Invalid Windows update signature".into());
    }
    let location = match &target {
        #[cfg(target_os = "windows")]
        Target::Windows(_) => std::env::temp_dir(),
        #[cfg(target_os = "linux")]
        Target::AppImage(path) => path.parent().ok_or("Missing update folder")?.to_path_buf(),
        #[cfg(not(target_os = "windows"))]
        Target::Download(path) => path
            .parent()
            .ok_or("Missing download folder")?
            .to_path_buf(),
    };
    let dir = tempfile::Builder::new()
        .prefix(STAGING_PREFIX)
        .tempdir_in(location)
        .map_err(err)?;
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
        let ok = std::process::Command::new("gpgv")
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
    }
    #[cfg(not(target_os = "windows"))]
    if let Target::Download(dest) = target {
        fs::rename(path, dest).map_err(err)?;
        return Ok(Outcome::Downloaded);
    }
    Ok(Outcome::Ready(Prepared {
        _dir: dir,
        asset: path,
        target,
    }))
}

enum Outcome {
    Checked(Option<Release>),
    Ready(Prepared),
    #[cfg(not(target_os = "windows"))]
    Downloaded,
}
pub(super) enum Event {
    Ready,
    Notice(String),
}
#[derive(Default)]
pub(super) struct Updater {
    rx: Option<mpsc::Receiver<Result<Outcome>>>,
    staged: Option<Prepared>,
    available: Option<Release>,
    quiet: bool,
    installing: bool,
    error: Option<String>,
}
impl Updater {
    fn task(&mut self, ctx: &egui::Context, f: impl FnOnce() -> Result<Outcome> + Send + 'static) {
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
        self.task(ctx, || latest().map(Outcome::Checked));
    }
    pub(super) fn prompt(&self) -> bool {
        self.available.is_some() || self.rx.is_some() && !self.quiet
    }
    pub(super) fn apply(&mut self, map: Option<PathBuf>) -> Result<()> {
        self.staged.take().ok_or("No prepared update")?.apply(map)
    }
    pub(super) fn cancel(&mut self) {
        self.staged = None;
    }
    pub(super) fn poll(&mut self, ctx: &egui::Context) -> Option<Event> {
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(result) => {
                    self.rx = None;
                    match result {
                        Ok(Outcome::Checked(Some(r))) => self.available = Some(r),
                        Ok(Outcome::Ready(update)) => {
                            self.staged = Some(update);
                            return Some(Event::Ready);
                        }
                        #[cfg(not(target_os = "windows"))]
                        Ok(Outcome::Downloaded) => {
                            return Some(Event::Notice("AppImage verified and saved.".into()));
                        }
                        Ok(Outcome::Checked(None)) if !self.quiet => {
                            return Some(Event::Notice(format!(
                                "BigThoughts {CURRENT} is up to date."
                            )));
                        }
                        Err(e) if !self.quiet => {
                            return Some(Event::Notice(format!("Update: {e}")));
                        }
                        _ => {}
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(_) => {
                    self.rx = None;
                    return Some(Event::Notice("Update worker stopped".into()));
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
                modal_actions(ui, |ui| {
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
                        let target = choose_target(image);
                        match target {
                            Ok(Some(target)) => {
                                self.available = None;
                                self.quiet = false;
                                self.installing = true;
                                self.task(ctx, move || prepare(r, target));
                            }
                            Ok(None) => {}
                            Err(e) => self.error = Some(e),
                        }
                    }
                    if ui.button("Later").clicked() || ctx.input(|i| i.key_pressed(Key::Escape)) {
                        self.available = None;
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
        self.error
            .take()
            .map(|e| Event::Notice(format!("Update: {e}")))
    }
}

fn choose_target(image: Option<PathBuf>) -> Result<Option<Target>> {
    #[cfg(target_os = "windows")]
    {
        let _ = image;
        return std::env::current_exe()
            .map(|p| Some(Target::Windows(p)))
            .map_err(err);
    }
    #[cfg(target_os = "linux")]
    if let Some(path) = image {
        return Ok(Some(Target::AppImage(path)));
    }
    #[cfg(not(target_os = "windows"))]
    Ok(rfd::FileDialog::new()
        .set_file_name(IMAGE)
        .save_file()
        .map(Target::Download))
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
    #[test]
    fn windows_installer_requires_detached_signature() {
        let mut v = json!({"tag_name":"v1.1.0","assets":[{"name":SETUP,"digest":format!("sha256:{}",media::digest(b"package")),"size":7}]});
        assert!(parse(&v, "1.0.0", SETUP).is_err());
        v["assets"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":format!("{SETUP}.sig")}));
        assert!(parse(&v, "1.0.0", SETUP).unwrap().is_some());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn verified_appimage_is_replaced_only_at_handoff_and_reopens_the_map() {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join("BigThoughts.AppImage");
        let map = folder.path().join("Study Notes.bts");
        fs::write(&app, b"old app").unwrap();
        let staged = tempfile::tempdir_in(folder.path()).unwrap();
        let asset = staged.path().join(IMAGE);
        fs::write(&asset, b"verified update").unwrap();
        let update = Prepared {
            _dir: staged,
            asset,
            target: Target::AppImage(app.clone()),
        };
        assert_eq!(fs::read(&app).unwrap(), b"old app");
        update.apply(Some(map.clone())).unwrap();
        assert_eq!(fs::read(&app).unwrap(), b"verified update");
        assert_eq!(RESTART.lock().unwrap().take(), Some((app, Some(map))));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn public_key_is_embedded() {
        assert!(keyring().unwrap().len() > 100);
    }
}
