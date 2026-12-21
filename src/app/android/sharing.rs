use super::*;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Default)]
pub(in crate::app) struct Share {
    pending: Option<Incoming>,
    placing: bool,
    importing: Option<Import>,
    clipboard: Option<(String, Destination)>,
    next: Option<std::time::Instant>,
}
#[derive(PartialEq)]
struct Destination(PathBuf, String, String);
struct Import {
    target: Destination,
    clipboard: bool,
    rx: Receiver<Result<Document, String>>,
}
impl Share {
    pub(in crate::app) fn placing(&self) -> bool {
        self.placing
    }
}
#[derive(serde::Deserialize)]
struct Incoming {
    text: String,
    files: Vec<(String, PathBuf)>,
    token: Option<String>,
}
impl Drop for Incoming {
    fn drop(&mut self) {
        for (_, p) in &self.files {
            let _ = std::fs::remove_file(p);
        }
    }
}
impl Incoming {
    fn import(&self, path: &Path) -> Result<Document, String> {
        let mut doc = Document::default();
        let text = self.text.trim();
        let url = text
            .split_whitespace()
            .find(|s| s.starts_with("https://") || s.starts_with("http://"));
        for i in 0..self.files.len().max(1) {
            doc.insert(i, 0, if i == 0 { &self.text } else { "" });
            if i == 0
                && let Some(link) = url
            {
                doc.topics[i].fields.insert("link".into(), json!(link));
            }
            if let Some((name, file)) = self.files.get(i) {
                let mut bytes = media::read_file(file, media::MAX_FILE)?;
                let ext = Path::new(name)
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let graphic = match ext.as_str() {
                    "svg" => match media::clipboard_svg(&bytes) {
                        Ok(svg) => {
                            bytes = svg;
                            true
                        }
                        Err(_) => false,
                    },
                    "png" | "gif" | "webp" | "jpg" | "jpeg" => images::validate_clipboard_image(
                        &bytes,
                        if ext == "jpeg" { "jpg" } else { &ext },
                    )
                    .is_ok(),
                    _ => false,
                };
                let rel = media::copy_into(path, name, &bytes)?;
                if graphic {
                    doc.topics[i].fields.insert("graphic".into(), json!(rel));
                } else {
                    if doc.topics[i].title.is_empty() {
                        doc.topics[i].title = name.clone();
                    }
                    doc.attach(i, rel);
                }
            }
        }
        Ok(doc)
    }
}
#[cfg(test)]
#[test]
fn share_import() {
    let dir = crate::project::scratch().unwrap();
    let path = dir.path().join("map.records");
    let audio = dir.path().join("audio");
    let img = dir.path().join("image");
    std::fs::write(&audio, b"attachment").unwrap();
    std::fs::write(
        &img,
        images::clipboard_png(&egui::ColorImage::filled([3, 2], Color32::WHITE)).unwrap(),
    )
    .unwrap();
    let data = Incoming {
        text: "https://example.org/map".into(),
        files: vec![
            ("picture.png".into(), img.clone()),
            ("Voice.OPUS".into(), audio.clone()),
        ],
        token: None,
    };
    let d = data.import(&path).unwrap();
    assert_eq!(d.topics[0].string("link"), Some("https://example.org/map"));
    assert!(document::resolve_media(&path, d.topics[0].string("graphic").unwrap()).is_ok());
    assert_eq!(media::player_height(&d.topics[1]), 48.);
    drop(data);
    assert!(!audio.exists() && !img.exists());
}
impl BigThoughts {
    fn destination_id(&self) -> Destination {
        Destination(
            self.work.path.clone(),
            self.work.pages.id().into(),
            self.work.doc.topics[self.selected].id().into(),
        )
    }
    fn read_clipboard(&mut self) -> Result<String, String> {
        let token = format!("{:016x}", getrandom::u64().map_err(|e| e.to_string())?);
        let result = self.exchange(&json!({"paste":token}).to_string())?;
        if result.is_empty() && self.tabs.editing() {
            self.share.clipboard = Some((token, self.destination_id()));
        }
        Ok(result)
    }
    pub(in crate::app) fn mobile_clipboard(
        &mut self,
        ctx: &egui::Context,
        raw: &mut egui::RawInput,
    ) {
        let cmd = ctx.data_mut(|d| {
            let cmd = d.get_temp::<touch::selection::Command>(egui::Id::NULL);
            d.remove::<touch::selection::Command>(egui::Id::NULL);
            cmd
        });
        let Some(touch::selection::Command(id, action, text)) = cmd else {
            return;
        };
        if !ctx.memory(|m| m.has_focus(id)) {
            return;
        }
        let result = if action == "Paste" {
            self.read_clipboard()
        } else {
            self.exchange(&json!({"copy":text}).to_string())
        };
        match result {
            Ok(s) if action == "Paste" && !s.is_empty() => raw.events.push(egui::Event::Paste(s)),
            Ok(_) if action == "Cut" => raw.events.push(egui::Event::Cut),
            Err(e) => self.notice = Some(e),
            _ => {}
        }
    }
    pub(in crate::app) fn mobile_paste(&mut self, ctx: &egui::Context, i: usize) {
        match self.read_clipboard() {
            Ok(text) if !text.is_empty() => {
                self.select(i);
                if media::svg_markup(&text) {
                    self.paste_image_data(ctx, text.as_bytes(), "svg", None);
                } else if self.selected_cell() || self.work.doc.topics[i].title.is_empty() {
                    self.paste_cell(&text);
                } else {
                    self.paste_branches(&text, Placement::Child);
                }
            }
            Err(e) => self.notice = Some(e),
            _ => {}
        }
    }
    pub(in crate::app) fn copy_mobile(&mut self, i: usize) {
        self.commit();
        self.copy_mobile_text(&self.work.doc.topics[i].title.clone());
    }
    pub(in crate::app) fn copy_mobile_text(&mut self, text: &str) {
        if let Err(e) = self.exchange(&json!({"copy":text}).to_string()) {
            self.notice = Some(e);
        }
    }
    pub(in crate::app) fn share_topic(&mut self, i: usize, branch: bool) {
        self.commit();
        let doc = &self.work.doc;
        let end = if branch { doc.branch_end(i) } else { i + 1 };
        let mut forest = Document::default();
        let mut files = vec![];
        for t in &doc.topics[i..end] {
            let mut row = t.clone();
            row.depth -= doc.topics[i].depth;
            if let Some(url) = t
                .string("link")
                .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
                && !row.title.contains(url)
            {
                row.title.push('\n');
                row.title.push_str(url);
            }
            if let Some(note) = doc.notes.iter().find(|n| n.id == t.id()) {
                row.title.push('\n');
                row.title.push_str(note.body.trim_end());
            }
            forest.topics.push(row);
            for rel in t.string("graphic").into_iter().chain(t.attachments()) {
                if let Ok(p) = document::resolve_media(&self.work.path, rel)
                    && !files.contains(&p)
                {
                    files.push(p);
                }
            }
        }
        let text = branches::tree_text(&forest);
        if text.len() > 256 * 1024 || files.len() > 32 {
            self.notice = Some("Branch exceeds the Android share limit".into());
            return;
        }
        if let Err(e) = self.exchange(&json!({"send":text,"files":files}).to_string()) {
            self.notice = Some(e);
        }
    }
    pub(in crate::app) fn poll_share(&mut self, ctx: &egui::Context) -> bool {
        if let Some(import) = &self.share.importing {
            let result = match import.rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Disconnected) => Err("Import interrupted".into()),
                Err(TryRecvError::Empty) => {
                    egui::Modal::new(egui::Id::unique("importing")).show(ctx, |ui| {
                        ui.spinner();
                    });
                    ctx.request_repaint_after(Duration::from_millis(40));
                    return true;
                }
            };
            let import = self.share.importing.take().unwrap();
            match result {
                Ok(_) if !self.tabs.editing() || self.destination_id() != import.target => {
                    self.notice = Some("Share destination changed".into())
                }
                Ok(doc) if import.clipboard => {
                    self.snapshot();
                    let i = self.selected;
                    if let Some(path) = doc.topics[0].string("graphic") {
                        self.work.doc.topics[i]
                            .fields
                            .insert("graphic".into(), json!(path));
                    }
                    for file in doc.topics[0].attachments() {
                        self.work.doc.attach(i, file.to_owned());
                    }
                    self.reveal = true;
                }
                Ok(forest) => self.paste_forest(forest, Placement::Child),
                Err(e) => self.notice = Some(e),
            }
        }
        if self.share.placing && self.tabs.editing() {
            return false;
        }
        self.share.placing = false;
        if self.pending.is_some()
            || self.notice.is_some()
            || self.drive.open
            || self.viewer.is_some()
            || self.editing_table()
            || self.overlay.is_some()
            || self.preferences.open
            || self.tools.open.is_some()
            || self.keys.open
            || self.show.is_some()
        {
            return false;
        }
        if self.share.pending.is_none() {
            let interval = Duration::from_millis(400);
            ctx.request_repaint_after(interval);
            if self.share.next.is_some_and(|at| at.elapsed() < interval) {
                return false;
            }
            self.share.next = Some(std::time::Instant::now());
            let Ok(s) = self.exchange("") else {
                return false;
            };
            if s.is_empty() {
                return false;
            }
            match serde_json::from_str(&s) {
                Ok(incoming) => self.share.pending = Some(incoming),
                Err(_) => {
                    self.notice = Some(
                        serde_json::from_str::<Value>(&s)
                            .ok()
                            .and_then(|v| v["error"].as_str().map(str::to_owned))
                            .unwrap_or_else(|| "Invalid share".into()),
                    );
                    return false;
                }
            }
            self.finish_writer();
            self.commit();
            self.touch_menu = None;
            self.taps = None;
            self.jump_source = None;
            self.link_from = None;
            if self.tabs.editing()
                && let Some(token) = self.share.pending.as_ref().and_then(|p| p.token.as_ref())
                && self.share.clipboard.as_ref() == Some(&(token.clone(), self.destination_id()))
            {
                self.share.clipboard = None;
                self.import_share(true);
                ctx.request_repaint();
                return true;
            }
        }
        let maps = self.share_maps();
        let modal = egui::Modal::new(egui::Id::unique("share destination")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.).clamp(200., 390.));
            ui.spacing_mut().interact_size.y = 48.;
            ui.heading("Add to map");
            egui::ScrollArea::vertical()
                .max_height(ctx.content_rect().height() * 0.5)
                .show(ui, |ui| {
                    ui.vertical_centered_justified(|ui| {
                        for (i, name) in maps {
                            if ui.add(egui::Button::new(name).truncate()).clicked() {
                                self.select_tab(i, ctx);
                                self.share.placing = true;
                            }
                        }
                    });
                });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("New map").clicked() {
                    self.new_map(ctx);
                    self.share.placing = self.tabs.editing() && self.notice.is_none();
                }
                if ui.button("Cancel").clicked() {
                    ui.close();
                }
            });
        });
        if modal.should_close() {
            self.share = Share::default();
        }
        if self.share.placing {
            self.tabs.drawer = false;
            self.collection.leave_fullscreen();
            self.dock = None;
            self.outline_active = false;
        }
        true
    }
    pub(in crate::app) fn share_buttons(&mut self, ui: &mut Ui) {
        if ui.button("Cancel").clicked() {
            self.share = Share::default();
            return;
        }
        if ui.button("Maps").clicked() {
            self.share.placing = false;
            return;
        }
        if ui.button("Add here").clicked() {
            self.import_share(false);
            ui.ctx().request_repaint();
        }
    }
    fn import_share(&mut self, clipboard: bool) {
        if let Some(incoming) = self.share.pending.take() {
            self.commit();
            let path = self.work.path.clone();
            let (tx, rx) = mpsc::channel();
            self.share.placing = false;
            self.share.importing = Some(Import {
                target: self.destination_id(),
                clipboard,
                rx,
            });
            std::thread::spawn(move || {
                let _ = tx.send(incoming.import(&path));
            });
        }
    }
}
