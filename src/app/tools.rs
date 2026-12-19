use super::*;
use crate::drawing::packages;
use std::sync::mpsc;

pub(super) struct Packages {
    task: Option<mpsc::Receiver<Result<String, String>>>,
    result: Option<Result<String, String>>,
}
impl Packages {
    pub fn load(ctx: egui::Context) -> Self {
        let mut state = Self {
            task: None,
            result: None,
        };
        state.start(ctx, None);
        state
    }
    fn start(&mut self, ctx: egui::Context, header: Option<String>) {
        let (tx, rx) = mpsc::channel();
        self.task = Some(rx);
        self.result = None;
        std::thread::spawn(move || {
            let result = match header {
                Some(text) => packages::install(&text),
                None => {
                    packages::restore();
                    Ok(String::new())
                }
            };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.task else { return false };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err("Package worker stopped".into()),
        };
        self.task = None;
        let refresh = result.is_ok();
        self.result = Some(result);
        refresh
    }
    fn ui(&mut self, ui: &mut Ui, header: &str) {
        if self.task.is_some() {
            ui.spinner();
            return;
        }
        if ui.button("Install packages").clicked() {
            self.start(ui.ctx().clone(), Some(header.to_owned()));
        }
        match &self.result {
            Some(Ok(s)) if !s.is_empty() => {
                ui.label(s);
            }
            Some(Err(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            _ => {}
        }
    }
}
#[derive(Default)]
pub(super) struct Tools {
    pub open: Option<&'static str>,
    data: Value,
    a: String,
    b: String,
    index: usize,
    back: Vec<String>,
    forward: Vec<String>,
    pub fit: bool,
    pub bend: Option<usize>,
    pub unlock: Option<PathBuf>,
    loading: Option<std::sync::mpsc::Receiver<Result<Workspace, String>>>,
    #[cfg(not(target_os = "android"))]
    preview: Option<tempfile::TempDir>,
}
fn flag(ui: &mut Ui, data: &mut Value, key: &str, label: &str) {
    let mut on = data[key] == true;
    if ui.checkbox(&mut on, label).changed() {
        data[key] = json!(on);
    }
}
fn choose(ui: &mut Ui, data: &mut Value, key: &str, label: &str, choices: &[(&str, &str)]) {
    if let Some(v) = levels::choose(ui, label, choices, data[key].as_str().unwrap_or_default()) {
        if v.is_empty() {
            if let Some(obj) = data.as_object_mut() {
                obj.remove(key);
            }
        } else {
            data[key] = json!(v);
        }
    }
}
fn color(ui: &mut Ui, icons: &mut Icons, data: &mut Value, key: &str, label: &str) {
    ui.horizontal(|ui| {
        let mut c = canvas::color(&data[key], Color32::from_rgb(100, 137, 121));
        if ui.color_edit_button_srgba(&mut c).changed() {
            data[key] = json!(canvas::hex(c));
        }
        ui.label(label);
        if !data[key].is_null() && tool(ui, icons, "x", "Clear color", false, 22.) {
            data.as_object_mut().unwrap().remove(key);
        }
    });
}
fn string(ui: &mut Ui, v: &mut Value, key: &str, label: &str) {
    ui.label(label);
    let mut text = v[key].as_str().unwrap_or_default().to_string();
    if modal_field(ui, egui::TextEdit::singleline(&mut text)).changed() {
        v[key] = json!(text);
    }
}
fn number(
    ui: &mut Ui,
    v: &mut Value,
    key: &str,
    label: &str,
    default: f64,
    range: std::ops::RangeInclusive<f64>,
) {
    let mut x = v[key].as_f64().unwrap_or(default);
    if ui
        .add(egui::Slider::new(&mut x, range).text(label))
        .changed()
    {
        v[key] = json!(x);
    }
}
fn rule(ui: &mut Ui, icons: &mut Icons, v: &mut Value, d: &Document) {
    string(ui, v, "when", "Query");
    let count = d
        .topics
        .iter()
        .filter(|t| canvas::matches(t, v["when"].as_str().unwrap_or_default()))
        .count();
    ui.weak(format!("{count} matches"));
    let set = &mut v["set"];
    if !set.is_object() {
        *set = json!({});
    }
    choose(ui, set, "shape", "Shape", levels::SHAPES);
    color(ui, icons, set, "fill", "Fill");
    color(ui, icons, set, "textColor", "Text");
    number(ui, set, "fontScale", "Font scale", 1., 0.5..=3.);
    ui.horizontal_wrapped(|ui| {
        for (k, l) in [
            ("bold", "Bold"),
            ("italic", "Italic"),
            ("underline", "Underline"),
            ("strike", "Strike"),
        ] {
            flag(ui, set, k, l);
        }
    });
}
fn edge(ui: &mut Ui, icons: &mut Icons, v: &mut Value) {
    string(ui, v, "label", "Connector note");
    choose(
        ui,
        v,
        "route",
        "Route",
        &[
            ("curved", "Curved"),
            ("straight", "Straight"),
            ("angled", "Right angle"),
        ],
    );
    for (key, label) in [("start", "Start"), ("end", "End")] {
        choose(
            ui,
            v,
            key,
            label,
            &[("none", "None"), ("arrow", "Arrow"), ("ball", "Ball")],
        );
    }
    flag(ui, v, "dashed", "Dashed");
    color(ui, icons, v, "color", "Line");
    number(ui, v, "width", "Width", 1.5, 0.5..=8.);
    ui.horizontal(|ui| {
        if ui.button("Reverse").clicked() {
            let a = v["from"].take();
            v["from"] = v["to"].take();
            v["to"] = a;
        }
        if ui.button("Reset bend").clicked() {
            v["bend"] = Value::Null;
        }
    });
}
impl BigThoughts {
    pub(super) fn tool_open(&mut self, kind: &'static str, index: usize) {
        self.commit();
        let d = &self.work.doc;
        self.tools.open = Some(kind);
        self.tools.index = index;
        self.tools.a = String::new();
        self.tools.b = String::new();
        self.tools.data = match kind {
            "Document settings" => {
                self.packages.result = None;
                let (latex, typst) = crate::preamble::sources(&self.work);
                self.tools.a = latex.to_owned();
                self.tools.b = typst.to_owned();
                json!({})
            }
            "Hyperlink" => {
                self.tools.a = d.topics[self.selected]
                    .string("link")
                    .unwrap_or_default()
                    .into();
                json!({})
            }
            "Relationship" => d.links[index].clone(),
            "Filter" => d
                .style
                .get("filter")
                .filter(|v| v.is_object())
                .cloned()
                .unwrap_or(json!({})),
            "Slides" | "Rules" => d
                .style
                .get(&kind.to_lowercase())
                .filter(|v| v.is_array())
                .cloned()
                .unwrap_or(json!([])),
            _ => json!({}),
        };
    }
    fn resolve_address(&self, address: &str) -> Option<(usize, usize)> {
        let path = address.strip_prefix('#')?;
        let (page, topic) = path.split_once('/').unwrap_or((self.work.pages.id(), path));
        let index = self.work.pages.find(page)?;
        let doc = self.work.pages.get(&self.work.doc, index)?;
        Some((index, doc.topics.iter().position(|t| t.id() == topic)?))
    }
    pub(super) fn set_hyperlink(&mut self, address: &str) {
        let address = address.trim();
        // Keep local links in the original #topic form for branch remapping.
        let local = address
            .strip_prefix('#')
            .and_then(|a| a.split_once('/'))
            .filter(|(page, _)| *page == self.work.pages.id())
            .map(|(_, id)| format!("#{id}"));
        let address = local.as_deref().unwrap_or(address);
        if self
            .selected_indices()
            .iter()
            .all(|&i| self.work.doc.topics[i].string("link").unwrap_or_default() == address)
        {
            return;
        }
        self.edit_selected(|t| {
            if address.strip_prefix('#') == Some(t.id()) {
                return;
            }
            if address.is_empty() {
                t.fields.remove("link");
            } else {
                t.fields.insert("link".into(), json!(address));
            }
        });
    }
    pub(super) fn history_jump(&mut self, back: bool, ctx: &egui::Context) {
        while let Some(address) = if back {
            self.tools.back.pop()
        } else {
            self.tools.forward.pop()
        } {
            if let Some((page, topic)) = self.resolve_address(&address) {
                let current = self.topic_address(self.selected);
                if back {
                    self.tools.forward.push(current);
                } else {
                    self.tools.back.push(current);
                }
                self.turn_page(page, ctx);
                self.jump_to(topic);
                break;
            }
        }
    }
    pub(super) fn go_internal(&mut self, address: &str, ctx: &egui::Context) {
        if let Some((page, topic)) = self.resolve_address(address) {
            self.tools.back.push(self.topic_address(self.selected));
            self.tools.forward.clear();
            self.turn_page(page, ctx);
            self.jump_to(topic);
        } else {
            self.notice = Some("Topic not found".into());
        }
    }
    #[cfg(not(target_os = "android"))]
    pub(super) fn print_preview(&mut self) {
        self.commit();
        let run = || -> Result<tempfile::TempDir, String> {
            let dir = crate::project::scratch().map_err(|e| e.to_string())?;
            let file = dir.path().join("BigThoughts.pdf");
            crate::export::save(&self.work, &file, "pdf", None)?;
            open::that_detached(&file).map_err(|e| e.to_string())?;
            Ok(dir)
        };
        match run() {
            Ok(dir) => self.tools.preview = Some(dir),
            Err(e) => self.notice = Some(e),
        }
    }
    fn password_ui(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.tools.loading {
            egui::Modal::new(egui::Id::unique("map-unlock")).show(ctx, |ui| {
                ui.spinner();
            });
            let result = match rx.try_recv() {
                Ok(w) => w,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(80));
                    return;
                }
                Err(_) => Err("Unable to unlock map".into()),
            };
            self.tools.open = None;
            self.tools.loading = None;
            #[cfg(not(target_os = "android"))]
            if let Ok(work) = &result {
                self.recent.remember(work.reopen_path());
            }
            self.load_result(result, ctx);
            ctx.request_repaint();
            return;
        }
        let unlock = self.tools.unlock.is_some();
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut remove = false;
        let mut apply = false;
        egui::Modal::new(egui::Id::unique("map-password")).show(ctx, |ui| {
            ui.heading(if unlock { "Unlock map" } else { "Set password" });
            modal_field(
                ui,
                egui::TextEdit::singleline(&mut self.tools.a)
                    .password(true)
                    .hint_text("Password"),
            );
            if !unlock {
                ui.add(
                    egui::TextEdit::singleline(&mut self.tools.b)
                        .password(true)
                        .hint_text("Confirm password"),
                );
            }
            modal_actions(ui, |ui| {
                let valid = !self.tools.a.is_empty() && (unlock || self.tools.a == self.tools.b);
                apply = ui
                    .add_enabled(
                        valid,
                        egui::Button::new(if unlock { "Unlock" } else { "Save" }),
                    )
                    .clicked()
                    || (valid && ctx.input(|i| i.key_pressed(Key::Enter)));
                remove = !unlock
                    && self.work.password.is_some()
                    && ui.button("Remove password").clicked();
                close |= ui.button("Cancel").clicked();
            });
        });
        if close || apply || remove {
            self.tools.open = None;
            let password = std::mem::take(&mut self.tools.a);
            self.tools.b = String::new();
            let path = self.tools.unlock.take();
            if !close {
                if let Some(path) = path {
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.tools.open = Some("Password");
                    self.tools.loading = Some(rx);
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(Workspace::unlock(&path, password));
                        ctx.request_repaint();
                    });
                } else {
                    self.work.password = if remove {
                        None
                    } else {
                        Some(age::secrecy::SecretString::from(password))
                    };
                    self.mark_dirty();
                    self.save(false);
                }
            }
        }
    }
    pub(super) fn tools_ui(&mut self, ctx: &egui::Context) {
        let Some(kind) = self.tools.open else { return };
        if kind == "Password" {
            return self.password_ui(ctx);
        }
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut apply = false;
        let mut remove = false;
        let mut play = false;
        let mut pick_link = false;
        let Tools {
            data: v,
            a,
            b,
            index,
            ..
        } = &mut self.tools;
        let d = &self.work.doc;
        egui::Modal::new(egui::Id::unique(("map tool", kind))).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.).clamp(195., 440.));
            ui.heading(kind);
            egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 160.).max(90.))
                .show(ui, |ui| match kind {
                    "Document settings" => {
                        ui.label("LaTeX preamble");
                        modal_field(
                            ui,
                            egui::TextEdit::multiline(a)
                                .code_editor()
                                .desired_rows(5)
                                .desired_width(f32::INFINITY)
                                .char_limit(crate::preamble::LIMIT),
                        );
                        ui.label("Typst preamble");
                        if ui
                            .add(
                                egui::TextEdit::multiline(b)
                                    .code_editor()
                                    .desired_rows(5)
                                    .desired_width(f32::INFINITY)
                                    .char_limit(crate::preamble::LIMIT),
                            )
                            .changed()
                        {
                            self.packages.result = None;
                        }
                        self.packages.ui(ui, b);
                    }
                    "Hyperlink" => {
                        let field = modal_field(
                            ui,
                            egui::TextEdit::singleline(a).desired_width(f32::INFINITY),
                        );
                        apply = field.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter));
                        pick_link = ui.button("Internal link").clicked();
                    }
                    "Relationship" => {
                        edge(ui, &mut self.icons, v);
                        if ui.button("Delete relationship").clicked() {
                            remove = true;
                            apply = true;
                        }
                    }
                    "Filter" => {
                        string(ui, v, "query", "Query");
                        flag(ui, v, "completed", "Hide completed tasks");
                        flag(ui, v, "callouts", "Hide callouts");
                        flag(ui, v, "adornments", "Hide adornments");
                        if ui.button("Clear").clicked() {
                            *v = json!({});
                        }
                    }
                    "Find and replace" => {
                        ui.label("Find");
                        modal_field(ui, egui::TextEdit::singleline(a));
                        ui.label("Replace with");
                        ui.text_edit_singleline(b);
                        flag(ui, v, "notes", "Include notes");
                        flag(ui, v, "branch", "Selected branch only");
                    }
                    "Rules" | "Slides" => {
                        let rules = kind == "Rules";
                        let entries = v.as_array_mut().unwrap();
                        let mut delete = None;
                        let mut swap = None;
                        for (i, item) in entries.iter().enumerate() {
                            let name = if rules {
                                item["when"].as_str()
                            } else {
                                d.topics
                                    .iter()
                                    .find(|t| item == t.id())
                                    .map(|t| t.title.as_str())
                            }
                            .unwrap_or("—");
                            ui.horizontal(|ui| {
                                if tool(ui, &mut self.icons, "arrow-up", "Move up", false, 22.)
                                    && i > 0
                                {
                                    swap = Some((i, i - 1));
                                }
                                if tool(ui, &mut self.icons, "arrow-down", "Move down", false, 22.)
                                    && i + 1 < entries.len()
                                {
                                    swap = Some((i, i + 1));
                                }
                                if tool(ui, &mut self.icons, "x", "Remove", false, 22.) {
                                    delete = Some(i);
                                }
                                ui.selectable_value(index, i, format!("{}. {name}", i + 1));
                            });
                        }
                        if let Some(i) = delete {
                            entries.remove(i);
                            *index = index.saturating_sub(1);
                        } else if let Some((i, j)) = swap {
                            entries.swap(i, j);
                            *index = j;
                        }
                        if ui
                            .button(if rules {
                                "New rule"
                            } else {
                                "Add selected branch"
                            })
                            .clicked()
                        {
                            *index = entries.len();
                            entries.push(if rules {
                                json!({"when":"priority=2","set":{"bold":true}})
                            } else {
                                json!(d.topics[self.selected].id())
                            });
                        }
                        if rules {
                            if let Some(item) = entries.get_mut(*index) {
                                if !item.is_object() {
                                    *item = json!({});
                                }
                                ui.separator();
                                rule(ui, &mut self.icons, item, d);
                            }
                        } else if !entries.is_empty() && ui.button("Present").clicked() {
                            play = true;
                            apply = true;
                        }
                    }
                    _ => {}
                });
            ui.separator();
            modal_actions(ui, |ui| {
                if ui
                    .add_enabled(
                        kind != "Find and replace" || !a.is_empty(),
                        egui::Button::new(if kind == "Find and replace" {
                            "Replace all"
                        } else {
                            "Apply"
                        }),
                    )
                    .clicked()
                {
                    apply = true;
                }
                close |= ui.button("Cancel").clicked();
            });
        });
        if pick_link {
            self.start_jump_link(true);
            close = true;
        } else if apply && kind == "Document settings" {
            if crate::preamble::sources(&self.work) != (a.as_str(), b.as_str()) {
                crate::preamble::store(&mut self.work, a, b);
                crate::preamble::activate(&self.work);
                self.layout_cache = None;
                self.scene_cache = None;
                self.mark_dirty();
            }
            close = true;
        } else if apply && kind == "Hyperlink" {
            let address = std::mem::take(a);
            self.set_hyperlink(&address);
            close = true;
        } else if apply {
            let (value, i, a, b) = (v.take(), *index, std::mem::take(a), std::mem::take(b));
            self.snapshot();
            let d = &mut self.work.doc;
            match kind {
                "Relationship" => {
                    if remove {
                        d.links.remove(i);
                    } else {
                        d.links[i] = value;
                    }
                }
                "Find and replace" => {
                    let start = if value["branch"] == true {
                        self.selected
                    } else {
                        0
                    };
                    let end = d.branch_end(start);
                    let mut ids = HashSet::new();
                    for t in &mut d.topics[start..end] {
                        t.title = t.title.replace(&a, &b);
                        ids.insert(t.id().to_string());
                    }
                    if value["notes"] == true {
                        for n in &mut d.notes {
                            if ids.contains(&n.id) {
                                n.body = n.body.replace(&a, &b);
                            }
                        }
                    }
                }
                _ => {
                    let key = kind.to_lowercase();
                    if value == json!({}) || value == json!([]) {
                        d.style.remove(&key);
                    } else {
                        d.style.insert(key, value);
                    }
                    if kind == "Filter" {
                        self.view.fit = true;
                        self.selected = self.focus;
                    }
                }
            }
            if play {
                self.present_saved();
            }
            close = true;
        }
        if close {
            self.tools.open = None;
            ctx.request_repaint();
        }
    }
    pub(super) fn extra_view(&mut self, ui: &mut Ui) {
        for (name, kind) in [
            ("Find and replace…", "Find and replace"),
            ("Filter…", "Filter"),
            ("Conditional formatting…", "Rules"),
            ("Slides…", "Slides"),
        ] {
            if ui.button(name).clicked() {
                ui.close();
                self.tool_open(kind, 0);
            }
        }
        if ui.button("Fit selection").clicked() {
            ui.close();
            self.tools.fit = true;
        }
        ui.horizontal(|ui| {
            for (name, back) in [("Back", true), ("Forward", false)] {
                if ui.button(name).clicked() {
                    ui.close();
                    self.history_jump(back, ui.ctx());
                }
            }
        });
    }
}
