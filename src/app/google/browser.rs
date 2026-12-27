use super::*;

// One predictable hit target per row. The trailing atom keeps the filename
// left-aligned, including when there's no modification date from the provider.
fn row(ui: &mut Ui, icons: &mut Icons, icon: &str, label: &str, detail: &str) -> egui::Response {
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.add(
        icon_button(ui, icons, icon, label, label)
            .shortcut_text(detail)
            .min_size(size)
            .frame_when_inactive(false)
            .truncate(),
    )
}

impl Drive {
    fn account_picker(&mut self, ui: &mut Ui, icons: &mut Icons) {
        let width = ui.available_width();
        let label = &self.accounts[self.selected].label;
        let mut button = icon_button(ui, icons, "circle-user-round", label, label)
            .min_size(vec2(width, ui.spacing().interact_size.y))
            .truncate()
            .frame_when_inactive(false);
        if let Some(tex) = icons.texture(ui.ctx(), "chevron-down", ui.visuals().text_color()) {
            button = button.right_text(egui::Image::from_texture((tex.id(), Vec2::splat(18.))));
        }
        let response = ui.add(button).on_hover_text(label);
        egui::Popup::menu(&response).width(width).show(|ui| {
            ui.set_width(width - 16.);
            egui::ScrollArea::vertical()
                .max_height((ui.ctx().content_rect().height() * 0.48).min(360.))
                .show(ui, |ui| {
                    for (i, account) in self.accounts.iter().enumerate() {
                        let icon = if i == self.selected {
                            "check"
                        } else {
                            "circle-user-round"
                        };
                        if row(ui, icons, icon, &account.label, "")
                            .on_hover_text(&account.label)
                            .clicked()
                        {
                            self.selected = i;
                            ui.close();
                        }
                    }
                    ui.separator();
                    if row(ui, icons, "user-round-plus", "Add account", "").clicked() {
                        self.form = Form::Login;
                        ui.close();
                    }
                    if row(ui, icons, "user-round-minus", "Remove account", "").clicked() {
                        self.form = Form::Remove;
                        ui.close();
                    }
                });
        });
    }

    pub(super) fn browser(
        &mut self,
        ui: &mut Ui,
        icons: &mut Icons,
        work: &mut Workspace,
        editing: bool,
        can_reload: bool,
    ) -> Option<(Account, File)> {
        let ctx = ui.ctx().clone();
        let height = ctx.content_rect().height();
        let compact = height < 330.;
        let tap = if compact {
            38.
        } else if cfg!(target_os = "android") || ui.available_width() < 400. {
            48.
        } else {
            36.
        };
        ui.spacing_mut().interact_size.y = tap;
        ui.spacing_mut().item_spacing.y = 3.;
        let listing = self.job.is_some();
        ui.horizontal(|ui| {
            ui.heading(self.provider.name());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if tool(ui, icons, "x", "Close", false, tap) {
                    ui.close();
                }
                if let Some(b) = &mut work.drive
                    && Provider::of(&b.account) == self.provider
                {
                    let button = icon_button(ui, icons, "ellipsis", "", "Map actions")
                        .min_size(Vec2::splat(tap))
                        .frame_when_inactive(false);
                    let response = ui
                        .add_enabled(!listing, button)
                        .on_hover_text("Map actions");
                    egui::Popup::menu(&response).show(|ui| {
                        ui.set_width((ctx.content_rect().width() - 64.).min(280.));
                        ui.add(
                            egui::Label::new(egui::RichText::new(&b.file.name).strong()).truncate(),
                        );
                        ui.separator();
                        if !b.uploading
                            && !b.conflict
                            && row(ui, icons, "refresh-cw", "Sync now", "").clicked()
                        {
                            b.next = Instant::now();
                            self.open = false;
                            ui.close();
                        }
                        if !b.uploading
                            && can_reload
                            && row(ui, icons, "cloud-download", "Reload…", "").clicked()
                        {
                            self.form = Form::Reload;
                            ui.close();
                        }
                        if b.uploading {
                            ui.spinner();
                        }
                    });
                }
            });
        });
        let selected = self.selected;
        ui.add_enabled_ui(!listing, |ui| self.account_picker(ui, icons));
        if self.selected != selected {
            self.location.clear();
            self.query.clear();
            self.list(&ctx, false);
        }
        if let Some(error) = self.error.as_ref().or_else(|| {
            work.drive
                .as_ref()
                .filter(|b| Provider::of(&b.account) == self.provider)?
                .error
                .as_ref()
        }) {
            egui::ScrollArea::vertical()
                .id_salt("drive-error")
                .max_height(tap * 1.5)
                .min_scrolled_height(tap)
                .show(ui, |ui| {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                });
        }
        if self.vault.as_ref().is_some_and(|v| v.session_only) {
            ui.weak("Session only · device storage unavailable");
        }
        ui.horizontal(|ui| {
            let width = ui.available_width() - tap - ui.spacing().item_spacing.x;
            let search = egui::TextEdit::singleline(&mut self.query)
                .hint_text("Search maps")
                .desired_width(width)
                .align(egui::Align2::LEFT_CENTER);
            // Never call up the soft keyboard merely by opening the picker.
            let field = if cfg!(target_os = "android") {
                let out = search.show(ui);
                touch::selection::update(&out, &self.query);
                out.response.response
            } else {
                modal_field(ui, search)
            };
            if tool(ui, icons, "search", "Search", false, tap)
                || field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
            {
                field.surrender_focus();
                self.list(&ctx, false);
            }
        });
        ui.separator();
        let mut chosen = None;
        let mut navigate = None;
        let available = (height - ui.min_rect().height() - tap - 64.).clamp(tap, 320.);
        egui::ScrollArea::vertical()
            .id_salt((
                "drive-files",
                self.provider,
                self.selected,
                Destination::parent(&self.location),
            ))
            .max_height(available)
            .min_scrolled_height(tap)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.set_min_height(available.min(tap * 3.));
                ui.spacing_mut().item_spacing.y = 0.;
                if !self.location.is_empty() {
                    let path = Destination::label(&self.location, self.provider);
                    if row(ui, icons, "arrow-up", &path, "")
                        .on_hover_text("Up")
                        .clicked()
                    {
                        navigate = Some(None);
                    }
                }
                for folder in &self.folders {
                    if row(ui, icons, "folder", &folder.name, "").clicked() {
                        navigate = Some(Some(folder.clone()));
                    }
                }
                if self.files.is_empty() && self.folders.is_empty() && self.job.is_none() {
                    ui.weak("No maps");
                }
                for f in &self.files {
                    let date = if self.provider == Provider::WebDav {
                        f.modified.get(5..16).unwrap_or("")
                    } else {
                        f.modified.split_once('T').map_or("", |(date, _)| date)
                    };
                    if row(ui, icons, "file", &f.name, date)
                        .on_hover_text(format!("{} · {}", f.name, f.modified))
                        .clicked()
                    {
                        chosen = Some((self.accounts[self.selected].clone(), f.clone()));
                    }
                }
                if self.job.is_some() {
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                    });
                } else if !self.next.is_empty()
                    && row(ui, icons, "chevron-down", "More", "").clicked()
                {
                    self.list(&ctx, true);
                }
            });
        if let Some(dest) = navigate {
            if let Some(folder) = dest {
                self.location.push(folder);
            } else {
                self.location.pop();
            }
            self.query.clear();
            self.list(&ctx, false);
        }
        ui.separator();
        let ready = self.job.is_none();
        modal_actions(ui, |ui| {
            if ui
                .add_enabled(ready, icon_button(ui, icons, "plus", "New map", "New map"))
                .clicked()
            {
                self.name_map(work, true);
            }
            if editing {
                let label = if work.unsaved {
                    if self.provider == Provider::WebDav {
                        "Save to WebDAV"
                    } else {
                        "Save to Drive"
                    }
                } else {
                    "Save a copy"
                };
                if ui
                    .add_enabled(
                        ready,
                        icon_button(ui, icons, "save", label, label)
                            .frame_when_inactive(false)
                            .truncate(),
                    )
                    .clicked()
                {
                    self.name_map(work, false);
                }
            }
        });
        chosen
    }
}
