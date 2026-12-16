use super::*;
use crate::map_font::{self, Embedded, Import, Typeface};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

#[derive(Default)]
pub(super) struct Fonts {
    pub(super) open: bool,
    key: Option<(PathBuf, String)>,
    load: Option<Receiver<document::Result<Embedded>>>,
    import: Option<Receiver<document::Result<Option<Import>>>>,
    pub(super) current: Option<Typeface>,
}

fn background<T: Send + 'static>(
    ctx: &egui::Context,
    job: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let ctx = ctx.clone();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        if let Ok(result) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)) {
            let _ = tx.send(result);
        }
        drop(tx);
        ctx.request_repaint();
    });
    rx
}
fn ready<T>(task: &mut Option<Receiver<document::Result<T>>>) -> Option<document::Result<T>> {
    let result = match task.as_ref()?.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Disconnected) => Err("Could not process the font".into()),
        Err(TryRecvError::Empty) => return None,
    };
    *task = None;
    Some(result)
}

impl BigThoughts {
    pub(super) fn map_layout(&self, focus: usize) -> Layout {
        Layout::with_measurements(
            &self.work.doc,
            focus,
            None,
            None,
            self.fonts.current.as_ref(),
            None,
            Some(&|kind, source| self.drawings.size_hint(kind, source)),
        )
    }
    fn font_key(&self) -> Option<(PathBuf, String)> {
        Some((
            self.work.path.clone(),
            map_font::reference(&self.work)?.to_owned(),
        ))
    }
    fn activate_font(&mut self, ctx: &egui::Context, face: Option<Typeface>) {
        ctx.set_fonts(
            face.as_ref()
                .map_or_else(map_font::base_definitions, Typeface::definitions),
        );
        self.fonts.current = face;
        self.layout_cache = None;
        self.scene_cache = None;
        ctx.request_repaint();
    }
    pub(super) fn poll_font(&mut self, ctx: &egui::Context) {
        let next = self.font_key();
        if self.fonts.key != next {
            self.fonts.key = next.clone();
            self.fonts.load =
                next.map(|(path, file)| background(ctx, move || Embedded::load(&path, &file)));
            if self.fonts.current.is_some() {
                self.activate_font(ctx, None);
            }
        }
        if let Some(result) = ready(&mut self.fonts.load) {
            // An unavailable embedded font must not prevent the map from opening.
            if let Ok(font) = result {
                self.activate_font(ctx, Some(font.face));
            }
        }
        if let Some(result) = ready(&mut self.fonts.import) {
            let result = result.and_then(|import| {
                import
                    .map(|font| Ok((font.store(&self.work.path)?, font.embedded.face)))
                    .transpose()
            });
            match result {
                Ok(Some((entry, face))) => {
                    self.snapshot();
                    self.work.doc.style.insert(map_font::KEY.into(), entry);
                    self.fonts.key = self.font_key();
                    self.fonts.load = None;
                    self.activate_font(ctx, Some(face));
                    self.fonts.open = false;
                }
                Ok(None) => {}
                Err(e) => {
                    self.fonts.open = false;
                    self.notice = Some(e);
                }
            }
        }
    }
    pub(super) fn cancel_font_dialog(&mut self) {
        self.fonts.open = false;
        self.fonts.import = None;
    }
    pub(super) fn map_font_id(&self, ctx: &egui::Context) -> egui::FontFamily {
        let family = Typeface::egui_family();
        if self.fonts.current.is_some()
            && ctx.fonts(|f| f.definitions().families.contains_key(&family))
        {
            family
        } else {
            egui::FontFamily::Proportional
        }
    }
    #[cfg(target_os = "android")]
    pub(super) fn import_android_font(
        &mut self,
        ctx: &egui::Context,
        file: PathBuf,
        dir: tempfile::TempDir,
    ) {
        self.fonts.import = Some(background(ctx, move || {
            let result = Import::file(&file).map(Some);
            drop(dir);
            result
        }));
    }
    pub(super) fn font_dialog(&mut self, ctx: &egui::Context) {
        let mut preset = None;
        let mut default = false;
        let mut import = false;
        let mut close = false;
        let busy = self.fonts.import.is_some();
        let name = map_font::name(&self.work);
        let dialog = egui::Modal::new(egui::Id::unique("map-font")).show(ctx, |ui| {
            ui.heading("Map font");
            if busy {
                ui.spinner();
                return;
            }
            egui::ScrollArea::vertical()
                .max_height(300.)
                .show(ui, |ui| {
                    default = ui
                        .selectable_label(name == map_font::DEFAULT, map_font::DEFAULT)
                        .clicked();
                    for font in map_font::PRESETS {
                        if ui.selectable_label(name == font.name, font.name).clicked() {
                            preset = Some(font);
                        }
                    }
                });
            ui.separator();
            modal_actions(ui, |ui| {
                import = ui.button("Import font…").clicked();
                close = ui.button("Cancel").clicked();
            });
        });
        if busy {
            return;
        }
        if let Some(preset) = preset {
            self.fonts.import = Some(background(ctx, move || Import::preset(preset).map(Some)));
        } else if import {
            #[cfg(not(target_os = "android"))]
            if let Some(file) = self
                .picker
                .dialog("Import font")
                .add_filter("Fonts", &["ttf", "otf", "woff2"])
                .pick_file()
            {
                self.fonts.import = Some(background(ctx, move || Import::file(&file).map(Some)));
            }
            #[cfg(target_os = "android")]
            self.request_document(8);
            #[cfg(target_os = "android")]
            if self.notice.is_some() {
                self.fonts.open = false;
            }
        } else if default {
            if self.work.doc.style.contains_key(map_font::KEY) {
                self.snapshot();
                self.work.doc.style.remove(map_font::KEY);
                self.fonts.key = None;
                self.fonts.load = None;
                self.activate_font(ctx, None);
            }
            self.fonts.open = false;
        } else if close || dialog.should_close() {
            self.fonts.open = false;
        }
    }
}
