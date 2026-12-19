use super::*;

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
fn targets(ui: &mut Ui) {
    ui.spacing_mut().interact_size = Vec2::splat(TAP);
    ui.spacing_mut().item_spacing = vec2(4., 4.);
    ui.spacing_mut().button_padding = vec2(8., 6.);
}
impl BigThoughts {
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
    pub(super) fn touch_actions(&mut self, ctx: &egui::Context, menu: Menu) {
        let editing = self.tabs.editing();
        let modal = egui::Modal::new(egui::Id::unique(("touch actions", menu))).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.).clamp(210., 380.));
            targets(ui);
            ui.horizontal(|ui| {
                if menu != Menu::Main && ui.button("Back").clicked() {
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
                    if ui.button("Close").clicked() {
                        self.touch_menu = None;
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
                                self.browse_drive(ctx);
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
                            if ui.button("Edit topic").clicked() {
                                ui.close();
                                self.edit();
                                return;
                            }
                            if ui
                                .add(icon_button(
                                    ui,
                                    &mut self.icons,
                                    "plus",
                                    "Child",
                                    "Add child",
                                ))
                                .clicked()
                            {
                                ui.close();
                                self.add(true, false);
                                return;
                            }
                            if i != 0
                                && i != self.focus
                                && ui
                                    .add(icon_button(
                                        ui,
                                        &mut self.icons,
                                        "plus",
                                        "Sibling",
                                        "Add sibling",
                                    ))
                                    .clicked()
                            {
                                ui.close();
                                self.add(false, false);
                                return;
                            }
                            self.topic_menu(ui, i);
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
        if modal.should_close() {
            self.touch_menu = None;
        }
    }
}
