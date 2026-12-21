use super::*;
use serde_json::Map;
pub(super) const SHAPES: &[(&str, &str)] = &[
    ("square", "Square"),
    ("oval", "Oval"),
    ("circle", "Circle"),
    ("diamond", "Diamond"),
    ("triangle", "Triangle"),
    ("parallelogram", "Parallelogram"),
    ("bracket", "Square brackets"),
    ("curvedBracket", "Curved brackets"),
    ("rounded", "Rounded"),
    ("rectangle", "Rectangle"),
    ("pill", "Pill"),
    ("underline", "Underline"),
    ("none", "None"),
];
pub(super) const CONNECTORS: &[(&str, &str)] = &[
    ("straight", "Straight"),
    ("elbow", "Right angle"),
    ("s-bend", "S bend"),
    ("curved", "Curved"),
    ("kinked", "Kinked"),
    ("tapered-curve", "Taper"),
    ("reverseTaper", "Reverse taper"),
    ("dashed", "Dashed"),
    ("triangle", "Callout tail"),
];
pub(super) fn choose(
    ui: &mut Ui,
    label: &str,
    items: &[(&str, &str)],
    current: &str,
) -> Option<String> {
    let mut value = current;
    egui::ComboBox::from_label(label)
        .selected_text(
            items
                .iter()
                .find(|(k, _)| *k == current)
                .map_or("Auto", |(_, s)| *s),
        )
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut value, "", "Auto");
            for &(k, s) in items {
                ui.selectable_value(&mut value, k, s);
            }
        });
    (current != value).then(|| value.to_string())
}
pub(super) fn picker(
    ui: &mut Ui,
    row: &mut Map<String, Value>,
    key: &str,
    label: &str,
    items: &[(&str, &str)],
) -> bool {
    let Some(v) = choose(
        ui,
        label,
        items,
        row.get(key).and_then(Value::as_str).unwrap_or_default(),
    ) else {
        return false;
    };
    if v.is_empty() {
        row.remove(key);
    } else {
        row.insert(key.into(), json!(v));
    }
    true
}
const PRESETS: [(&str, [u8; 4], [&str; 4]); 3] = [
    (
        "Branch",
        [23, 16, 15, 14],
        ["rounded", "rounded", "underline", "underline"],
    ),
    (
        "Cards",
        [24, 17, 15, 14],
        ["pill", "rounded", "rounded", "rounded"],
    ),
    (
        "Minimal",
        [22, 16, 14, 13],
        ["rounded", "underline", "none", "none"],
    ),
];
impl BigThoughts {
    pub(super) fn topic_color_menu(&mut self, ui: &mut Ui, label: &str, key: &str) {
        ui.menu_button(label, |ui| {
            let doc = &self.work.doc;
            let topic = &doc.topics[self.selected];
            let node = self
                .layout_cache
                .as_ref()
                .and_then(|(_, l)| l.nodes.iter().find(|n| n.i == self.selected));
            let dark = self.dark_appearance();
            let base = node.map_or_else(
                || accent(dark),
                |n| {
                    if key == "fill" {
                        canvas::node_fill(doc, n, dark)
                    } else {
                        n.color
                    }
                },
            );
            let mut color = canvas::style(doc, topic, key).map_or(base, |v| canvas::color(v, base));
            let mut pick = None;
            let palette: Vec<_> = doc
                .style
                .get("palette")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|v| canvas::parse_color(v.as_str()?))
                .take(24)
                .collect();
            let colors = if palette.is_empty() {
                canvas::PALETTE
                    .iter()
                    .filter_map(|s| canvas::parse_color(s))
                    .collect()
            } else {
                palette
            };
            let size = if cfg!(target_os = "android") {
                42.
            } else {
                30.
            };
            for row in colors.chunks(4) {
                ui.horizontal(|ui| {
                    for &c in row {
                        let c = if key == "fill" {
                            canvas::mix(c, if dark { Color32::BLACK } else { Color32::WHITE }, 0.38)
                        } else {
                            c
                        };
                        if ui
                            .add(egui::Button::new("").min_size(Vec2::splat(size)).fill(c))
                            .on_hover_text(canvas::hex(c))
                            .clicked()
                        {
                            pick = Some(Some(c));
                            ui.close();
                        }
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.color_edit_button_srgba(&mut color).changed() {
                    pick = Some(Some(color));
                }
                ui.label("Custom");
            });
            if ui.button("Automatic").clicked() {
                pick = Some(None);
                ui.close();
            }
            if let Some(choice) = pick {
                self.commit();
                self.edit_selected(|t| {
                    if let Some(style) = t
                        .fields
                        .entry("style")
                        .or_insert_with(|| json!({}))
                        .as_object_mut()
                    {
                        if let Some(c) = choice {
                            style.insert(key.into(), json!(canvas::hex(c)));
                        } else {
                            style.remove(key);
                        }
                    }
                });
            }
        });
    }
    pub(super) fn geometry_menu(
        &mut self,
        ui: &mut Ui,
        label: &str,
        key: &str,
        items: &[(&str, &str)],
    ) {
        ui.menu_button(label, |ui| {
            let style = self.work.doc.topics[self.selected]
                .fields
                .get("style")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            for &(k, name) in std::iter::once(&("", "Auto")).chain(items) {
                if ui
                    .selectable_label(
                        style.get(key).and_then(Value::as_str).unwrap_or_default() == k,
                        name,
                    )
                    .clicked()
                {
                    self.commit();
                    self.edit_selected(|t| {
                        let value = t.fields.entry("style").or_insert_with(|| json!({}));
                        if let Some(style) = value.as_object_mut() {
                            if k.is_empty() {
                                style.remove(key);
                            } else {
                                style.insert(key.into(), json!(k));
                            }
                        }
                    });
                    ui.close();
                    break;
                }
            }
        });
    }
    pub(super) fn link_notes(&mut self, ui: &mut Ui) {
        for i in 0..self.work.doc.links.len() {
            let link = &self.work.doc.links[i];
            let id = self.work.doc.topics[self.selected].id();
            let other = if link["from"] == id {
                &link["to"]
            } else if link["to"] == id {
                &link["from"]
            } else {
                continue;
            };
            let Some(t) = self.work.doc.topics.iter().find(|t| other == t.id()) else {
                continue;
            };
            let mut text = link["label"].as_str().unwrap_or_default().to_owned();
            if ui.link(format!("Link · {}…", t.title)).clicked() {
                self.tool_open("Relationship", i);
            }
            if ui
                .add(
                    egui::TextEdit::singleline(&mut text)
                        .id_salt(("link note", i))
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                self.snapshot();
                self.work.doc.links[i]["label"] = json!(text);
            }
        }
    }
    pub(super) fn levels(&mut self, ui: &mut Ui) {
        let mut levels = self
            .work
            .doc
            .style
            .get("levels")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let deepest = self
            .work
            .doc
            .topics
            .iter()
            .map(|t| t.depth)
            .max()
            .unwrap_or(0);
        let last = levels
            .keys()
            .filter_map(|key| key.parse::<usize>().ok())
            .filter(|&d| d <= 256)
            .max()
            .unwrap_or(0)
            .max(deepest.saturating_add(1).min(256))
            .max(9)
            .max(self.level);
        let level_label = |level| {
            if level == 0 {
                "Root".into()
            } else {
                format!("Level {level}")
            }
        };
        let mut changed = false;
        ui.strong("Level presets");
        ui.horizontal_wrapped(|ui| {
            for (name, sizes, shapes) in PRESETS {
                if ui.button(name).clicked() {
                    for d in 0usize..=last {
                        let i = d.min(3);
                        let mut row = levels
                            .get(&d.to_string())
                            .and_then(Value::as_object)
                            .cloned()
                            .unwrap_or_default();
                        row.insert("shape".into(), json!(shapes[i]));
                        row.insert("fontSize".into(), json!(sizes[i]));
                        levels.insert(d.to_string(), Value::Object(row));
                    }
                    changed = true;
                }
            }
        });
        ui.separator();
        egui::ComboBox::from_id_salt("map style level")
            .selected_text(level_label(self.level))
            .show_ui(ui, |ui| {
                for i in 0..=last {
                    ui.selectable_value(&mut self.level, i, level_label(i));
                }
            });
        ui.add_space(6.);
        let key = self.level.to_string();
        let mut row = levels
            .get(&key)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_else(Map::new);
        changed |= picker(ui, &mut row, "shape", "Shape", SHAPES);
        let mut size = row
            .get("fontSize")
            .and_then(Value::as_f64)
            .unwrap_or([23., 16., 15.][self.level.min(2)]);
        if ui
            .add(egui::Slider::new(&mut size, 9.0..=44.0).text("Font size"))
            .changed()
        {
            row.insert("fontSize".into(), json!(size));
            changed = true;
        }
        if self.level != 0 {
            changed |= picker(ui, &mut row, "connector", "Connector", CONNECTORS);
        }
        for (key, label) in [
            ("fill", "Fill"),
            ("textColor", "Text"),
            ("stroke", "Branch"),
        ] {
            ui.horizontal(|ui| {
                let mut color = row
                    .get(key)
                    .map(|v| canvas::color(v, Color32::GRAY))
                    .unwrap_or(Color32::GRAY);
                if ui.color_edit_button_srgba(&mut color).changed() {
                    row.insert(key.into(), json!(canvas::hex(color)));
                    changed = true;
                }
                ui.label(label);
            });
        }
        if ui.button("Reset level").clicked() {
            row.clear();
            changed = true;
        }
        if changed {
            self.snapshot();
            if row.is_empty() {
                levels.remove(&key);
            } else {
                levels.insert(key, Value::Object(row));
            }
            self.work
                .doc
                .style
                .insert("levels".into(), Value::Object(levels));
        }
    }
    pub(super) fn show_depth(&mut self, limit: usize) {
        self.commit();
        self.snapshot();
        self.focus = 0;
        self.view.fit = true;
        self.selected = 0;
        let topics = &mut self.work.doc.topics;
        for i in 0..topics.len() {
            let depth = topics[i].depth;
            if depth == limit && topics.get(i + 1).is_some_and(|t| t.depth > depth) {
                topics[i].fields.insert("folded".into(), json!(true));
            } else {
                topics[i].fields.remove("folded");
            }
        }
    }
}
