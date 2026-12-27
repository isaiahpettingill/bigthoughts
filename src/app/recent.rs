use super::*;

const LIMIT: usize = 12;

// Local entries remain plain JSON strings for existing recent-maps.json files.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub(super) enum Entry {
    Local(PathBuf),
    Drive {
        account: String,
        id: String,
        name: String,
    },
}
impl Entry {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Drive {
                    account: a, id: i, ..
                },
                Self::Drive {
                    account: b, id: j, ..
                },
            ) => a == b && i == j,
            _ => self == other,
        }
    }
    pub(super) fn button(&self, ui: &mut Ui) -> bool {
        let hint = match self {
            Self::Local(p) => p.to_string_lossy().into_owned(),
            Self::Drive { name, account, .. } => {
                format!("{} · {name}", crate::drive::Provider::of(account).name())
            }
        };
        ui.add(egui::Button::new(label(self)).truncate())
            .on_hover_text(hint)
            .clicked()
    }
}

pub(super) struct Recent {
    path: PathBuf,
    entries: Vec<Entry>,
}

impl Recent {
    pub(super) fn load() -> Self {
        Self::read(media::cache_dir().join("recent-maps.json"))
    }

    fn read(path: PathBuf) -> Self {
        let entries: Vec<Entry> = media::read_file(&path, 256 * 1024)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let mut recent = Self {
            path,
            entries: Vec::new(),
        };
        for entry in entries {
            let valid = match &entry {
                Entry::Local(p) => {
                    !cfg!(target_os = "android")
                        && (p.is_absolute() || crate::workspace::drive_url(p))
                }
                Entry::Drive { account, id, name } => {
                    !account.is_empty() && !id.is_empty() && !name.is_empty()
                }
            };
            if valid && !recent.entries.iter().any(|e| e.same(&entry)) {
                recent.entries.push(entry);
            }
            if recent.entries.len() == LIMIT {
                break;
            }
        }
        recent
    }

    pub(super) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn persist(&self) {
        if let Ok(json) = serde_json::to_string(&self.entries) {
            let _ = std::fs::create_dir_all(self.path.parent().unwrap())
                .and_then(|_| document::save(&self.path, &json));
        }
    }

    pub(super) fn remember(&mut self, path: &Path) {
        let path = crate::workspace::document_path(path);
        if path.to_str().is_some() {
            self.push(Entry::Local(path));
        }
    }
    pub(super) fn drive(&mut self, b: &crate::drive::Binding) {
        self.push(Entry::Drive {
            account: b.account.clone(),
            id: b.file.id.clone(),
            name: b.file.name.clone(),
        });
    }
    fn push(&mut self, entry: Entry) {
        if self.entries.first() == Some(&entry) {
            return;
        }
        self.entries.retain(|p| !p.same(&entry));
        self.entries.insert(0, entry);
        self.entries.truncate(LIMIT);
        self.persist();
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.persist();
    }
}

fn label(entry: &Entry) -> String {
    let path = match entry {
        Entry::Drive { name, account, .. } => {
            return format!("{name} · {}", crate::drive::Provider::of(account).name());
        }
        Entry::Local(path) => path.as_path(),
    };
    let displayed = if path.ends_with(crate::project::RECORDS) {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    displayed
        .file_name()
        .unwrap_or(displayed.as_os_str())
        .to_string_lossy()
        .into_owned()
}

impl BigThoughts {
    pub(super) fn open_recent(&mut self, entry: Entry, ctx: &egui::Context) {
        match entry {
            Entry::Local(path) => self.action(Action::Open(path), ctx),
            Entry::Drive { account, id, .. } => self.open_drive_recent(account, id, ctx),
        }
    }
    pub(super) fn recent_menu(&mut self, ui: &mut Ui) {
        let mut open = None;
        let mut clear = false;
        ui.add_enabled_ui(!self.recent.entries.is_empty(), |ui| {
            ui.menu_button("Open Recent", |ui| {
                ui.set_max_width(280.);
                for path in &self.recent.entries {
                    if path.button(ui) {
                        open = Some(path.clone());
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("Clear Recent").clicked() {
                    clear = true;
                    ui.close();
                }
            });
        });
        if clear {
            self.recent.clear();
        }
        if let Some(path) = open {
            self.open_recent(path, ui.ctx());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_history_uses_account_and_id_not_title() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recent.json");
        let mut recent = Recent::read(path.clone());
        for (account, name) in [("a", "Map"), ("b", "Map"), ("a", "Renamed")] {
            recent.push(Entry::Drive {
                account: account.into(),
                id: "123".into(),
                name: name.into(),
            });
        }
        let loaded = Recent::read(path);
        assert_eq!(loaded.entries.len(), 2);
        assert_eq!(label(&loaded.entries[0]), "Renamed · Google Drive");
        assert_eq!(loaded.entries, recent.entries);
    }
    #[test]
    fn recent_list_is_bounded_deduplicated_and_persistent() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = dir.path().join("settings/recent.json");
        let mut recent = Recent::read(prefs.clone());
        for i in 0..LIMIT + 2 {
            let path = dir.path().join(format!("map-{i}.bts"));
            std::fs::write(&path, "map").unwrap();
            recent.remember(&path);
        }
        assert_eq!(recent.entries.len(), LIMIT);
        assert_eq!(
            label(recent.entries.first().unwrap()),
            format!("map-{}.bts", LIMIT + 1)
        );
        recent.remember(&dir.path().join("./map-2.bts"));
        assert_eq!(label(recent.entries.first().unwrap()), "map-2.bts");
        assert_eq!(recent.entries.len(), LIMIT);
        assert_eq!(Recent::read(prefs.clone()).entries, recent.entries);
        recent.clear();
        assert!(Recent::read(prefs).entries.is_empty());
    }

    #[test]
    fn git_maps_use_the_repository_folder_name() {
        assert_eq!(
            label(&Entry::Local(
                Path::new("study-notes").join(crate::project::RECORDS)
            )),
            "study-notes"
        );
    }
}
