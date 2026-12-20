use super::*;
use std::rc::Rc;

// Keep the live document mutable. Only history shares immutable records, so a
// title edit costs one topic and an array of pointers, not another whole page.
pub(super) struct Snapshot {
    topics: Vec<Rc<document::Topic>>,
    links: Vec<Rc<Value>>,
    style: Rc<document::Obj>,
    notes: Vec<Rc<Note>>,
}

fn share<T: PartialEq + Clone>(values: &[T], old: &[Rc<T>]) -> Vec<Rc<T>> {
    values
        .iter()
        .enumerate()
        .map(|(i, value)| {
            // Also match from the end after inserting or deleting a branch.
            let aligned = old.get(i).filter(|v| v.as_ref() == value);
            aligned
                .or_else(|| {
                    let j = old.len().checked_sub(values.len() - i)?;
                    old.get(j).filter(|v| j != i && v.as_ref() == value)
                })
                .cloned()
                .unwrap_or_else(|| Rc::new(value.clone()))
        })
        .collect()
}

impl Snapshot {
    pub(super) fn capture(doc: &Document, previous: Option<&Self>) -> Self {
        Self {
            topics: share(&doc.topics, previous.map_or(&[], |s| s.topics.as_slice())),
            links: share(&doc.links, previous.map_or(&[], |s| s.links.as_slice())),
            notes: share(&doc.notes, previous.map_or(&[], |s| s.notes.as_slice())),
            style: previous
                .filter(|s| *s.style == doc.style)
                .map(|s| s.style.clone())
                .unwrap_or_else(|| Rc::new(doc.style.clone())),
        }
    }
    pub(super) fn restore(self) -> Document {
        Document {
            topics: self.topics.into_iter().map(Rc::unwrap_or_clone).collect(),
            links: self.links.into_iter().map(Rc::unwrap_or_clone).collect(),
            notes: self.notes.into_iter().map(Rc::unwrap_or_clone).collect(),
            style: Rc::unwrap_or_clone(self.style),
        }
    }
}

#[test]
fn history_shares_unchanged_records_across_edits_and_insertions() {
    let mut doc = Document::new();
    doc.insert(1, 1, "Original");
    doc.notes.push(Note {
        id: "note".into(),
        title: "Notes".into(),
        body: "x".repeat(65536),
    });
    let original = doc.clone();
    let first = Snapshot::capture(&doc, None);
    doc.topics[0].title.push('!');
    doc.insert(1, 1, "Inserted");
    let second = Snapshot::capture(&doc, Some(&first));
    assert!(Rc::ptr_eq(&first.notes[0], &second.notes[0]));
    assert!(Rc::ptr_eq(&first.topics[1], &second.topics[2]));
    assert!(!Rc::ptr_eq(&first.topics[0], &second.topics[0]));
    assert_eq!(first.restore(), original);
    assert_eq!(second.restore(), doc);
}

pub(super) struct LinkSource {
    page: String,
    topic: String,
    extra: HashSet<String>,
    hyperlink: bool,
}

pub(super) type History = (Vec<Edit>, Vec<Edit>);
pub(super) enum Edit {
    Topic(Snapshot, usize, usize),
    CreatedPage { id: String, previous: String },
    RestorePage(Box<RemovedPage>),
    DeletedPage(Box<RemovedPage>),
    DeletePageAgain(String),
}
pub(super) struct RemovedPage {
    page: crate::pages::PageRemoval,
    was_active: bool,
    history: History,
}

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
        let previous = self.work.pages.id().to_owned();
        match self.work.pages.add(doc) {
            Ok(i) => {
                self.redo.clear();
                self.mark_dirty();
                self.turn_page(i, ctx);
                self.undo.push(Edit::CreatedPage {
                    id: self.work.pages.id().to_owned(),
                    previous,
                });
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
    fn remove_page(
        &mut self,
        id: &str,
        preferred: Option<&str>,
        ctx: &egui::Context,
    ) -> Option<RemovedPage> {
        let index = self
            .work
            .pages
            .find(id)
            .filter(|_| self.work.pages.items.len() > 1)?;
        self.finish_writer();
        self.commit();
        let was_active = index == self.work.pages.active;
        if was_active {
            let next = preferred
                .and_then(|id| self.work.pages.find(id))
                .filter(|&i| i != index)
                .unwrap_or_else(|| {
                    if index + 1 < self.work.pages.items.len() {
                        index + 1
                    } else {
                        index - 1
                    }
                });
            self.turn_page(next, ctx);
        }
        let page = self.work.pages.remove(&mut self.work.doc, id)?;
        if self
            .jump_source
            .as_ref()
            .is_some_and(|source| source.page == id)
        {
            self.jump_source = None;
        }
        self.page_tab_focus = None;
        self.mark_dirty();
        ctx.request_repaint();
        Some(RemovedPage {
            page,
            was_active,
            history: self.page_history.remove(id).unwrap_or_default(),
        })
    }

    pub(super) fn undo_page_creation(&mut self, id: &str, previous: &str, ctx: &egui::Context) {
        if self.work.pages.id() == id
            && let Some(removed) = self.remove_page(id, Some(previous), ctx)
        {
            self.redo.push(Edit::RestorePage(Box::new(removed)));
        }
    }
    pub(super) fn restore_removed_page(
        &mut self,
        removed: Box<RemovedPage>,
        creation: bool,
        ctx: &egui::Context,
    ) {
        if self.work.pages.items.len() >= crate::pages::LIMIT {
            if creation {
                self.redo.push(Edit::RestorePage(removed));
            } else {
                self.undo.push(Edit::DeletedPage(removed));
            }
            self.notice = Some("Page limit reached".into());
            return;
        }
        let RemovedPage {
            page,
            was_active,
            mut history,
        } = *removed;
        let id = page.page.id.clone();
        if creation {
            history.0.push(Edit::CreatedPage {
                id: id.clone(),
                previous: self.work.pages.id().to_owned(),
            });
        }
        let index = self.work.pages.restore(&mut self.work.doc, page);
        self.page_history.insert(id.clone(), history);
        if was_active {
            self.turn_page(index, ctx);
        }
        if !creation {
            self.redo.push(Edit::DeletePageAgain(id));
        }
        self.mark_dirty();
        ctx.request_repaint();
    }

    pub(super) fn delete_page(&mut self, id: &str, redo: bool, ctx: &egui::Context) {
        if let Some(removed) = self.remove_page(id, None, ctx) {
            if !redo {
                self.redo.clear();
            }
            self.push_undo(Edit::DeletedPage(Box::new(removed)));
        }
    }

    pub(super) fn page_tab_delete(&mut self, ctx: &egui::Context) -> bool {
        let Some((widget, page)) = &self.page_tab_focus else {
            return false;
        };
        if !ctx.memory(|m| m.has_focus(*widget))
            || !ctx.input_mut(|i| {
                i.modifiers.is_none() && i.consume_key(egui::Modifiers::NONE, Key::Delete)
            })
        {
            return false;
        }
        if self.work.pages.items.len() > 1 {
            self.page_delete = Some(page.clone());
        }
        // Delete while focused on the only page must not delete a canvas topic.
        true
    }

    pub(super) fn page_delete_dialog(&mut self, ctx: &egui::Context) {
        let Some(id) = self.page_delete.take() else {
            return;
        };
        let Some(index) = self
            .work
            .pages
            .find(&id)
            .filter(|_| self.work.pages.items.len() > 1)
        else {
            return;
        };
        let name = &self.work.pages.items[index].name;
        let dialog = egui::Modal::new(egui::Id::unique("delete map page")).show(ctx, |ui| {
            ui.heading("Delete page?");
            ui.label(name);
            modal_actions(ui, |ui| {
                (ui.button("Delete").clicked(), ui.button("Cancel").clicked())
            })
        });
        let (delete, cancel) = dialog.inner;
        if !cancel
            && (delete
                || (dialog.is_top_modal
                    && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter))))
        {
            self.delete_page(&id, false, ctx);
        } else if !cancel && !dialog.should_close() {
            self.page_delete = Some(id);
        }
    }

    pub(super) fn reset_active_page(&mut self, ctx: &egui::Context) {
        self.collection = Default::default();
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
        let mut tab_focus = None;
        let can_delete = self.work.pages.items.len() > 1;
        let touch = cfg!(target_os = "android");
        egui::Panel::bottom("map pages")
            .exact_size(if touch { 56. } else { 31. })
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if touch {
                        ui.spacing_mut().interact_size.y = 48.;
                    }
                    add = tool(
                        ui,
                        &mut self.icons,
                        "plus",
                        "New page",
                        false,
                        if touch { 48. } else { 24. },
                    );
                    egui::ScrollArea::horizontal()
                        .id_salt("page tabs")
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for (i, info) in self.work.pages.items.iter().enumerate() {
                                    let button = ui
                                        .push_id(&info.id, |ui| {
                                            ui.selectable_label(
                                                i == self.work.pages.active,
                                                &info.name,
                                            )
                                        })
                                        .inner;
                                    if button.clicked() {
                                        button.request_focus();
                                        page = Some(i);
                                    }
                                    if button.clicked_elsewhere() {
                                        button.surrender_focus();
                                    }
                                    if button.has_focus() {
                                        tab_focus = Some((button.id, info.id.clone()));
                                    }
                                    if button.double_clicked() {
                                        self.page_rename = Some((i, info.name.clone()));
                                    }
                                    button.context_menu(|ui| {
                                        if ui.button("Rename page…").clicked() {
                                            self.page_rename = Some((i, info.name.clone()));
                                            ui.close();
                                        }
                                        if ui
                                            .add_enabled(
                                                can_delete,
                                                egui::Button::new("Delete page…")
                                                    .shortcut_text("Delete"),
                                            )
                                            .clicked()
                                        {
                                            self.page_delete = Some(info.id.clone());
                                            ui.close();
                                        }
                                    });
                                }
                            });
                        });
                });
            });
        self.page_tab_focus = tab_focus;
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
            ui.set_width((ctx.content_rect().width() - 48.).clamp(180., 280.));
            ui.heading("Rename page");
            let field = modal_field(
                ui,
                egui::TextEdit::singleline(&mut name)
                    .char_limit(80)
                    .desired_width(f32::INFINITY),
            );
            let valid = !name.trim().is_empty();
            modal_actions(ui, |ui| {
                applied = ui.add_enabled(valid, egui::Button::new("Rename")).clicked()
                    || (valid && field.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter)));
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
    pub(super) fn topic_address(&self, i: usize) -> String {
        format!("#{}/{}", self.work.pages.id(), self.work.doc.topics[i].id())
    }
    pub(super) fn start_jump_link(&mut self, hyperlink: bool) {
        self.commit();
        self.collection.leave_fullscreen();
        self.link_from = None;
        self.tools.bend = None;
        self.drag = None;
        self.jump_source = Some(LinkSource {
            page: self.work.pages.id().into(),
            topic: self.work.doc.topics[self.selected].id().into(),
            extra: self.extra.clone(),
            hyperlink,
        });
    }
    pub(super) fn finish_jump_link(&mut self, target: usize, ctx: &egui::Context) -> bool {
        let Some(LinkSource {
            page,
            topic: id,
            extra,
            hyperlink,
        }) = self.jump_source.take()
        else {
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
        if hyperlink {
            let address = self.topic_address(target);
            // Apply on the source page so undo and redo belong to that page.
            self.turn_page(index, ctx);
            if let Some(source) = self.work.doc.topics.iter().position(|t| t.id() == id) {
                self.selected = source;
                self.extra = extra;
                self.set_hyperlink(&address);
                self.reveal = true;
            }
            ctx.request_repaint();
            return true;
        }
        if index == self.work.pages.active {
            self.snapshot_selection();
        } else {
            self.mark_dirty();
        }
        let doc = self.work.pages.get_mut(&mut self.work.doc, index).unwrap();
        for topic in doc.topics.iter_mut().filter(|t| {
            (t.id() == id || extra.contains(t.id())) && (page != to_page || t.id() != to_id)
        }) {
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
