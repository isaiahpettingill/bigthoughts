use super::*;

fn joined(value: Option<&Value>) -> String {
    match value {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}
fn list(s: &str) -> Value {
    json!(
        s.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
    )
}
impl BigThoughts {
    pub(super) fn task_stats(
        &self,
        i: usize,
    ) -> (
        usize,
        u64,
        std::collections::BTreeMap<String, f64>,
        std::collections::BTreeMap<String, f64>,
    ) {
        let mut progress = 0;
        let mut count = 0;
        let mut costs = std::collections::BTreeMap::new();
        let mut efforts = std::collections::BTreeMap::new();
        for t in &self.work.doc.topics[i + 1..self.work.doc.branch_end(i)] {
            let task = t.fields.get("task");
            if task.is_some_and(|v| v["rollup"] == true) || t.checked.is_none() && task.is_none() {
                continue;
            }
            count += 1;
            progress += task
                .and_then(|v| v["progress"].as_u64())
                .unwrap_or(if t.checked == Some(true) { 100 } else { 0 })
                .min(100);
            if let Some(v) = task {
                for (key, totals) in [("effort", &mut efforts), ("cost", &mut costs)] {
                    let raw = v[key].as_str().unwrap_or_default().trim();
                    let num = raw.trim_end_matches(|c: char| c.is_alphabetic()).trim_end();
                    if let Ok(n) = num.parse::<f64>()
                        && n.is_finite()
                        && n >= 0.
                    {
                        let unit = if key == "cost" {
                            v["currency"].as_str().unwrap_or_default()
                        } else {
                            raw[num.len()..].trim()
                        };
                        *totals.entry(unit.to_string()).or_insert(0.) += n;
                    }
                }
            }
        }
        (count, progress / (count.max(1) as u64), costs, efforts)
    }
    pub(super) fn toggle_task(&mut self, i: usize) {
        if self.work.doc.topics[i]
            .fields
            .get("task")
            .is_some_and(|v| v["rollup"] == true)
        {
            return;
        }
        self.commit();
        let done = self.work.doc.topics[i].checked != Some(true);
        if !self.is_selected(i) {
            self.select(i);
        }
        self.edit_selected(|t| {
            if t.fields.get("task").is_some_and(|v| v["rollup"] == true) {
                return;
            }
            t.checked = Some(done);
            if let Some(task) = t.fields.get_mut("task").and_then(Value::as_object_mut)
                && task.contains_key("progress")
            {
                task.insert("progress".into(), json!(if done { 100 } else { 0 }));
            }
        });
    }
    pub(super) fn tasks_ui(&mut self, ui: &mut Ui) {
        let i = self.selected;
        let t = &self.work.doc.topics[i];
        let id = t.id().to_owned();
        let mut tags = joined(t.fields.get("tags"));
        let mut task = t
            .fields
            .get("task")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut due = task
            .get("due")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut who = joined(task.get("resources"));
        let mut priority = task
            .get("priority")
            .and_then(Value::as_u64)
            .unwrap_or_default();
        let mut progress = task
            .get("progress")
            .and_then(Value::as_u64)
            .unwrap_or(if t.checked == Some(true) { 100 } else { 0 });
        let mut enabled = t.checked.is_some() || !task.is_empty();
        let mut changed = false;
        let mut tags_changed = false;
        ui.strong(&t.title);
        ui.push_id(&id, |ui| {
            // Keep partially typed comma-separated values intact until focus leaves.
            let input = |ui: &mut Ui, name: &str, text: &mut String| {
                ui.label(name);
                let key = ui.make_persistent_id(name);
                let mut value = ui
                    .data_mut(|d| d.get_temp::<String>(key))
                    .unwrap_or_else(|| text.clone());
                let r = ui.add(egui::TextEdit::singleline(&mut value).desired_width(f32::INFINITY));
                if r.has_focus() {
                    ui.data_mut(|d| d.insert_temp(key, value.clone()));
                } else {
                    ui.data_mut(|d| d.remove::<String>(key));
                }
                if r.changed() {
                    *text = value;
                }
                r.changed()
            };
            tags_changed = input(ui, "Tags", &mut tags);
            changed |= ui.checkbox(&mut enabled, "Task").changed();
            if enabled {
                let mut rollup = task.get("rollup") == Some(&json!(true));
                if ui.checkbox(&mut rollup, "Roll up descendants").changed() {
                    task.insert("rollup".into(), json!(rollup));
                    changed = true;
                }
                if rollup {
                    let (count, p, costs, efforts) = self.task_stats(i);
                    ui.label(format!("{count} tasks · {p}%"));
                    for (key, data) in [("Cost", costs), ("Effort", efforts)] {
                        for (unit, n) in data {
                            ui.label(format!("{key}: {n:.2} {unit}"));
                        }
                    }
                }
                for (key, label) in [
                    ("start", "Start"),
                    ("effort", "Effort"),
                    ("cost", "Cost"),
                    ("currency", "Currency"),
                ] {
                    let mut val = task
                        .get(key)
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned();
                    if input(ui, label, &mut val) {
                        if val.is_empty() {
                            task.remove(key);
                        } else {
                            task.insert(key.into(), json!(val));
                        }
                        changed = true;
                    }
                }
                if input(ui, "Due", &mut due) {
                    if due.is_empty() {
                        task.remove("due");
                    } else {
                        task.insert("due".into(), json!(due));
                    }
                    changed = true;
                }
                if input(ui, "Resources", &mut who) {
                    if who.is_empty() {
                        task.remove("resources");
                    } else {
                        task.insert("resources".into(), list(&who));
                    }
                    changed = true;
                }
                if ui
                    .add(egui::Slider::new(&mut priority, 0..=5).text("Priority"))
                    .changed()
                {
                    if priority == 0 {
                        task.remove("priority");
                    } else {
                        task.insert("priority".into(), json!(priority));
                    }
                    changed = true;
                }
                if !rollup
                    && ui
                        .add(
                            egui::Slider::new(&mut progress, 0..=100)
                                .suffix("%")
                                .text("Progress"),
                        )
                        .changed()
                {
                    task.insert("progress".into(), json!(progress));
                    changed = true;
                }
            }
        });
        if changed || tags_changed {
            let before = t
                .fields
                .get("task")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            self.edit_selected(|t| {
                if tags_changed {
                    if tags.is_empty() {
                        t.fields.remove("tags");
                    } else {
                        t.fields.insert("tags".into(), list(&tags));
                    }
                }
                if changed {
                    if enabled {
                        if task.get("progress") != before.get("progress") || t.checked.is_none() {
                            t.checked = Some(progress >= 100);
                        }
                        branches::patch_properties(t, "task", &before, &task);
                    } else {
                        t.checked = None;
                        t.fields.remove("task");
                    }
                }
            });
        }
        ui.separator();
        let mut jump = None;
        let mut toggle = None;
        for (j, t) in self.work.doc.topics.iter().enumerate() {
            if t.checked.is_none() && !t.fields.contains_key("task") {
                continue;
            }
            ui.horizontal(|ui| {
                let mut done = t.checked == Some(true);
                if ui.checkbox(&mut done, "").changed() {
                    toggle = Some(j);
                }
                if ui.selectable_label(j == self.selected, &t.title).clicked() {
                    jump = Some(j);
                }
                if let Some(s) = t.fields.get("task").and_then(|v| v["due"].as_str()) {
                    ui.weak(s);
                }
            });
        }
        if let Some(j) = toggle {
            self.toggle_task(j);
        }
        if let Some(j) = jump {
            self.jump_to(j);
        }
    }
}
