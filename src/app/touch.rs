use super::*;
pub(super) mod selection;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum Menu {
    Main,
    File,
    Topic(usize),
    Layout,
    View,
    Help,
}

const TAP: f32 = 48.;
// Delay only the action, never selection. A third tap must not leave a
// provisional child behind or move the target under the user's finger.
pub(super) struct Taps {
    doc: PathBuf,
    page: String,
    topic: String,
    at: f64,
    count: u8,
}
const GAP: f64 = 0.30;
fn targets(ui: &mut Ui) {
    ui.spacing_mut().interact_size = Vec2::splat(TAP);
    ui.spacing_mut().item_spacing = vec2(4., 4.);
    ui.spacing_mut().button_padding = vec2(8., 6.);
}
impl BigThoughts {
    // egui sets this flag at end_pass for cursor moves and focus changes.
    // egui-winit implements it by disabling then enabling the IME, which on
    // Android actually hides and shows the entire keyboard.
    pub(super) fn keep_keyboard(
        &mut self,
        ctx: &egui::Context,
        ime: &mut Option<egui::output::IMEOutput>,
    ) {
        if let Some(current) = ime {
            current.should_interrupt_composition = false;
        } else if self.touch_ime.is_some()
            && ctx.input(|i| i.focused)
            && self.tabs.editing()
            && self.touch_menu.is_none()
            && !self.drive.open
            && self.pending.is_none()
            && self.notice.is_none()
            && (self.taps.is_some()
                || self
                    .draft
                    .as_ref()
                    .is_some_and(|d| d.begin || ctx.text_edit_focused())
                || ctx.input(|i| i.pointer.primary_down()))
        {
            // Only bridge an existing session, never summon a keyboard on a
            // first tap while double/triple-tap recognition is still pending.
            *ime = self.touch_ime;
        }
        self.touch_ime = *ime;
    }
    pub(super) fn node_tap(&mut self, ctx: &egui::Context, i: usize) {
        let now = ctx.input(|i| i.time);
        let topic = self.work.doc.topics[i].id();
        let count = self
            .taps
            .take()
            .filter(|p| {
                p.doc == self.work.path
                    && p.page == self.work.pages.id()
                    && p.topic == topic
                    && now - p.at <= GAP
            })
            .map_or(1, |p| p.count + 1);
        if count == 3 {
            if i != 0 && self.focus != i {
                self.add(false, false);
            } else {
                self.add(true, false);
            }
            return;
        }
        self.taps = Some(Taps {
            doc: self.work.path.clone(),
            page: self.work.pages.id().into(),
            topic: topic.into(),
            at: now,
            count,
        });
        ctx.request_repaint_after(Duration::from_secs_f64(GAP));
    }
    pub(super) fn poll_taps(&mut self, ctx: &egui::Context) {
        let Some(tap) = self.taps.take() else {
            return;
        };
        if !self.tabs.editing()
            || self.pinching
            || self.drag.is_some()
            || self.touch_menu.is_some()
            || self.writer.is_some()
            || self.viewer.is_some()
            || self.overlay.is_some()
            || self.tools.open.is_some()
            || self.drive.open
            || self.pending.is_some()
            || self.notice.is_some()
            || self.preferences.open
            || self.show.is_some()
            || self.placing_share()
            || tap.doc != self.work.path
            || tap.page != self.work.pages.id()
            || self.work.doc.topics[self.selected].id() != tap.topic
        {
            return;
        }
        let remaining = ctx.input(|i| tap.at + GAP - i.time);
        let typing = ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Text(_)
                        | egui::Event::Ime(
                            egui::ImeEvent::Commit(_) | egui::ImeEvent::Preedit { .. }
                        )
                        | egui::Event::Paste(_)
                        | egui::Event::Key {
                            pressed: true,
                            key: Key::Backspace | Key::Delete,
                            ..
                        }
                )
            })
        });
        if !typing
            && (remaining > 0. || ctx.input(|i| i.pointer.any_down() || i.pointer.any_released()))
        {
            self.taps = Some(tap);
            ctx.request_repaint_after(Duration::from_secs_f64(remaining.max(0.03)));
            return;
        }
        if tap.count == 2 {
            self.add(true, false);
        } else {
            self.edit();
        }
    }
    pub(super) fn placing_share(&self) -> bool {
        #[cfg(target_os = "android")]
        {
            self.share.placing()
        }
        #[cfg(not(target_os = "android"))]
        {
            false
        }
    }
    pub(super) fn touch_top(&mut self, ui: &mut Ui) {
        egui::Panel::top("touch toolbar")
            .exact_size(56.)
            .resizable(false)
            .show(ui, |ui| {
                targets(ui);
                ui.horizontal_centered(|ui| {
                    if ui.button("Menu").clicked() {
                        self.touch_menu = Some(Menu::Main);
                    }
                    if tool(
                        ui,
                        &mut self.icons,
                        "panel-left",
                        "Open maps",
                        self.tabs.drawer,
                        TAP,
                    ) {
                        self.tabs.drawer = !self.tabs.drawer;
                    }
                    if !self.tabs.editing() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Settings").clicked() {
                                self.preferences.open = true;
                            }
                        });
                        return;
                    }
                    if tool(ui, &mut self.icons, "undo-2", "Undo", false, TAP) {
                        self.history(ui.ctx(), false);
                    }
                    if ui.available_width() >= 3. * TAP + 8.
                        && tool(ui, &mut self.icons, "redo-2", "Redo", false, TAP)
                    {
                        self.history(ui.ctx(), true);
                    }
                    if ui.available_width() >= TAP
                        && tool(
                            ui,
                            &mut self.icons,
                            "paintbrush",
                            "Style",
                            self.dock == Some(Dock::Style),
                            TAP,
                        )
                    {
                        self.dock(Dock::Style);
                    }
                    if ui.available_width() >= TAP
                        && tool(
                            ui,
                            &mut self.icons,
                            "list-tree",
                            "Outline",
                            self.dock == Some(Dock::Outline),
                            TAP,
                        )
                    {
                        self.dock(Dock::Outline);
                    }
                    if ui.available_width() >= TAP
                        && tool(
                            ui,
                            &mut self.icons,
                            "images",
                            "Clipart",
                            self.dock == Some(Dock::Clipart),
                            TAP,
                        )
                    {
                        self.dock(Dock::Clipart);
                    }
                });
            });
    }
    fn add_buttons(&mut self, ui: &mut Ui, width: f32) {
        if let Some(root) = self.graph_root(self.selected) {
            let member = root != self.selected;
            if ui
                .add_sized(
                    [width, TAP],
                    icon_button(ui, &mut self.icons, "plus", "Node", "Add node"),
                )
                .clicked()
            {
                self.graph_node(root, None, None);
            }
            let (icon, label) = if member {
                ("link-2", "Connect")
            } else if self.work.doc.topics[root].folded() {
                ("expand", "Expand")
            } else {
                ("shrink", "Collapse")
            };
            if ui
                .add_sized(
                    [width, TAP],
                    icon_button(ui, &mut self.icons, icon, label, label),
                )
                .clicked()
            {
                if member {
                    self.start_graph_edge(self.selected);
                } else {
                    self.graph_action(graph::Action::Collapse(root));
                }
            }
            return;
        }
        let sibling = self.selected != 0 && self.selected != self.focus;
        if ui
            .add_sized(
                [width, TAP],
                icon_button(ui, &mut self.icons, "plus", "Child", "Add child"),
            )
            .clicked()
        {
            self.add(true, false);
            self.touch_menu = None;
        }
        if ui
            .add_enabled(
                sibling,
                icon_button(ui, &mut self.icons, "plus", "Sibling", "Add sibling")
                    .min_size(vec2(width, TAP)),
            )
            .clicked()
        {
            self.add(false, false);
            self.touch_menu = None;
        }
    }
    pub(super) fn touch_bottom(&mut self, ui: &mut Ui) {
        egui::Panel::bottom("touch actions")
            .exact_size(56.)
            .resizable(false)
            .show(ui, |ui| {
                targets(ui);
                ui.horizontal_centered(|ui| {
                    #[cfg(target_os = "android")]
                    if self.placing_share() {
                        self.share_buttons(ui);
                        return;
                    }
                    if self.jump_source.is_some() || self.link_from.is_some() {
                        if ui.button("Cancel link").clicked() {
                            self.jump_source = None;
                            self.link_from = None;
                        }
                        return;
                    }
                    let width = ((ui.available_width() - 2. * TAP - 12.) / 2.).clamp(78., 160.);
                    self.add_buttons(ui, width);
                    if self.draft.is_some() {
                        if ui
                            .add_sized([TAP, TAP], egui::Button::new("Done"))
                            .clicked()
                        {
                            self.commit();
                        }
                    } else if ui.add_sized([TAP, TAP], egui::Button::new("Fit")).clicked() {
                        self.view.fit = true;
                    }
                    if ui.available_width() >= TAP
                        && tool(ui, &mut self.icons, "save", "Save", false, TAP)
                    {
                        self.save(false);
                    }
                    if ui.available_width() > 64. {
                        self.save_status(ui, "", ui.visuals().text_color());
                    }
                });
            });
    }
    fn quick_topic(&mut self, ui: &mut Ui, i: usize) {
        let width = ((ui.available_width() - 16.) / 5.).max(38.);
        let folded = self.work.doc.topics[i].folded();
        let graph = self.graph_root(i);
        let vertex = graph.is_some_and(|g| g != i);
        let mut picked = None;
        for pair in [
            [
                ("pencil", "Edit"),
                ("clipboard-paste", "Paste"),
                ("plus", if graph.is_some() { "Add node" } else { "Child" }),
                if vertex {
                    ("link-2", "Connect")
                } else {
                    ("list-plus", "Sibling")
                },
                ("trash-2", "Delete"),
            ],
            [
                ("copy", "Copy"),
                ("file-text", "Document"),
                ("image", "Image"),
                ("paperclip", "Attach"),
                if vertex {
                    ("shrink", "Collapse graph")
                } else {
                    (
                        if folded { "chevron-down" } else { "chevron-up" },
                        if folded { "Expand" } else { "Fold" },
                    )
                },
            ],
        ] {
            ui.horizontal(|ui| {
                for (icon, label) in pair {
                    let enabled = match label {
                        "Sibling" => i != 0 && i != self.focus,
                        "Delete" => i != 0,
                        "Fold" | "Expand" => {
                            graph.is_some()
                                || self.work.doc.branch_end(i) > i + 1
                                || self.work.doc.topics[i].collection()
                        }
                        _ => true,
                    };
                    ui.spacing_mut().interact_size.x = width;
                    if ui
                        .add_enabled(
                            enabled,
                            icon_button(ui, &mut self.icons, icon, "", label)
                                .min_size(vec2(width, TAP)),
                        )
                        .on_hover_text(label)
                        .clicked()
                    {
                        picked = Some(label);
                    }
                }
            });
        }
        let Some(label) = picked else {
            ui.separator();
            self.preview_menu(ui, i);
            self.topic_groups(ui, i);
            return;
        };
        self.touch_menu = None;
        ui.close();
        match label {
            "Edit" => self.edit(),
            #[cfg(target_os = "android")]
            "Paste" => self.mobile_paste(ui.ctx(), i),
            "Add node" => self.graph_node(graph.unwrap(), None, None),
            "Connect" => self.start_graph_edge(i),
            "Collapse graph" => self.graph_action(graph::Action::Collapse(graph.unwrap())),
            "Child" | "Sibling" => self.add(label == "Child", false),
            "Document" => self.open_writer(ui.ctx()),
            "Fold" | "Expand" => self.fold(i),
            "Attach" => self.pick_attach(false),
            "Image" => self.pick_attach(true),
            "Delete" => self.delete(),
            #[cfg(target_os = "android")]
            "Copy" => self.copy_mobile(i),
            _ => {}
        }
    }
    pub(super) fn touch_actions(&mut self, ctx: &egui::Context, menu: Menu) {
        let editing = self.tabs.editing();
        let submenu = egui::Popup::is_any_open(ctx);
        let modal = egui::Modal::new(egui::Id::unique(("touch actions", menu))).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.).clamp(210., 380.));
            targets(ui);
            ui.horizontal(|ui| {
                if !matches!(menu, Menu::Main | Menu::Topic(_))
                    && tool(ui, &mut self.icons, "arrow-left", "Back", false, TAP)
                {
                    self.touch_menu = Some(Menu::Main);
                }
                ui.heading(match menu {
                    Menu::Main => "Menu",
                    Menu::File => "File",
                    Menu::Topic(_) => "Topic",
                    Menu::Layout => "Layout",
                    Menu::View => "View",
                    Menu::Help => "Help",
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if tool(ui, &mut self.icons, "x", "Close", false, TAP) {
                        self.touch_menu = None;
                    }
                    #[cfg(target_os = "android")]
                    if let Menu::Topic(i) = menu
                        && editing
                        && i < self.work.doc.topics.len()
                    {
                        let button = icon_button(ui, &mut self.icons, "share-2", "Share", "Share");
                        egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
                            for (label, branch) in [("Share node", false), ("Share branch", true)] {
                                if ui.button(label).clicked() {
                                    self.share_topic(i, branch);
                                    self.touch_menu = None;
                                    ui.close();
                                }
                            }
                        });
                    }
                });
            });
            egui::ScrollArea::vertical()
                .id_salt(menu)
                .max_height((ctx.content_rect().height() - 112.).max(64.))
                .show(ui, |ui| {
                    ui.vertical_centered_justified(|ui| match menu {
                        Menu::Main => {
                            if editing {
                                self.save_status(
                                    ui,
                                    &format!("{} · ", self.work.label()),
                                    ui.visuals().text_color(),
                                );
                                if ui.button("Save").clicked() {
                                    ui.close();
                                    self.save(false);
                                }
                            }
                            if ui.button("File").clicked() {
                                self.touch_menu = Some(Menu::File);
                            }
                            if ui.button("Google Drive…").clicked() {
                                ui.close();
                                self.browse_cloud(ctx, crate::drive::Provider::Google);
                            }
                            if ui.button("WebDAV…").clicked() {
                                ui.close();
                                self.browse_cloud(ctx, crate::drive::Provider::WebDav);
                            }
                            if editing {
                                if ui.button("Topic").clicked() {
                                    self.touch_menu = Some(Menu::Topic(self.selected));
                                }
                                if ui.button("Layout").clicked() {
                                    self.touch_menu = Some(Menu::Layout);
                                }
                                if ui.button("View").clicked() {
                                    self.touch_menu = Some(Menu::View);
                                }
                                if ui.button("Redo").clicked() {
                                    ui.close();
                                    self.history(ctx, true);
                                }
                            }
                            if ui.button("Help").clicked() {
                                self.touch_menu = Some(Menu::Help);
                            }
                        }
                        Menu::File => self.file_menu(ui),
                        Menu::Help => self.help_menu(ui),
                        Menu::Topic(i) if editing && i < self.work.doc.topics.len() => {
                            self.quick_topic(ui, i)
                        }
                        Menu::Layout if editing => self.layout_menu(ui),
                        Menu::View if editing => {
                            ui.horizontal(|ui| {
                                for (name, label, factor) in
                                    [("minus", "Zoom out", 1. / 1.15), ("plus", "Zoom in", 1.15)]
                                {
                                    if tool(ui, &mut self.icons, name, label, false, TAP) {
                                        self.view.fit = false;
                                        self.view.zoom = (self.view.zoom * factor).clamp(0.05, 4.);
                                    }
                                }
                                ui.label(format!("{:.0}%", self.view.zoom * 100.));
                            });
                            if ui.selectable_label(self.focus != 0, "Focus").clicked() {
                                self.focus = if self.focus == 0 { self.selected } else { 0 };
                                self.view.fit = true;
                                ui.close();
                            }
                            self.view_menu(ui);
                        }
                        _ => ui.close(),
                    });
                });
        });
        if modal.should_close() || (submenu && !egui::Popup::is_any_open(ctx)) {
            self.touch_menu = None;
        }
    }
}
