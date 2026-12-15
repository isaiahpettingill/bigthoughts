use super::*;

pub(super) type History = (Vec<(Document, usize, usize)>, Vec<(Document, usize, usize)>);

impl BigThoughts {
    pub(super) fn new_page(&mut self, ctx: &egui::Context) {
        self.finish_writer();
        self.commit();
        let mut doc = Document::new();
        for key in [
            "canvas",
            "palette",
            "levels",
            "connectors",
            crate::map_font::KEY,
        ] {
            if let Some(value) = self.work.doc.style.get(key) {
                doc.style.insert(key.into(), value.clone());
            }
        }
        match self.work.pages.add(doc) {
            Ok(i) => {
                self.mark_dirty();
                self.turn_page(i, ctx);
            }
            Err(error) => self.notice = Some(error),
        }
    }
    pub(super) fn turn_page(&mut self, to: usize, ctx: &egui::Context) {
        if to >= self.work.pages.items.len() || to == self.work.pages.active {
            return;
        }
        self.finish_writer();
        self.commit();
        self.store_view();
        let from = self.work.pages.id().to_owned();
        if self.work.pages.turn(&mut self.work.doc, to) {
            self.page_history.insert(
                from,
                (
                    std::mem::take(&mut self.undo),
                    std::mem::take(&mut self.redo),
                ),
            );
            (self.undo, self.redo) = self
                .page_history
                .remove(self.work.pages.id())
                .unwrap_or_default();
            self.reset_active_page(ctx);
        }
    }
    pub(super) fn reset_active_page(&mut self, ctx: &egui::Context) {
        self.outline_active = false;
        self.extra.clear();
        self.layout_cache = None;
        self.scene_cache = None;
        self.playing.clear();
        self.drag = None;
        self.resize = None;
        self.link_from = None;
        self.summary = None;
        self.restore_view(ctx);
        ctx.request_repaint();
    }
    pub(super) fn pages_bar(&mut self, ui: &mut Ui) {
        let mut page = None;
        let mut add = false;
        egui::Panel::bottom("map pages")
            .exact_size(31.)
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    add = tool(ui, &mut self.icons, "plus", "New page", false, 24.);
                    egui::ScrollArea::horizontal()
                        .id_salt("page tabs")
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for (i, info) in self.work.pages.items.iter().enumerate() {
                                    let button = ui
                                        .selectable_label(i == self.work.pages.active, &info.name);
                                    if button.clicked() {
                                        page = Some(i);
                                    }
                                    if button.double_clicked() {
                                        self.page_rename = Some((i, info.name.clone()));
                                    }
                                    button.context_menu(|ui| {
                                        if ui.button("Rename page…").clicked() {
                                            self.page_rename = Some((i, info.name.clone()));
                                            ui.close();
                                        }
                                    });
                                }
                            });
                        });
                });
            });
        if add {
            self.new_page(ui.ctx());
        } else if let Some(i) = page {
            self.turn_page(i, ui.ctx());
        }
    }
    pub(super) fn page_rename_dialog(&mut self, ctx: &egui::Context) {
        let Some((i, mut name)) = self.page_rename.take() else {
            return;
        };
        let mut applied = false;
        let mut cancel = false;
        let dialog = egui::Modal::new(egui::Id::unique("rename map page")).show(ctx, |ui| {
            ui.heading("Rename page");
            ui.add(egui::TextEdit::singleline(&mut name).char_limit(80));
            ui.horizontal(|ui| {
                applied = ui
                    .add_enabled(!name.trim().is_empty(), egui::Button::new("Rename"))
                    .clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if applied {
            if let Some(page) = self.work.pages.items.get_mut(i) {
                page.name = name.trim().into();
                self.mark_dirty();
            }
        } else if !cancel && !dialog.should_close() {
            self.page_rename = Some((i, name));
        }
    }
    pub(super) fn start_jump_link(&mut self) {
        self.commit();
        self.link_from = None;
        self.jump_source = Some((
            self.work.pages.id().into(),
            self.work.doc.topics[self.selected].id().into(),
        ));
    }
    pub(super) fn finish_jump_link(&mut self, target: usize) -> bool {
        let Some((page, id)) = self.jump_source.take() else {
            return false;
        };
        let to_page = self.work.pages.id().to_owned();
        let to_id = self.work.doc.topics[target].id().to_owned();
        if (page.as_str(), id.as_str()) == (&to_page, &to_id) {
            return true;
        }
        let Some(index) = self.work.pages.find(&page) else {
            return true;
        };
        if index == self.work.pages.active {
            self.snapshot();
        } else {
            self.mark_dirty();
        }
        let doc = self.work.pages.get_mut(&mut self.work.doc, index).unwrap();
        if let Some(topic) = doc.topics.iter_mut().find(|t| t.id() == id) {
            let v = topic.fields.entry("jumpLinks").or_insert_with(|| json!([]));
            if let Some(links) = v.as_array_mut() {
                let link = json!({"page": to_page,"topic":to_id});
                if links.len() < 16 && !links.contains(&link) {
                    links.push(link);
                }
            }
        }
        true
    }
    pub(super) fn follow_jump_link(&mut self, page: &str, id: &str, ctx: &egui::Context) {
        let jump = self.work.pages.find(page).and_then(|i| {
            self.work
                .pages
                .get(&self.work.doc, i)?
                .topics
                .iter()
                .position(|t| t.id() == id)
                .map(|topic| (i, topic))
        });
        if let Some((i, topic)) = jump {
            self.turn_page(i, ctx);
            self.jump_to(topic);
        } else {
            self.notice = Some("Linked topic not found".into());
        }
    }
}

pub(super) struct Stats {
    pub nodes: usize,
    pub branches: usize,
    pub words: usize,
    pub pages: usize,
    pub size: Option<u64>,
}
impl Stats {
    pub fn scan(work: &Workspace) -> Self {
        let words = |s: &str| {
            s.split(|c: char| !c.is_alphanumeric() && c != '\'')
                .filter(|w| !w.is_empty())
                .count()
        };
        let mut stats = Self {
            nodes: 0,
            branches: 0,
            words: 0,
            pages: work.pages.items.len(),
            size: (!work.unsaved)
                .then(|| std::fs::metadata(work.destination()).ok().map(|m| m.len()))
                .flatten(),
        };
        for doc in work.pages.docs(&work.doc) {
            stats.nodes += doc.topics.len();
            stats.branches += doc.topics.iter().filter(|t| t.depth == 1).count();
            stats.words += doc.topics.iter().map(|t| words(&t.title)).sum::<usize>();
            stats.words += doc.notes.iter().map(|n| words(&n.body)).sum::<usize>();
        }
        stats
    }
    pub fn label(&self) -> String {
        let count = |n, label| format!("{n} {label}{}", if n == 1 { "" } else { "s" });
        let mut values = vec![
            count(self.nodes, "node"),
            if self.branches == 1 {
                "1 branch".into()
            } else {
                format!("{} branches", self.branches)
            },
            count(self.pages, "page"),
            count(self.words, "word"),
        ];
        if let Some(size) = self.size {
            let size = size as f64;
            values.push(if size >= 1_000_000_000. {
                format!("{:.1} GB", size / 1_000_000_000.)
            } else if size >= 1_000_000. {
                format!("{:.1} MB", size / 1_000_000.)
            } else {
                format!("{:.1} KB", size / 1_000.)
            });
        }
        values.join("  ·  ")
    }
}
