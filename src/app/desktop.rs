use super::*;
use crate::{export, git, picker};
use std::sync::mpsc;
#[derive(Default)]
pub(super) struct SyncUi {
    job: Option<(mpsc::Receiver<Result<git::State, String>>, bool)>,
    review: Option<git::Review>,
    pub status: String,
    remote: Option<String>,
    versions: Option<Vec<(String, String)>>,
    preview: Option<Document>,
}
impl SyncUi {
    pub(super) fn busy(&self) -> bool {
        self.job.is_some() || self.review.is_some()
    }
    fn run(
        &mut self,
        ctx: egui::Context,
        reload: bool,
        job: impl FnOnce() -> Result<git::State, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.job = Some((rx, reload));
        self.status.clear();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }
}
impl BigThoughts {
    pub(super) fn export_as(&mut self, name: &str, ext: &str, root: Option<&[usize]>) {
        self.commit();
        if let Some(mut path) = self
            .picker
            .dialog(&format!("Export {name}"))
            .set_file_name(picker::topic_name(
                &self.work.doc.topics[root.map_or(0, |r| if let [i] = r { *i } else { 0 })].title,
                ext,
            ))
            .add_filter(name, &[ext])
            .save_file()
        {
            if path.extension().is_none() {
                path.set_extension(ext);
                if path.exists() {
                    self.notice = Some("Select the existing file to replace it".into());
                    return;
                }
            }
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
            {
                self.notice = Some(format!("Expected .{ext}"));
                return;
            }
            if let Err(e) = export::save(&self.work, &path, ext, root) {
                self.notice = Some(e);
            }
        }
    }
    pub(super) fn git_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Git maps", |ui| {
            if ui
                .add_enabled(!self.autosave_busy(), egui::Button::new("Create Git map…"))
                .clicked()
            {
                ui.close();
                self.commit();
                if let Some(dir) = self
                    .picker
                    .dialog("New Git map · empty folder")
                    .pick_folder()
                {
                    self.store_view();
                    match git::init(&dir).and_then(|_| {
                        self.work.create_git_map(&dir)?;
                        self.recent.remember(self.work.destination());
                        git::commit(&dir)
                    }) {
                        Ok(()) => {
                            self.autosave.rearm();
                            self.sync.status = "Committed".into();
                        }
                        Err(e) => self.notice = Some(e),
                    }
                }
            }
            if ui.button("Open Git map…").clicked() {
                ui.close();
                if let Some(dir) = self.picker.dialog("Open Git map").pick_folder() {
                    self.action(Action::Open(dir.join(crate::project::RECORDS)), ui.ctx());
                }
            }
        });
        let in_repo = self.work.drive.is_none()
            && !self.work.unsaved
            && git::in_worktree(self.work.destination());
        ui.separator();
        for (label, push) in [
            ("Commit document", false),
            ("Commit and push document", true),
        ] {
            if ui
                .add_enabled(
                    in_repo && !self.sync.busy() && !self.autosave_busy(),
                    egui::Button::new(label),
                )
                .clicked()
            {
                ui.close();
                self.finish_writer();
                self.commit();
                if self.work.dirty {
                    self.store_view();
                    if let Err(error) = self.work.save() {
                        self.notice = Some(error);
                        return;
                    }
                    self.autosave.rearm();
                }
                let path = self.work.destination().to_path_buf();
                let include_sidecars = self.work.path == path;
                self.sync.run(ui.ctx().clone(), false, move || {
                    git::commit_document(&path, include_sidecars, push)
                });
            }
        }
        let enabled = self.work.destination().ends_with(crate::project::RECORDS)
            && !self.work.unsaved
            && self
                .work
                .path
                .parent()
                .is_some_and(|p| p.join(".git").is_dir());
        ui.separator();
        ui.add_enabled_ui(enabled, |ui| {
            ui.menu_button("Repository", |ui| {
                if ui.button("Connect origin…").clicked() {
                    ui.close();
                    self.sync.remote = Some(String::new());
                }
                if ui.button("History…").clicked() {
                    ui.close();
                    self.commit();
                    match git::history(self.work.path.parent().unwrap()) {
                        Ok(rows) => {
                            self.sync.versions = Some(rows);
                            self.sync.preview = None;
                        }
                        Err(e) => self.notice = Some(e),
                    }
                }
            });
            if ui
                .add_enabled(
                    !self.autosave_busy() && !self.sync.busy(),
                    egui::Button::new("Commit and sync Git map"),
                )
                .clicked()
            {
                ui.close();
                self.commit();
                self.store_view();
                if let Err(e) = self.work.save() {
                    self.notice = Some(e);
                    return;
                }
                self.autosave.rearm();
                let dir = self.work.path.parent().unwrap().to_path_buf();
                self.sync.run(ui.ctx().clone(), true, move || {
                    git::commit(&dir)?;
                    git::sync(&dir)
                });
            }
        });
    }
    pub(super) fn sync_dialog(&mut self, ctx: &egui::Context) -> bool {
        if let Some(url) = &mut self.sync.remote {
            let mut close = false;
            egui::Modal::new(egui::Id::unique("remote")).show(ctx, |ui| {
                ui.heading("Git origin");
                let field = modal_field(ui, egui::TextEdit::singleline(url).desired_width(335.));
                modal_actions(ui, |ui| {
                    if ui.button("Connect").clicked()
                        || (field.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter)))
                    {
                        close = true;
                        if let Err(e) = git::connect(self.work.path.parent().unwrap(), url) {
                            self.notice = Some(e);
                        }
                    }
                    close |= ui.button("Cancel").clicked();
                });
            });
            if close {
                self.sync.remote = None;
            }
            return true;
        }
        if let Some(versions) = &self.sync.versions {
            let (mut close, mut restore, mut single) = (false, false, false);
            egui::Modal::new(egui::Id::unique("history")).show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 40.).clamp(260., 640.));
                ui.heading("Map history");
                egui::ScrollArea::vertical()
                    .id_salt("revisions")
                    .max_height(160.)
                    .show(ui, |ui| {
                        for (rev, label) in versions {
                            if ui.button(label).clicked() {
                                match git::revision(self.work.path.parent().unwrap(), rev) {
                                    Ok(doc) => self.sync.preview = Some(doc),
                                    Err(e) => {
                                        close = true;
                                        self.notice = Some(e);
                                    }
                                }
                            }
                        }
                    });
                ui.separator();
                if let Some(old) = &self.sync.preview {
                    let current = &self.work.doc;
                    let id = current.topics[self.selected].id();
                    let before = old.topics.iter().find(|t| t.id() == id);
                    egui::ScrollArea::vertical()
                        .id_salt("changes")
                        .max_height(ctx.content_rect().height() * 0.35)
                        .show(ui, |ui| {
                            let mut now: std::collections::BTreeMap<_, _> =
                                current.topics.iter().map(|t| (t.id(), t)).collect();
                            let mut change =
                                |ui: &mut Ui, icon: &str, before: Option<&str>, after: &str| {
                                    ui.horizontal_wrapped(|ui| {
                                        if let Some(text) = before {
                                            ui.label(text);
                                        }
                                        let (rect, _) = ui
                                            .allocate_exact_size(Vec2::splat(16.), Sense::hover());
                                        paint_icon(
                                            &mut self.icons,
                                            ui.painter(),
                                            icon,
                                            rect,
                                            ui.visuals().text_color(),
                                        );
                                        ui.label(after);
                                    });
                                };
                            for t in &old.topics {
                                match now.remove(t.id()) {
                                    Some(n) if n == t => {}
                                    Some(n) => {
                                        change(ui, "arrow-right", Some(&t.title), &n.title);
                                    }
                                    None => {
                                        change(ui, "minus", None, &t.title);
                                    }
                                }
                            }
                            for n in now.values() {
                                change(ui, "plus", None, &n.title);
                            }
                            if current.notes != old.notes {
                                ui.label("Notes changed");
                            }
                            if current.style != old.style {
                                ui.label("Style changed");
                            }
                            if current.links != old.links {
                                ui.label("Relationships changed");
                            }
                        });
                    modal_actions(ui, |ui| {
                        restore = ui.button("Restore map").clicked();
                        single = ui
                            .add_enabled(
                                before.is_some(),
                                egui::Button::new("Restore selected topic"),
                            )
                            .clicked();
                    });
                }
                close |= modal_actions(ui, |ui| ui.button("Close").clicked());
            });
            if (restore || single)
                && let Some(old) = self.sync.preview.take()
            {
                self.snapshot();
                if restore {
                    self.work.doc = old;
                    self.restore_view(ctx);
                    self.link_from = None;
                } else {
                    let t = &mut self.work.doc.topics[self.selected];
                    let id = t.id().to_owned();
                    if let Some(previous) = old.topics.iter().find(|n| n.id() == id) {
                        let depth = t.depth;
                        *t = previous.clone();
                        t.depth = depth;
                        self.work.doc.notes.retain(|n| n.id != id);
                        self.work
                            .doc
                            .notes
                            .extend(old.notes.into_iter().filter(|n| n.id == id));
                    }
                }
                close = true;
            }
            if close {
                self.sync.versions = None;
                self.sync.preview = None;
            }
            return true;
        }
        if let Some((rx, reload)) = &self.sync.job {
            let reload = *reload;
            match rx.try_recv() {
                Ok(result) => {
                    self.sync.job = None;
                    match result {
                        Ok(git::State::Review(r)) => self.sync.review = Some(r),
                        Ok(git::State::Done(s)) => {
                            self.sync.status = s;
                            if reload {
                                self.reload_git(ctx);
                            }
                        }
                        Err(e) => {
                            if reload {
                                self.reload_git(ctx);
                            }
                            self.notice = Some(e);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.sync.job = None;
                    self.notice = Some("Git task stopped".into());
                }
                Err(mpsc::TryRecvError::Empty) => {
                    egui::Modal::new(egui::Id::unique("git-progress")).show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Git");
                        });
                    });
                    return true;
                }
            }
        }
        if let Some(review) = &mut self.sync.review {
            let (mut cancel, mut apply) = (false, false);
            egui::Modal::new(egui::Id::unique("git-review")).show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 50.).clamp(260., 650.));
                ui.heading("Resolve changes");
                if review.rescued > 0 {
                    ui.label(format!("Reattached topics: {}", review.rescued));
                }
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.6)
                    .show(ui, |ui| {
                        for (c, pick) in review.conflicts.iter().zip(&mut review.choices) {
                            ui.separator();
                            ui.strong(&c.path);
                            ui.weak(format!("Base: {}", c.base));
                            ui.columns(2, |cols| {
                                for (i, (label, value)) in
                                    [("Local", &c.local), ("Remote", &c.remote)]
                                        .into_iter()
                                        .enumerate()
                                {
                                    cols[i].radio_value(pick, Some(i == 1), label);
                                    cols[i].label(value);
                                }
                            });
                        }
                    });
                ui.separator();
                modal_actions(ui, |ui| {
                    apply = ui
                        .add_enabled(
                            review.choices.iter().all(Option::is_some),
                            egui::Button::new("Merge and sync"),
                        )
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
            if cancel {
                self.sync.review = None;
            }
            if apply {
                let review = self.sync.review.take().unwrap();
                self.sync
                    .run(ctx.clone(), true, move || git::finish(review));
            }
            return true;
        }
        false
    }
    fn reload_git(&mut self, ctx: &egui::Context) {
        match Workspace::open(&self.work.path) {
            Ok(w) if w.doc == self.work.doc => {
                self.work = w;
                self.graphics.clear();
            }
            Ok(_) => self.execute(Action::Open(self.work.path.clone()), ctx),
            Err(e) => self.notice = Some(e),
        }
    }
}
