use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

const ID: &str = "io.github.isaiahpettingill.BigThoughts";
const DESKTOP: &str = include_str!("../../packaging/linux/bigthoughts.desktop");
const MIME: &[u8] = include_bytes!("../../packaging/linux/bigthoughts.xml");
const ICON: &[u8] = include_bytes!("../../assets/bigthoughts.png");

fn quote_exec_arg(arg: &str) -> String {
    let mut exec = String::from("\"");
    for ch in arg.chars() {
        match ch {
            // Escape once for the Exec parser and again for the desktop-entry parser.
            '\\' => exec.push_str("\\\\\\\\"),
            '"' | '$' | '`' => {
                exec.push_str("\\\\");
                exec.push(ch);
            }
            '%' => exec.push_str("%%"),
            _ => exec.push(ch),
        }
    }
    exec.push('"');
    exec
}

fn desktop_entry(executable: &Path) -> Option<String> {
    let path = executable.to_str()?;
    if !executable.is_absolute() || path.chars().any(char::is_control) {
        return None;
    }
    // Some launchers look up the executable before expanding field codes. Give
    // them a fixed command; the actual executable and file remain positional arguments.
    let exec = format!(
        "Exec=/bin/sh -c {} {} %f",
        quote_exec_arg(r#"exec "$0" "$@""#),
        quote_exec_arg(path)
    );
    Some(
        DESKTOP
            .replace("Exec=bigthoughts %f", &exec)
            .replace("Icon=bigthoughts", &format!("Icon={ID}")),
    )
}

fn install_file(path: &Path, contents: &[u8]) -> io::Result<bool> {
    if fs::metadata(path).is_ok_and(|m| m.len() == contents.len() as u64)
        && fs::read(path).is_ok_and(|current| current == contents)
    {
        return Ok(false);
    }
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(contents)?;
    temp.persist(path)?;
    Ok(true)
}

fn install_registration(data: &Path, executable: &Path) -> io::Result<(bool, bool)> {
    let mut desktop = desktop_entry(executable).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid desktop executable path",
        )
    })?;
    // CachyOS Package Installer creates a menu launcher without a file
    // argument. Keep our %f handler for file managers, but not a second icon.
    if fs::read_to_string(data.join("applications/bigthoughts.desktop")).is_ok_and(|entry| {
        entry.lines().any(|line| {
            line.strip_prefix("X-CachyOS-PI-AppImage=")
                .is_some_and(|path| Path::new(path) == executable)
        }) && !entry
            .lines()
            .any(|line| matches!(line, "Hidden=true" | "NoDisplay=true"))
    }) {
        desktop.push_str("NoDisplay=true\n");
    }
    let mime_changed = install_file(&data.join(format!("mime/packages/{ID}.xml")), MIME)?;
    install_file(
        &data.join(format!("icons/hicolor/256x256/apps/{ID}.png")),
        ICON,
    )?;
    let entry_changed = install_file(
        &data.join(format!("applications/{ID}.desktop")),
        desktop.as_bytes(),
    )?;
    Ok((mime_changed, entry_changed))
}

pub(super) fn register_bundled() {
    let executable = super::update::running_appimage().or_else(|| {
        let executable = std::env::current_exe().ok()?;
        executable
            .with_file_name("licenses")
            .join("LICENSE")
            .is_file()
            .then_some(executable)
    });
    let Some(executable) = executable else { return };
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")));
    let Some(data) = data.filter(|p| p.is_absolute()) else {
        return;
    };
    let Ok((mime_changed, entry_changed)) = install_registration(&data, &executable) else {
        return;
    };
    if mime_changed || !data.join("mime/globs2").is_file() {
        let _ = Command::new("update-mime-database")
            .arg(data.join("mime"))
            .output();
    }
    if entry_changed || !data.join("applications/mimeinfo.cache").is_file() {
        let _ = Command::new("update-desktop-database")
            .arg(data.join("applications"))
            .output();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mimetype_matches_the_native_map_extensions() {
        let xml = roxmltree::Document::parse(std::str::from_utf8(MIME).unwrap()).unwrap();
        let types = xml
            .descendants()
            .find(|n| n.has_tag_name("mime-type"))
            .unwrap();
        let globs: Vec<_> = types
            .children()
            .filter(|n| n.has_tag_name("glob"))
            .filter_map(|n| n.attribute("pattern")?.strip_prefix("*."))
            .collect();
        assert_eq!(globs, crate::workspace::MAP_EXTENSIONS);
        assert!(DESKTOP.contains(&format!("MimeType={};", types.attribute("type").unwrap())));
    }

    #[test]
    fn cachyos_launcher_hides_only_the_matching_menu_entry() {
        let data = tempfile::tempdir().unwrap();
        let exe = Path::new("/home/test/Big Thoughts.AppImage");
        let apps = data.path().join("applications");
        let installer = apps.join("bigthoughts.desktop");
        let ours = apps.join(format!("{ID}.desktop"));
        install_registration(data.path(), exe).unwrap();
        let original = fs::read_to_string(&ours).unwrap();
        let launcher = format!("[Desktop Entry]\nX-CachyOS-PI-AppImage={}\n", exe.display());
        fs::write(&installer, &launcher).unwrap();
        assert_eq!(
            install_registration(data.path(), exe).unwrap(),
            (false, true)
        );
        assert_eq!(
            fs::read_to_string(&ours).unwrap(),
            format!("{original}NoDisplay=true\n")
        );
        assert_eq!(fs::read_to_string(&installer).unwrap(), launcher);
        assert_eq!(
            install_registration(data.path(), exe).unwrap(),
            (false, false)
        );
        fs::write(&installer, launcher.replace("Big Thoughts", "Other")).unwrap();
        install_registration(data.path(), exe).unwrap();
        assert_eq!(fs::read_to_string(ours).unwrap(), original);
    }

    #[test]
    fn registration_is_per_user_and_only_rewrites_changes() {
        let data = tempfile::tempdir().unwrap();
        let exe = Path::new("/home/test/BigThoughts 100%.AppImage");
        assert_eq!(
            install_registration(data.path(), exe).unwrap(),
            (true, true)
        );
        assert_eq!(
            install_registration(data.path(), exe).unwrap(),
            (false, false)
        );
        let entry =
            fs::read_to_string(data.path().join(format!("applications/{ID}.desktop"))).unwrap();
        assert!(entry.contains("Exec=/bin/sh -c "));
        assert!(entry.contains("\"/home/test/BigThoughts 100%%.AppImage\" %f"));
        assert!(!data.path().join("applications/mimeapps.list").exists());
        assert_eq!(
            install_registration(data.path(), Path::new("/some/new location/bigthoughts")).unwrap(),
            (false, true)
        );
    }
}
