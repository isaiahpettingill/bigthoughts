use super::*;
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Panel {
    Find,
    Palette,
    Export,
    BranchExport,
    Capture,
}
pub(super) struct Overlay {
    pub kind: Panel,
    query: String,
    cursor: usize,
    first: bool,
    export_topics: HashSet<String>,
    export_selected: bool,
}
impl Overlay {
    fn export_root(&self, doc: &Document) -> document::Result<Option<Vec<usize>>> {
        if self.kind == Panel::BranchExport || self.export_selected {
            let indices: Vec<_> = doc
                .topics
                .iter()
                .enumerate()
                .filter_map(|(i, t)| self.export_topics.contains(t.id()).then_some(i))
                .collect();
            if indices.is_empty() || indices.len() != self.export_topics.len() {
                return Err("Export topic not found".into());
            }
            Ok(Some(indices))
        } else {
            Ok(None)
        }
    }
}
#[cfg(test)]
#[test]
fn explicit_branch_export_keeps_the_clicked_topic_even_if_indices_change() {
    let mut doc = Document::new();
    doc.insert(1, 1, "Parent outside export");
    doc.insert(2, 2, "Clicked topic");
    doc.insert(3, 3, "Included child");
    doc.insert(4, 2, "Excluded sibling");
    let mut modal = Overlay {
        kind: Panel::BranchExport,
        query: String::new(),
        cursor: 0,
        first: true,
        export_topics: HashSet::from([doc.topics[2].id().to_owned()]),
        export_selected: false,
    };
    doc.insert(1, 1, "Another branch");
    let w = Workspace::fresh(doc).unwrap();
    assert_eq!(modal.export_root(&w.doc).unwrap(), Some(vec![3]));
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("branch.bts");
    crate::export::save(
        &w,
        &out,
        "bts",
        modal.export_root(&w.doc).unwrap().as_deref(),
    )
    .unwrap();
    let branch = Workspace::open(&out).unwrap();
    assert_eq!(
        branch
            .doc
            .topics
            .iter()
            .map(|t| (t.depth, t.title.as_str()))
            .collect::<Vec<_>>(),
        [(0, "Clicked topic"), (1, "Included child")]
    );
    modal.export_topics.clear();
    assert!(modal.export_root(&w.doc).is_err());
    modal.kind = Panel::Export;
    assert_eq!(modal.export_root(&w.doc).unwrap(), None);
}

pub(super) struct Show {
    steps: Vec<usize>,
    saved: bool,
    page: usize,
    previous: (usize, usize, View),
    fullscreen: Option<bool>,
}
impl BigThoughts {
    pub(super) fn popup(&mut self, kind: Panel) {
        self.popup_for(kind, self.selected);
    }
    pub(super) fn popup_for(&mut self, kind: Panel, topic: usize) {
        self.commit();
        let multiple = self.is_selected(topic) && !self.extra.is_empty();
        let indices = if multiple {
            if self.is_selected(0) {
                vec![0]
            } else {
                branches::roots(&self.work.doc, self.selected, &self.extra)
                    .into_iter()
                    .map(|r| r.start)
                    .collect()
            }
        } else {
            vec![topic]
        };
        self.overlay = Some(Overlay {
            kind,
            query: String::new(),
            first: true,
            cursor: 0,
            export_selected: multiple,
            export_topics: indices
                .into_iter()
                .map(|i| self.work.doc.topics[i].id().to_owned())
                .collect(),
        });
    }
    pub(super) fn jump_to(&mut self, i: usize) {
        self.reveal_link(i, None);
    }
    pub(super) fn reveal_link(&mut self, i: usize, other: Option<usize>) {
        self.commit();
        self.taps = None;
        self.link_from = None;
        let mut open = Vec::new();
        for endpoint in std::iter::once(i).chain(other) {
            let mut depth = self.work.doc.topics[endpoint].depth;
            if endpoint == i && other.is_some() && self.work.doc.topics[i].folded() {
                open.push(i);
            }
            for j in (0..endpoint).rev() {
                if depth == 0 {
                    break;
                }
                let t = &self.work.doc.topics[j];
                if t.depth < depth {
                    depth = t.depth;
                    if t.folded() {
                        open.push(j);
                    }
                }
            }
        }
        if !open.is_empty() {
            self.snapshot();
            for j in open {
                self.work.doc.topics[j].fields.remove("folded");
            }
        }
        self.focus = 0;
        self.select(i);
        self.reveal = true;
    }
    pub(super) fn overlay_ui(&mut self, ctx: &egui::Context) {
        let Some(mut o) = self.overlay.take() else {
            return;
        };
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut command = None;
        let mut pick = None;
        let mut enter = ctx.input(|i| i.key_pressed(Key::Enter));
        let modal = egui::Modal::new(egui::Id::unique("actions")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.).clamp(200., 500.));
            if matches!(o.kind, Panel::Export | Panel::BranchExport) {
                if o.kind == Panel::BranchExport {
                    ui.heading("Export with children");
                } else {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut o.export_selected, false, "Whole map");
                        if !o.export_topics.is_empty() {
                            ui.selectable_value(
                                &mut o.export_selected,
                                true,
                                if o.export_topics.len() > 1 {
                                    "Selection with children"
                                } else {
                                    "Topic with children"
                                },
                            );
                        }
                    });
                }
                let root = match o.export_root(&self.work.doc) {
                    Ok(root) => root,
                    Err(error) => {
                        self.notice = Some(error);
                        close = true;
                        return;
                    }
                };
                let root = root.as_deref();
                if let Some(indices) = root
                    && indices.len() > 1
                {
                    ui.strong(format!("{} branches", indices.len()));
                } else {
                    ui.strong(&self.work.doc.topics[root.map_or(0, |r| r[0])].title);
                }
                ui.separator();
                for (name, ext) in crate::export::FORMATS {
                    if ui.button(name).clicked() {
                        self.export_as(name, ext, root);
                        close = true;
                    }
                }
                return;
            }
            let title = match o.kind {
                Panel::Find => "Find",
                Panel::Palette => "Commands",
                _ => "Quick capture",
            };
            let field = ui.add(
                egui::TextEdit::singleline(&mut o.query)
                    .hint_text(title)
                    .desired_width(f32::INFINITY),
            );
            if o.first {
                field.request_focus();
                o.first = false;
            }
            if field.changed() {
                o.cursor = 0;
            }
            if o.kind == Panel::Capture {
                enter |= modal_actions(ui, |ui| ui.button("Add").clicked());
                if enter && !o.query.trim().is_empty() {
                    self.snapshot();
                    self.focus = 0;
                    self.work.doc.topics[0].fields.remove("folded");
                    self.selected =
                        self.work
                            .doc
                            .insert(self.work.doc.topics.len(), 1, o.query.trim());
                    self.new_branch_side(0, self.selected);
                    self.reveal = true;
                    close = true;
                }
                return;
            }
            let q = o.query.to_lowercase();
            let mut rows = Vec::new();
            if o.kind == Panel::Palette {
                for (cmd, key) in self
                    .keys
                    .commands()
                    .chain([("Tasks and tags", String::new())])
                {
                    if cmd != "Command palette"
                        && format!("{cmd} {key}").to_lowercase().contains(&q)
                    {
                        rows.push((cmd.to_string(), key, Some(cmd), 0));
                    }
                }
            } else {
                let notes: HashSet<_> = self
                    .work
                    .doc
                    .notes
                    .iter()
                    .filter(|n| !q.is_empty() && n.body.to_lowercase().contains(&q))
                    .map(|n| n.id.as_str())
                    .collect();
                for (i, t) in self.work.doc.topics.iter().enumerate() {
                    if t.title.to_lowercase().contains(&q)
                        || notes.contains(t.id())
                        || ["tags", "task"].iter().any(|&k| {
                            t.fields
                                .get(k)
                                .is_some_and(|v| v.to_string().to_lowercase().contains(&q))
                        })
                    {
                        rows.push((t.title.clone(), String::new(), None, i));
                        if rows.len() == 200 {
                            break;
                        }
                    }
                }
            }
            let prev = o.cursor;
            if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
                o.cursor += 1;
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
                o.cursor = o.cursor.saturating_sub(1);
            }
            o.cursor = o.cursor.min(rows.len().saturating_sub(1));
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .max_height((ctx.content_rect().height() * 0.55).min(380.))
                .show(ui, |ui| {
                    for (j, (name, key, cmd, index)) in rows.into_iter().enumerate() {
                        let r = ui.add_sized(
                            [ui.available_width(), 26.],
                            egui::Button::new(name)
                                .shortcut_text(key)
                                .selected(j == o.cursor)
                                .truncate()
                                .frame(false),
                        );
                        if j == o.cursor && prev != j {
                            r.scroll_to_me(None);
                        }
                        if r.clicked() || (enter && j == o.cursor) {
                            if let Some(c) = cmd {
                                command = Some(c);
                            } else {
                                pick = Some(index);
                            }
                            close = true;
                        }
                    }
                });
        });
        if !close && !modal.backdrop_response.clicked() {
            self.overlay = Some(o);
            return;
        }
        if let Some(id) = ctx.memory(|m| m.focused()) {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        if let Some(i) = pick {
            self.jump_to(i);
        }
        if let Some(cmd) = command {
            self.run_command(ctx, cmd);
        }
        ctx.request_repaint();
    }
    pub(super) fn present_saved(&mut self) {
        let Some(slides) = self.work.doc.style.get("slides").and_then(Value::as_array) else {
            return;
        };
        let steps: Vec<_> = slides
            .iter()
            .filter_map(|id| self.work.doc.topics.iter().position(|t| id == t.id()))
            .collect();
        if !steps.is_empty() {
            self.present(false);
            let s = self.show.as_mut().unwrap();
            s.steps = steps;
            s.saved = true;
        }
    }
    pub(super) fn present(&mut self, branch: bool) {
        self.commit();
        self.link_from = None;
        let mut steps = vec![1];
        let doc = &self.work.doc;
        let mut i = 1;
        while i < doc.topics.len() {
            i = if branch { doc.branch_end(i) } else { i + 1 };
            steps.push(i);
        }
        self.show = Some(Show {
            steps,
            saved: false,
            page: 0,
            previous: (self.selected, self.focus, self.view),
            fullscreen: None,
        });
        self.focus = 0;
        self.layout_cache = None;
        self.view.fit = true;
    }
    pub(super) fn show_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let s = self.show.as_mut().unwrap();
        let first = s.fullscreen.is_none();
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        s.fullscreen.get_or_insert(fullscreen);
        if ctx.input(|i| i.key_pressed(Key::F)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
        }
        let mut stop = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut next = ctx.input(|i| {
            [
                Key::ArrowRight,
                Key::ArrowDown,
                Key::Space,
                Key::PageDown,
                Key::Enter,
            ]
            .iter()
            .any(|k| i.key_pressed(*k))
        });
        let mut prev = ctx.input(|i| {
            [Key::ArrowLeft, Key::ArrowUp, Key::PageUp, Key::Backspace]
                .iter()
                .any(|k| i.key_pressed(*k))
        });
        egui::Panel::bottom("slides").show(ui, |ui| {
            ui.horizontal(|ui| {
                prev |= tool(ui, &mut self.icons, "arrow-left", "Previous", false, 30.);
                ui.label(format!("{} / {}", s.page + 1, s.steps.len()));
                next |= tool(ui, &mut self.icons, "arrow-right", "Next", false, 30.);
                stop |= ui.button("End").clicked();
            });
        });
        let old = s.page;
        if next {
            s.page = (s.page + 1).min(s.steps.len() - 1);
        }
        if prev {
            s.page = s.page.saturating_sub(1);
        }
        if ctx.input(|i| i.key_pressed(Key::Home)) {
            s.page = 0;
        }
        if ctx.input(|i| i.key_pressed(Key::End)) {
            s.page = s.steps.len() - 1;
        }
        if stop {
            (self.selected, self.focus, self.view) = s.previous;
            if let Some(was) = s.fullscreen
                && was != fullscreen
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(was));
            }
            self.show = None;
            self.layout_cache = None;
            ctx.request_repaint();
            return;
        }
        if first || old != s.page || self.layout_cache.is_none() {
            self.focus = if s.saved { s.steps[s.page] } else { 0 };
            self.layout_cache = Some((
                self.focus,
                std::sync::Arc::new(Layout::with_measurements(
                    &self.work.doc,
                    self.focus,
                    None,
                    (!s.saved).then_some(s.steps[s.page]),
                    self.fonts.current.as_ref(),
                    None,
                    Some(&|kind, source| self.drawings.measure(&ctx, kind, source)),
                )),
            ));
            self.scene_cache = None;
            self.view.fit = true;
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| self.canvas(ui));
    }
}
