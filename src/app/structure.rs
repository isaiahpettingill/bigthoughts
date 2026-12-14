use super::*;
use crate::document::Topic;
fn parent(d: &Document, i: usize) -> usize {
    (0..i)
        .rev()
        .find(|&p| d.topics[p].depth < d.topics[i].depth)
        .unwrap_or(0)
}
fn clear_position(t: &mut Topic) {
    for k in [
        "pinned",
        "pos",
        "posSide",
        "side",
        "sideLocked",
        "reverseSide",
    ] {
        t.fields.remove(k);
    }
}
fn move_to(d: &mut Document, i: usize, p: usize) -> Option<usize> {
    if i == 0 || p >= d.topics.len() || i >= d.topics.len() {
        return None;
    }
    let end = d.branch_end(i);
    if (i..end).contains(&p) {
        return None;
    }
    let old = d.topics[i].depth;
    let depth = d.topics[p].depth + 1;
    if d.topics[i..end].iter().any(|t| t.depth - old + depth > 256) {
        return None;
    }
    let mut branch: Vec<_> = d.topics.drain(i..end).collect();
    for t in &mut branch {
        t.depth = t.depth - old + depth;
    }
    clear_position(&mut branch[0]);
    branch[0].fields.remove("kind");
    let p = if p >= end { p - (end - i) } else { p };
    d.topics[p].fields.remove("folded");
    let at = d.branch_end(p);
    d.topics.splice(at..at, branch);
    Some(at)
}
fn insert_parent(d: &mut Document, i: usize) {
    let end = d.branch_end(i);
    let depth = d.topics[i].depth;
    for t in &mut d.topics[i..end] {
        t.depth += 1;
    }
    d.insert(i, depth, "");
    for key in [
        "side",
        "pos",
        "posSide",
        "pinned",
        "sideLocked",
        "reverseSide",
    ] {
        if let Some(v) = d.topics[i + 1].fields.remove(key) {
            d.topics[i].fields.insert(key.into(), v);
        }
    }
}
fn promote(d: &mut Document, i: usize) {
    let end = d.branch_end(i);
    let depth = d.topics[i].depth;
    let side = d.topics[i].fields.get("side").cloned();
    for t in &mut d.topics[i + 1..end] {
        t.depth -= 1;
        if t.depth == depth {
            clear_position(t);
            if let Some(v) = &side {
                t.fields.insert("side".into(), v.clone());
            }
        }
    }
    let t = d.topics.remove(i);
    d.notes.retain(|n| n.id != t.id());
    d.links.retain(|l| l["from"] != t.id() && l["to"] != t.id());
}
fn sort(d: &mut Document, i: usize, by: &str) {
    let end = d.branch_end(i);
    let mut branches = Vec::new();
    let mut start = i + 1;
    while start < end {
        let next = d.branch_end(start);
        branches.push(d.topics[start..next].to_vec());
        start = next;
    }
    branches.sort_by_cached_key(|b| {
        let t = &b[0];
        let v = t.fields.get("task").and_then(|x| x.get(by));
        (
            by != "title" && v.is_none(),
            v.map_or_else(|| t.title.to_lowercase(), Value::to_string),
        )
    });
    d.topics.splice(i + 1..end, branches.into_iter().flatten());
}
impl BigThoughts {
    pub(super) fn reparent(&mut self, i: usize, p: usize) {
        let d = &self.work.doc;
        if (i..d.branch_end(i)).contains(&p) {
            return;
        }
        self.snapshot();
        if let Some(at) = move_to(&mut self.work.doc, i, p) {
            self.focus = 0;
            self.selected = at;
            self.reveal = true;
            self.drag = None;
        }
    }
    pub(super) fn structure(&mut self, cmd: &str) {
        self.commit();
        let i = self.selected;
        if i == 0 && matches!(cmd, "Insert parent" | "Delete topic") {
            return;
        }
        let d = &self.work.doc;
        if cmd == "Insert parent" && d.topics[i..d.branch_end(i)].iter().any(|t| t.depth >= 256) {
            return;
        }
        let mut members: Vec<_> = d
            .topics
            .iter()
            .enumerate()
            .filter(|(j, t)| *j == i || self.extra.contains(t.id()))
            .map(|(j, _)| j)
            .collect();
        if matches!(cmd, "Group" | "Summary") {
            if members.len() < 2
                || members[0] == 0
                || members.iter().any(|&j| parent(d, j) != parent(d, i))
            {
                self.notice = Some("Select two or more siblings".into());
                return;
            }
            if cmd == "Summary" {
                let start = members[0];
                let end = *members.last().unwrap();
                members = (start..=end)
                    .filter(|&j| d.topics[j].depth == d.topics[i].depth)
                    .collect();
            }
        }
        self.snapshot();
        let d = &mut self.work.doc;
        match cmd {
            "Insert parent" => {
                insert_parent(d, i);
                self.draft = Some(Draft {
                    index: i,
                    text: String::new(),
                    begin: true,
                    created: true,
                });
            }
            "Delete topic" => {
                self.selected = parent(d, i);
                promote(d, i);
                self.focus = 0;
            }
            "Boundary" => {
                let fields = &mut d.topics[i].fields;
                let on = fields.get("boundary") != Some(&json!(true));
                fields.insert("boundary".into(), json!(on));
            }
            "Group" | "Summary" => {
                let ids: Vec<_> = members
                    .iter()
                    .map(|&j| d.topics[j].id().to_string())
                    .collect();
                if cmd == "Summary" {
                    let p = parent(d, i);
                    let at = d.branch_end(p);
                    d.insert(at, d.topics[i].depth, "");
                    let t = &mut d.topics[at];
                    t.fields.insert("kind".into(), json!("summary"));
                    t.fields.insert("members".into(), json!(ids));
                    t.fields.insert("style".into(), json!({"shape":"rounded"}));
                    self.selected = at;
                    self.draft = Some(Draft {
                        index: at,
                        text: String::new(),
                        begin: true,
                        created: true,
                    });
                } else {
                    let group = format!("g{:016x}", getrandom::u64().unwrap_or_default());
                    for j in members {
                        d.topics[j].fields.insert("group".into(), json!(group));
                    }
                }
            }
            "Ungroup" => {
                if let Some(g) = d.topics[i].string("group").map(str::to_owned) {
                    for t in &mut d.topics {
                        if t.string("group") == Some(g.as_str()) {
                            t.fields.remove("group");
                        }
                    }
                }
            }
            "title" | "priority" | "due" => sort(d, i, cmd),
            "decimal" | "letters" | "roman" | "off" => {
                if cmd == "off" {
                    d.topics[i].fields.remove("numbering");
                } else {
                    d.topics[i].fields.insert("numbering".into(), json!(cmd));
                }
            }
            _ => {}
        }
        self.reveal = true;
    }
    pub(super) fn structure_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Structure", |ui| {
            for name in [
                "Insert parent",
                "Delete topic",
                "Boundary",
                "Group",
                "Ungroup",
                "Summary",
            ] {
                if ui
                    .add_enabled(
                        self.selected != 0 || name == "Boundary",
                        egui::Button::new(name).shortcut_text(self.keys.label(name)),
                    )
                    .clicked()
                {
                    self.structure(name);
                    ui.close();
                }
            }
            ui.menu_button("Sort children", |ui| {
                for (key, name) in [
                    ("title", "Title"),
                    ("priority", "Priority"),
                    ("due", "Due date"),
                ] {
                    if ui.button(name).clicked() {
                        self.structure(key);
                        ui.close();
                    }
                }
            });
            ui.menu_button("Number descendants", |ui| {
                for (key, name) in [
                    ("decimal", "1.2.3"),
                    ("letters", "A.B.C"),
                    ("roman", "I.II.III"),
                    ("off", "Off"),
                ] {
                    if ui.button(name).clicked() {
                        self.structure(key);
                        ui.close();
                    }
                }
            });
        });
    }
    pub(super) fn move_group(&mut self, l: &Layout, i: usize, delta: Vec2) -> bool {
        let Some(group) = self.work.doc.topics[i].string("group").map(str::to_owned) else {
            return false;
        };
        for n in &l.nodes {
            let t = &mut self.work.doc.topics[n.i];
            if t.string("group") == Some(group.as_str())
                && let Some(p) = n.parent
            {
                let off = n.rect.center() - l.nodes[p].rect.center() + delta;
                t.fields.insert("pos".into(), json!([off.x, off.y]));
                t.fields.insert(
                    "posSide".into(),
                    json!(if l.nodes[p].side < 0. {
                        "left"
                    } else {
                        "right"
                    }),
                );
                t.fields.insert("pinned".into(), json!(true));
            }
        }
        self.selected = i;
        self.view.fit = false;
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moves_keep_ids_and_promote_children() {
        let mut d = Document::new();
        for (depth, name) in [(1, "B"), (2, "C"), (1, "A")] {
            d.insert(d.topics.len(), depth, name);
        }
        let id = d.topics[2].id().to_string();
        assert_eq!(move_to(&mut d, 1, 2), None);
        assert_eq!(move_to(&mut d, 1, 3), Some(2));
        assert_eq!(d.topics[3].depth, 3);
        insert_parent(&mut d, 2);
        promote(&mut d, 2);
        assert_eq!(d.topics[3].id(), id);
        assert_eq!(d.topics[3].depth, 3);
    }
}
