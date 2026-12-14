use super::placement::{Slot, match_side, parent};
use super::*;
use crate::document::Topic;
fn clear_position(t: &mut Topic) {
    for k in [
        "pinned",
        "pos",
        "posSide",
        "side",
        "sideLocked",
        "reverseSide",
        "frozen",
    ] {
        t.fields.remove(k);
    }
}
fn move_to(d: &mut Document, i: usize, slot: Slot, sides: Option<(f32, f32)>) -> usize {
    let end = d.branch_end(i);
    let old_depth = d.topics[i].depth;
    let changed_parent = parent(d, i) != slot.parent;
    let mut branch: Vec<_> = d.topics.drain(i..end).collect();
    let adjust = |index| {
        if index >= end {
            index - branch.len()
        } else {
            index
        }
    };
    let at = adjust(slot.at);
    let parent = adjust(slot.parent);
    for t in &mut branch {
        t.depth = t.depth - old_depth + slot.depth;
    }
    let root = &mut branch[0];
    clear_position(root);
    root.fields.remove("kind");
    if changed_parent {
        root.fields.remove("group");
    }
    if let Some((side, parent_side)) = sides {
        match_side(root, side, parent_side);
    }
    d.topics[parent].fields.remove("folded");
    d.topics.splice(at..at, branch);
    at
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
fn promote(d: &mut Document, i: usize, visible_side: Option<f32>) {
    let end = d.branch_end(i);
    let depth = d.topics[i].depth;
    let removed = &d.topics[i];
    let reverse = removed.fields.get("reverseSide") == Some(&Value::Bool(true));
    let side = visible_side.or_else(|| {
        removed
            .string("side")
            .map(|v| if v == "left" { -1. } else { 1. })
    });
    for t in &mut d.topics[i + 1..end] {
        t.depth -= 1;
        if t.depth == depth {
            let child_reversed = t.fields.get("reverseSide") == Some(&Value::Bool(true));
            clear_position(t);
            if depth == 1 {
                if let Some(side) = side {
                    match_side(t, if child_reversed { -side } else { side }, 1.);
                }
            } else if reverse != child_reversed {
                t.fields.insert("reverseSide".into(), true.into());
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
    pub(super) fn move_topic(&mut self, i: usize, slot: Slot, sides: Option<(f32, f32)>) {
        self.snapshot();
        self.selected = move_to(&mut self.work.doc, i, slot, sides);
        self.focus = 0;
        self.link_from = None;
        self.reveal = true;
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
        let side = (cmd == "Delete topic" && d.topics[i].depth == 1)
            .then(|| {
                self.map_layout(0)
                    .nodes
                    .into_iter()
                    .find(|n| n.i == i)
                    .map(|n| n.side)
            })
            .flatten();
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
                promote(d, i, side);
                self.focus = 0;
                self.link_from = None;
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
            for name in ["Insert parent", "Boundary", "Group", "Ungroup", "Summary"] {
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
    fn drop_as_sibling_skips_target_descendants_and_keeps_side() {
        let mut d = Document::new();
        for (depth, title) in [
            (1, "Moving"),
            (2, "Leaf"),
            (1, "Target"),
            (2, "Existing"),
            (1, "End"),
        ] {
            d.insert(d.topics.len(), depth, title);
        }
        let leaf = d.topics[2].id().to_owned();
        let slot = Placement::After.move_slot(&d, 1, 3).unwrap();
        assert_eq!(move_to(&mut d, 1, slot, Some((-1., 1.))), 3);
        assert_eq!(d.topics[2].title, "Existing");
        assert_eq!(d.topics[3].title, "Moving");
        assert_eq!(d.topics[3].string("side"), Some("left"));
        assert_eq!(d.topics[4].id(), leaf);
        assert_eq!(d.topics[4].depth, 2);
        let slot = Placement::Before.move_slot(&d, 3, 1).unwrap();
        assert_eq!(move_to(&mut d, 3, slot, Some((-1., 1.))), 1);
        assert_eq!(d.topics[2].id(), leaf);
        assert_eq!(d.topics[3].title, "Target");
    }

    #[test]
    fn only_the_deleted_topics_notes_and_relations_are_removed() {
        let mut d = Document::new();
        for (depth, title) in [
            (1, "Delete me"),
            (2, "Keep me"),
            (3, "Grandchild"),
            (1, "Other"),
        ] {
            d.insert(d.topics.len(), depth, title);
        }
        let gone = d.topics[1].id().to_owned();
        let kept = d.topics[2].id().to_owned();
        let other = d.topics[4].id().to_owned();
        for id in [&gone, &kept] {
            d.notes.push(document::Note {
                id: id.clone(),
                title: "Note".into(),
                body: "Content".into(),
            });
            d.links.push(json!({ "from": id, "to": other }));
        }
        promote(&mut d, 1, Some(-1.));
        assert_eq!(d.topics[1].id(), kept);
        assert_eq!(d.topics[1].string("side"), Some("left"));
        assert_eq!(d.topics[2].depth, 2);
        assert_eq!(d.notes.len(), 1);
        assert_eq!(d.notes[0].id, kept);
        assert_eq!(d.links.len(), 1);
        assert_eq!(d.links[0]["from"], kept);
    }

    #[test]
    fn moves_keep_ids_and_promote_children() {
        let mut d = Document::new();
        for (depth, name) in [(1, "B"), (2, "C"), (1, "A")] {
            d.insert(d.topics.len(), depth, name);
        }
        let id = d.topics[2].id().to_string();
        assert!(Placement::Child.move_slot(&d, 1, 2).is_none());
        let slot = Placement::Child.move_slot(&d, 1, 3).unwrap();
        assert_eq!(move_to(&mut d, 1, slot, None), 2);
        assert_eq!(d.topics[3].depth, 3);
        insert_parent(&mut d, 2);
        promote(&mut d, 2, None);
        assert_eq!(d.topics[3].id(), id);
        assert_eq!(d.topics[3].depth, 3);
    }
}
