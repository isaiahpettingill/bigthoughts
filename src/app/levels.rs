use super::*;
use serde_json::Map;
const SHAPES: [(&str, &str); 5] = [
    ("rounded", "Rounded"),
    ("rectangle", "Rectangle"),
    ("pill", "Pill"),
    ("underline", "Underline"),
    ("none", "None"),
];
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
    pub(super) fn levels(&mut self, ui: &mut Ui) {
        let mut levels = self
            .work
            .doc
            .style
            .get("levels")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut changed = false;
        ui.strong("Level presets");
        ui.horizontal_wrapped(|ui| {
            for (name, sizes, shapes) in PRESETS {
                if ui.button(name).clicked() {
                    for d in 0usize..10 {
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
        ui.horizontal_wrapped(|ui| {
            for i in 0..10 {
                ui.selectable_value(&mut self.level, i, format!("{i}"));
            }
        });
        ui.add_space(6.);
        let key = self.level.to_string();
        let mut row = levels
            .get(&key)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_else(Map::new);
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
        ui.horizontal_wrapped(|ui| {
            for (k, label) in SHAPES {
                if ui
                    .selectable_label(row.get("shape").is_some_and(|s| s == k), label)
                    .clicked()
                {
                    row.insert("shape".into(), json!(k));
                    changed = true;
                }
            }
        });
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
