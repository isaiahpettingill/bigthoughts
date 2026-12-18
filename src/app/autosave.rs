use super::*;
use std::{sync::mpsc, time::Instant};

const IDLE: Duration = Duration::from_secs(2);

pub(super) struct Autosave {
    enabled: bool,
    blocked: bool,
    last_edit: Instant,
    revision: u64,
    saving: Option<(u64, mpsc::Receiver<Result<Workspace, String>>)>,
    pub(super) queued_save: Option<bool>,
}

fn preference() -> PathBuf {
    media::cache_dir().join("auto-save.json")
}

impl Autosave {
    pub(super) fn load() -> Self {
        let enabled = media::read_file(&preference(), 32)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<bool>(&bytes).ok())
            .unwrap_or(false);
        Self {
            enabled,
            blocked: false,
            last_edit: Instant::now(),
            revision: 0,
            saving: None,
            queued_save: None,
        }
    }

    pub(super) fn edited(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.last_edit = Instant::now();
    }

    pub(super) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.rearm();
    }
    pub(super) fn rearm(&mut self) {
        self.blocked = false;
        self.edited();
    }

    pub(super) fn busy(&self) -> bool {
        self.saving.is_some()
    }

    fn delay(&self, work: &Workspace, leaving: bool) -> Option<Duration> {
        (self.enabled
            && !self.blocked
            && !self.busy()
            && work.dirty
            && !work.unsaved
            && work.drive.is_none())
        .then(|| {
            if leaving {
                Duration::ZERO
            } else {
                IDLE.saturating_sub(self.last_edit.elapsed())
            }
        })
    }

    fn start(&mut self, mut saved: Workspace, ctx: egui::Context) {
        let (tx, rx) = mpsc::channel();
        self.saving = Some((self.revision, rx));
        std::thread::spawn(move || {
            let result = saved.save().map(|()| saved);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, work: &mut Workspace) -> Option<Result<(), String>> {
        let (revision, rx) = self.saving.as_ref()?;
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("Save worker stopped".into()),
        };
        let unchanged = self.revision == *revision;
        self.saving = None;
        Some(
            result
                .map(|saved| work.accept_autosave(&saved, unchanged))
                .inspect_err(|_| {
                    // Do not retry a conflict or write error until an explicit save or toggle.
                    self.blocked = true;
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled() -> Autosave {
        Autosave {
            enabled: true,
            blocked: false,
            last_edit: Instant::now(),
            revision: 0,
            saving: None,
            queued_save: None,
        }
    }

    fn finish(auto: &mut Autosave, work: &mut Workspace) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(result) = auto.poll(work) {
                return result;
            }
            assert!(Instant::now() < deadline, "save worker did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn requires_destination_and_preserves_edits_during_a_save() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("map.bts");
        let mut work = Workspace::fresh(Document::new()).unwrap();
        let mut auto = enabled();
        work.dirty = true;
        assert!(auto.delay(&work, true).is_none());
        work.save_as(&dest).unwrap();
        work.doc.topics[0].title = "First".into();
        work.dirty = true;
        auto.edited();
        assert!(auto.delay(&work, false).unwrap() > Duration::ZERO);
        assert_eq!(auto.delay(&work, true), Some(Duration::ZERO));
        auto.start(work.clone(), egui::Context::default());
        work.doc.topics[0].title = "Second".into();
        auto.edited();
        finish(&mut auto, &mut work).unwrap();
        assert!(work.dirty);
        assert_eq!(Workspace::open(&dest).unwrap().doc.topics[0].title, "First");
        auto.start(work.clone(), egui::Context::default());
        finish(&mut auto, &mut work).unwrap();
        assert!(!work.dirty);
        assert_eq!(
            Workspace::open(&dest).unwrap().doc.topics[0].title,
            "Second"
        );
    }

    #[test]
    fn external_changes_suspend_auto_save_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("map.bts");
        let mut work = Workspace::fresh(Document::new()).unwrap();
        work.save_as(&dest).unwrap();
        work.dirty = true;
        std::fs::write(&dest, b"external edit").unwrap();
        let mut auto = enabled();
        auto.start(work.clone(), egui::Context::default());
        assert!(finish(&mut auto, &mut work).is_err());
        assert!(work.dirty && auto.delay(&work, true).is_none());
        assert_eq!(std::fs::read(&dest).unwrap(), b"external edit");
    }
}

impl BigThoughts {
    pub(super) fn autosave_menu(&mut self, ui: &mut Ui) {
        let mut enabled = self.autosave.enabled;
        if ui.checkbox(&mut enabled, "Auto-save").changed() {
            let path = preference();
            match std::fs::create_dir_all(path.parent().unwrap())
                .and_then(|_| document::save(&path, if enabled { "true" } else { "false" }))
            {
                Ok(()) => {
                    self.autosave.set_enabled(enabled);
                    self.set_parked_autosave(enabled);
                }
                Err(e) => self.notice = Some(e.to_string()),
            }
        }
    }

    pub(super) fn maybe_autosave(&mut self, ctx: &egui::Context) {
        if self.sync.busy()
            || self.draft.is_some()
            || self.writer.is_some()
            || self.tools.open.is_some()
            || self.drag.is_some()
            || self.resize.is_some()
            || ctx.input(|i| i.pointer.any_down())
            || self.notice.is_some()
        {
            return;
        }
        match self.autosave.delay(&self.work, self.pending.is_some()) {
            Some(delay) if delay.is_zero() => {
                self.store_view();
                self.autosave.start(self.work.clone(), ctx.clone());
            }
            Some(delay) => ctx.request_repaint_after(delay),
            None => {}
        }
    }

    pub(super) fn poll_autosave(&mut self, ctx: &egui::Context) {
        let Some(result) = self.autosave.poll(&mut self.work) else {
            return;
        };
        if let Err(e) = result {
            self.notice = Some(format!("Auto-save: {e}"));
        }
        if let Some(as_new) = self.autosave.queued_save.take() {
            self.save(as_new);
        }
        if self.notice.is_none()
            && !self.work.dirty
            && !self.work.unsaved
            && self.draft.is_none()
            && let Some(action) = self.pending.take()
        {
            self.action(action, ctx);
        }
    }
}
