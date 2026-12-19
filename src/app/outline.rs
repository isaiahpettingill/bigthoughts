use super::*;

impl BigThoughts {
    pub(super) fn outline_command(&mut self, ctx: &egui::Context, cmd: Option<&str>) -> bool {
        if self.dock != Some(Dock::Outline) || !self.outline_active {
            return false;
        }
        let key = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, mods)) = key else {
            return false;
        };
        if key == Key::Tab && !mods.command && !mods.alt {
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e, egui::Event::Key { key: Key::Tab, .. }))
            });
            let editing = self.draft.is_some();
            self.commit();
            self.restructure(if mods.shift { "Outdent" } else { "Indent" });
            if editing {
                self.edit();
            }
            return true;
        }
        if self.draft.is_none() {
            return false;
        }
        if let Some(action @ ("Move up in list" | "Move down in list" | "Indent" | "Outdent")) = cmd
        {
            self.commit();
            self.restructure(action);
            self.edit();
            return true;
        }
        if !mods.is_none() {
            return false;
        }
        match key {
            Key::Enter => self.add(false, false),
            Key::Escape => self.commit(),
            Key::Backspace
                if self.selected != 0
                    && self.work.doc.branch_end(self.selected) == self.selected + 1
                    && self.draft.as_ref().is_some_and(|d| d.text.is_empty()) =>
            {
                self.delete()
            }
            _ => return false,
        }
        true
    }
    pub(super) fn outline_ui(&mut self, ui: &mut Ui) {
        let mut pick = None;
        let mut finish = false;
        let mut fold = None;
        let mut hidden = None;
        let mods = ui.input(|i| i.modifiers);
        let mut visible = Vec::new();
        let mut branch = 0;
        let mut color = self.appearance_color("ink", tone);
        let mut export = None;
        let notes: HashMap<_, _> = self
            .work
            .doc
            .notes
            .iter()
            .map(|n| (n.id.as_str(), n.body.as_str()))
            .collect();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (i, t) in self.work.doc.topics.iter().enumerate() {
                if hidden.is_some_and(|depth| t.depth > depth) {
                    continue;
                }
                hidden = t.folded().then_some(t.depth);
                if mods.shift {
                    visible.push(i);
                }
                if t.depth == 1 {
                    color = self
                        .work
                        .doc
                        .style
                        .get("palette")
                        .and_then(Value::as_array)
                        .filter(|a| !a.is_empty())
                        .and_then(|a| a[branch % a.len()].as_str())
                        .and_then(canvas::parse_color)
                        .unwrap_or_else(|| {
                            canvas::parse_color(canvas::PALETTE[branch % 6]).unwrap()
                        });
                    branch += 1;
                }
                ui.horizontal(|ui| {
                    ui.add_space(t.depth.min(12) as f32 * 11.);
                    let has = self
                        .work
                        .doc
                        .topics
                        .get(i + 1)
                        .is_some_and(|n| n.depth > t.depth);
                    if has {
                        let (icon, label) = if t.folded() {
                            ("plus", "Expand")
                        } else {
                            ("minus", "Collapse")
                        };
                        let (rect, response) =
                            ui.allocate_exact_size(Vec2::splat(18.), Sense::click());
                        paint_icon(&mut self.icons, ui.painter(), icon, rect, color);
                        if response.on_hover_text(label).clicked() {
                            fold = Some(i);
                        }
                    } else {
                        let (r, _) = ui.allocate_exact_size(vec2(15., 14.), Sense::hover());
                        ui.painter().circle_filled(r.center(), 3., color);
                    }
                    if self.outline_active
                        && let Some(d) = self
                            .draft
                            .as_mut()
                            .filter(|d| d.index == i && d.table.is_none())
                    {
                        let id = ui.make_persistent_id(("outline", t.id()));
                        let formatted = markdown::prepare_edit(ui.ctx(), id, &mut d.text);
                        let mut style = writer::styled;
                        let response = ui.add(
                            egui::TextEdit::multiline(&mut d.text)
                                .id(id)
                                .layouter(&mut style)
                                .return_key(self.keys.newline())
                                .desired_rows(1)
                                .desired_width(f32::INFINITY),
                        );
                        if d.begin {
                            response.request_focus();
                            response.scroll_to_me(None);
                            d.begin = false;
                        } else if response.lost_focus() {
                            finish = true;
                        }
                        if formatted || response.changed() {
                            self.layout_cache = None;
                        }
                    } else {
                        let preview = if t.title.trim().is_empty() {
                            notes.get(t.id()).and_then(|s| canvas::document_heading(s))
                        } else {
                            None
                        };
                        let row = ui.selectable_label(
                            self.selected == i || self.extra.contains(t.id()),
                            preview.as_deref().unwrap_or(&t.title),
                        );
                        if row.clicked() {
                            pick = Some((i, row.double_clicked()));
                        }
                        row.context_menu(|ui| {
                            if ui.button("Copy topic address").clicked() {
                                ui.ctx()
                                    .copy_text(format!("#{}/{}", self.work.pages.id(), t.id()));
                                ui.close();
                            }
                            if ui.button("Export with children…").clicked() {
                                export = Some(i);
                                ui.close();
                            }
                        });
                        if i == self.selected && self.reveal {
                            row.scroll_to_me(None);
                        }
                    }
                });
            }
        });
        if finish {
            self.commit();
        }
        if let Some(i) = export {
            self.popup_for(Panel::BranchExport, i);
        }
        if let Some(i) = fold {
            self.fold(i);
        }
        if let Some((i, edit)) = pick {
            if self.finish_jump_link(i, ui.ctx()) {
                return;
            }
            if mods.shift || mods.command || mods.ctrl {
                self.click_topic(i, mods, visible.into_iter());
            } else {
                self.jump_to(i);
            }
            self.outline_active = true;
            if edit && !(mods.shift || mods.command || mods.ctrl) {
                self.edit();
            }
        }
    }
}
