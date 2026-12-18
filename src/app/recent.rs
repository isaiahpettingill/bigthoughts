use super::*;

const LIMIT: usize = 12;

pub(super) struct Recent {
    path: PathBuf,
    entries: Vec<PathBuf>,
}

impl Recent {
    pub(super) fn load() -> Self {
        Self::read(media::cache_dir().join("recent-maps.json"))
    }

    fn read(path: PathBuf) -> Self {
        let entries: Vec<PathBuf> = media::read_file(&path, 256 * 1024)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        let mut seen = HashSet::new();
        let entries = entries
            .into_iter()
            .filter(|p| {
                (p.is_absolute() || crate::workspace::drive_url(p)) && seen.insert(p.clone())
            })
            .take(LIMIT)
            .collect();
        Self { path, entries }
    }

    pub(super) fn paths(&self) -> &[PathBuf] {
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
        if path.to_str().is_none() || self.entries.first() == Some(&path) {
            return;
        }
        self.entries.retain(|p| p != &path);
        self.entries.insert(0, path);
        self.entries.truncate(LIMIT);
        self.persist();
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.persist();
    }
}

fn label(path: &Path) -> String {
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
    pub(super) fn recent_menu(&mut self, ui: &mut Ui) {
        let mut open = None;
        let mut clear = false;
        ui.add_enabled_ui(!self.recent.entries.is_empty(), |ui| {
            ui.menu_button("Open Recent", |ui| {
                ui.set_max_width(280.);
                for path in &self.recent.entries {
                    let response = ui
                        .add(egui::Button::new(label(path)).truncate())
                        .on_hover_text(path.to_string_lossy());
                    if response.clicked() {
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
            self.action(Action::Open(path), ui.ctx());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            label(&Path::new("study-notes").join(crate::project::RECORDS)),
            "study-notes"
        );
    }
}
