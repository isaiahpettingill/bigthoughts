use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Source {
    Local(PathBuf),
    Drive {
        account: String,
        id: String,
        name: String,
    },
    #[cfg(target_os = "android")]
    Document {
        uri: String,
        name: String,
    },
}
impl Source {
    pub(super) fn matches_drive(&self, a: &str, f: &str) -> bool {
        matches!(self, Self::Drive { account, id, .. } if account == a && id == f)
    }
    fn same(&self, other: &Self) -> bool {
        match self {
            Self::Local(path) => matches!(other, Self::Local(p) if p == path),
            Self::Drive { account, id, .. } => other.matches_drive(account, id),
            #[cfg(target_os = "android")]
            Self::Document { uri, .. } => {
                matches!(other, Self::Document { uri: u, .. } if u == uri)
            }
        }
    }
    fn valid(&self) -> bool {
        match self {
            Self::Local(p) => {
                !cfg!(target_os = "android")
                    && (p.is_absolute() || crate::workspace::drive_url(p))
                    && p.to_str().is_some()
            }
            Self::Drive { account, id, .. } => !account.is_empty() && !id.is_empty(),
            #[cfg(target_os = "android")]
            Self::Document { uri, .. } => uri.starts_with("content://"),
        }
    }
    pub(super) fn label(&self) -> String {
        match self {
            Self::Local(p) => path_label(p),
            Self::Drive { name, .. } => name.clone(),
            #[cfg(target_os = "android")]
            Self::Document { name, .. } => name.clone(),
        }
    }
    pub(super) fn saved(w: &Workspace, previous: Option<&Self>) -> Option<Self> {
        if let Some(b) = &w.drive {
            return Some(Self::Drive {
                account: b.account.clone(),
                id: b.file.id.clone(),
                name: b.file.name.clone(),
            });
        }
        if cfg!(target_os = "android") {
            return previous.cloned();
        }
        (!w.unsaved).then(|| Self::Local(w.reopen_path().to_owned()))
    }
}
#[derive(Default, Serialize, Deserialize)]
struct Session {
    maps: Vec<Source>,
    active: Option<usize>,
}
impl Session {
    fn read(data: &[u8]) -> Self {
        serde_json::from_slice(data)
            .or_else(|_| {
                serde_json::from_slice::<Vec<Option<PathBuf>>>(data).map(|paths| Self {
                    maps: paths.into_iter().flatten().map(Source::Local).collect(),
                    active: None,
                })
            })
            .unwrap_or_default()
    }
    fn push(&mut self, source: Source, active: bool) {
        if self.maps.len() < TAB_LIMIT
            && source.valid()
            && !self.maps.iter().any(|s| s.same(&source))
        {
            if active {
                self.active = Some(self.maps.len());
            }
            self.maps.push(source);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_blank_tabs_are_not_documents() {
        let old = Session::read(br#"[null,"local.bts",null,null]"#);
        assert_eq!(old.maps.len(), 1);
        assert_eq!(old.maps[0].label(), "local.bts");
    }
    #[test]
    fn drive_tab_identity_and_active_position_survive_restart() {
        let cloud = |account: &str, name: &str| Source::Drive {
            account: account.into(),
            id: "file".into(),
            name: name.into(),
        };
        let mut session = Session::default();
        session.push(cloud("one", "A.bts"), false);
        session.push(cloud("one", "Renamed.bts"), false);
        session.push(cloud("two", "A.bts"), true);
        let restored = Session::read(&serde_json::to_vec(&session).unwrap());
        assert_eq!(restored.maps.len(), 2);
        assert_eq!(restored.active, Some(1));
        assert!(restored.maps[1].matches_drive("two", "file"));
    }
}
impl Tabs {
    pub(in crate::app) fn new(placeholder: Workspace, primary: bool) -> Self {
        let session = primary.then(|| media::cache_dir().join("open-maps.json"));
        let saved = session
            .as_deref()
            .and_then(|path| media::read_file(path, 256 * 1024).ok())
            .map(|data| Session::read(&data))
            .unwrap_or_default();
        let mut clean = Session::default();
        for (i, source) in saved.maps.into_iter().enumerate() {
            clean.push(source, saved.active == Some(i));
        }
        let restore = clean
            .active
            .or_else(|| (!clean.maps.is_empty()).then_some(0));
        let tabs = clean
            .maps
            .into_iter()
            .map(|s| Tab {
                state: State::Dormant,
                source: Some(s),
            })
            .collect();
        Self {
            tabs,
            active: None,
            drawer: false,
            placeholder,
            session,
            restore,
        }
    }
    pub(super) fn persist(&self, work: &Workspace) {
        let Some(path) = &self.session else { return };
        let mut saved = Session::default();
        for (i, tab) in self.tabs.iter().enumerate() {
            let source = match &tab.state {
                State::Active => Source::saved(work, tab.source.as_ref()),
                State::Ready(p) => Source::saved(&p.work, tab.source.as_ref()),
                _ => tab.source.clone(),
            };
            if let Some(s) = source {
                saved.push(s, self.active.or(self.restore) == Some(i));
            }
        }
        if let Ok(data) = serde_json::to_string(&saved) {
            let _ = std::fs::create_dir_all(path.parent().unwrap())
                .and_then(|_| document::save(path, &data));
        }
    }
}
