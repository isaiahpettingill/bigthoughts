use super::*;

fn direction(doc: &Document) -> &str {
    doc.style
        .get("layout")
        .and_then(|v| v["direction"].as_str())
        .unwrap_or("balanced")
}
fn automatic(doc: &Document) -> bool {
    doc.auto_balance()
}
fn branch(doc: &Document, i: usize) -> Option<usize> {
    (1..=i)
        .rev()
        .find(|&j| doc.topics[j].depth == 1)
        .filter(|&j| !matches!(doc.topics[j].string("kind"), Some("floating" | "callout")))
}
fn side_name(x: f32) -> &'static str {
    if x < 0. { "left" } else { "right" }
}

// Store preferences separately from explicit locks so that re-enabling automatic
// balancing can move previously automatic branches, but not user-assigned ones.
fn freeze(doc: &mut Document, layout: &Layout) {
    for n in layout.nodes.iter().filter(|n| n.parent == Some(0)) {
        let t = &mut doc.topics[n.i];
        if !t.fields.get("sideLocked").is_some_and(|v| v == true)
            && !matches!(t.string("kind"), Some("floating" | "callout" | "summary"))
            && t.string("side") != Some(side_name(n.side))
        {
            t.fields.insert("side".into(), json!(side_name(n.side)));
        }
    }
}
fn should_balance(doc: &Document, first_tier: bool) -> bool {
    first_tier
        && automatic(doc)
        && direction(doc) == "balanced"
        && doc.topics[0]
            .string("layoutMode")
            .or_else(|| doc.style.get("layout")?["mode"].as_str())
            .unwrap_or("horizontal")
            == "horizontal"
}
fn balance_branches(doc: &mut Document, layout: &Layout) {
    let mut loads = [0f32; 2];
    let mut original = loads;
    let mut free = Vec::new();
    for n in layout.nodes.iter().filter(|n| n.branch_span > 0.) {
        let t = &doc.topics[n.i];
        let side = usize::from(n.side > 0.);
        original[side] += n.branch_span;
        if ["pinned", "sideLocked"]
            .iter()
            .any(|k| t.fields.get(*k).is_some_and(|v| v == true))
        {
            loads[side] += n.branch_span;
        } else {
            free.push(n);
        }
    }
    free.sort_by(|a, b| b.branch_span.total_cmp(&a.branch_span));
    let mut changes = Vec::new();
    for n in free {
        let preferred = usize::from(n.side > 0.);
        let other = 1 - preferred;
        if loads[preferred] > loads[other] + 1. {
            changes.push(n);
            loads[other] += n.branch_span;
        } else {
            loads[preferred] += n.branch_span;
        }
    }
    if (loads[0] - loads[1]).abs() + 12. < (original[0] - original[1]).abs() {
        for n in changes {
            doc.topics[n.i]
                .fields
                .insert("side".into(), json!(side_name(-n.side)));
        }
    }
}
fn assign(doc: &mut Document, i: usize, key: &str) {
    // Moving a single branch out of a one-sided layout must not redistribute
    // its neighbors when the map switches back to two sides.
    if matches!(direction(doc), "left" | "right") {
        let original = direction(doc).to_owned();
        for t in doc.topics.iter_mut().filter(|t| t.depth == 1) {
            if !matches!(t.string("kind"), Some("floating" | "callout")) {
                t.fields.insert("side".into(), json!(original));
                t.fields.remove("sideLocked");
            }
        }
        doc.style.get_mut("layout").unwrap()["balanced"] = json!(false);
    }
    let f = &mut doc.topics[i].fields;
    f.remove("pinned");
    f.remove("pos");
    f.remove("posSide");
    f.remove("frozen");
    f.remove("reverseSide");
    if key == "auto" {
        f.remove("side");
        f.remove("sideLocked");
    } else {
        f.insert("side".into(), json!(key));
        f.insert("sideLocked".into(), true.into());
    }
    let layout = doc.style.entry("layout").or_insert_with(|| json!({}));
    if !layout.is_object() {
        *layout = json!({});
    }
    layout["direction"] = json!("balanced");
}

// Reorder whole subtrees, never just the parent. Other branches retain their sides.
fn move_branch(doc: &mut Document, layout: &Layout, i: usize, pos: Vec2) -> usize {
    let side = side_name(pos.x);
    let mut at = i;
    for n in layout
        .nodes
        .iter()
        .filter(|n| n.parent == Some(0) && n.i != i && side_name(n.side) == side)
    {
        if matches!(doc.topics[n.i].string("kind"), Some("floating" | "callout")) {
            continue;
        }
        if pos.y < n.rect.center().y {
            at = n.i;
            break;
        }
        at = doc.branch_end(n.i);
    }
    if direction(doc) != side {
        assign(doc, i, side);
    }
    move_subtree(doc, i, at)
}

fn move_subtree(doc: &mut Document, i: usize, at: usize) -> usize {
    let end = doc.branch_end(i);
    if at < i {
        doc.topics[at..end].rotate_right(end - i);
        at
    } else if at > end {
        doc.topics[i..at].rotate_left(end - i);
        at - (end - i)
    } else {
        i
    }
}

fn place_aligned(doc: &mut Document, layout: &Layout, i: usize, pos: Vec2) -> usize {
    let Some(n) = layout.nodes.iter().find(|n| n.i == i) else {
        return i;
    };
    let Some(parent) = n.parent else { return i };
    let p = layout.nodes[parent].rect.center();
    let target = p + pos;
    for key in ["pinned", "pos", "frozen", "posSide"] {
        doc.topics[i].fields.remove(key);
    }
    if layout.nodes[parent].i == 0 && !n.vertical {
        let x = if automatic(doc) {
            match direction(doc) {
                "left" => -pos.x.abs().max(1.),
                "right" => pos.x.abs().max(1.),
                _ => pos.x,
            }
        } else if pos.x.abs() < 1. {
            n.side
        } else {
            pos.x
        };
        return move_branch(doc, layout, i, vec2(x, pos.y));
    }
    let target_side = if !automatic(doc) && !n.vertical && pos.x.abs() >= 1. {
        let side = pos.x.signum();
        let fields = &mut doc.topics[i].fields;
        if side != layout.nodes[parent].side {
            fields.insert("reverseSide".into(), json!(true));
        } else {
            fields.remove("reverseSide");
        }
        Some(side)
    } else {
        None
    };
    let coordinate = |p: Pos2| if n.vertical { p.x } else { p.y };
    let mut at = i;
    for sibling in layout.nodes.iter().filter(|s| {
        s.parent == Some(parent) && s.i != i && target_side.is_none_or(|side| s.side == side)
    }) {
        if matches!(
            doc.topics[sibling.i].string("kind"),
            Some("floating" | "callout" | "summary")
        ) {
            continue;
        }
        if coordinate(target) < coordinate(sibling.rect.center()) {
            at = sibling.i;
            break;
        }
        at = doc.branch_end(sibling.i);
    }
    move_subtree(doc, i, at)
}

impl BigThoughts {
    pub(super) fn balance_after_move(&mut self, first_tier: bool) {
        if should_balance(&self.work.doc, first_tier) {
            let layout = self.map_layout(0);
            balance_branches(&mut self.work.doc, &layout);
        }
    }
    pub(super) fn has_branch(&self) -> bool {
        branch(&self.work.doc, self.selected).is_some()
    }
    pub(super) fn branch_side(&mut self, ui: &mut Ui) {
        let Some(i) = branch(&self.work.doc, self.selected) else {
            return;
        };
        let doc = &self.work.doc;
        let t = &doc.topics[i];
        let mode = direction(doc);
        let both = mode == "balanced";
        let auto = both && automatic(doc);
        let side = if mode != "balanced" {
            mode
        } else if t.fields.get("pinned").is_some_and(|v| v == true) {
            side_name(
                t.fields
                    .get("pos")
                    .and_then(|v| v[0].as_f64())
                    .unwrap_or_default() as f32,
            )
        } else if !auto || t.fields.get("sideLocked").is_some_and(|v| v == true) {
            t.string("side")
                .unwrap_or(if auto { "auto" } else { "right" })
        } else {
            "auto"
        }
        .to_owned();
        for (key, label) in [("left", "Left"), ("auto", "Auto"), ("right", "Right")] {
            if !auto && key == "auto" {
                continue;
            }
            if ui.selectable_label(side == key, label).clicked() && (side != key || both) {
                self.commit();
                let branches: HashSet<_> = self
                    .selected_indices()
                    .into_iter()
                    .filter_map(|j| branch(&self.work.doc, j))
                    .collect();
                self.snapshot_selection();
                for j in branches {
                    assign(&mut self.work.doc, j, key);
                }
                self.balance_after_move(true);
                self.focus = 0;
                self.reveal = false;
            }
        }
    }
    pub(super) fn layout_menu(&mut self, ui: &mut Ui) {
        self.layout_controls(ui, false);
        const MODES: &[(&str, &str)] = &[
            ("horizontal", "Horizontal"),
            ("up", "Horizontal up"),
            ("down", "Horizontal down"),
            ("vertical", "Vertical"),
            ("topDown", "Top down"),
            ("fishbone", "Fishbone"),
            ("outline", "Outline"),
        ];
        ui.separator();
        let cfg = self
            .work
            .doc
            .style
            .get("layout")
            .cloned()
            .unwrap_or(json!({}));
        if let Some(mode) = levels::choose(
            ui,
            "Map layout",
            MODES,
            cfg["mode"].as_str().unwrap_or("horizontal"),
        ) {
            self.set_map_style(
                "layout",
                "mode",
                json!(if mode.is_empty() { "horizontal" } else { &mode }),
            );
            self.view.fit = true;
        }
        if self.selected != 0
            && let Some(mode) = levels::choose(
                ui,
                "Subtree",
                MODES,
                self.work.doc.topics[self.selected]
                    .string("layoutMode")
                    .unwrap_or_default(),
            )
        {
            self.edit_selected(|t| {
                if t.depth == 0 {
                    return;
                }
                if mode.is_empty() {
                    t.fields.remove("layoutMode");
                } else {
                    t.fields.insert("layoutMode".into(), json!(mode));
                }
            });
            self.view.fit = true;
        }
        ui.menu_button("Spacing and curves", |ui| {
            let mut compact = cfg["compact"] == true;
            if ui.checkbox(&mut compact, "Compact spacing").changed() {
                self.set_map_style("layout", "compact", json!(compact));
                self.view.fit = true;
            }
            let mut curve = cfg["curve"].as_f64().unwrap_or_default();
            if ui
                .add(egui::Slider::new(&mut curve, -1.0..=1.0).text("Curvature"))
                .changed()
            {
                self.set_map_style("layout", "curve", json!(curve));
            }
        });
        ui.menu_button("Reflow", |ui| {
            for (mode, label) in [
                ("full", "Full"),
                ("partial", "Partial"),
                ("manual", "Manual"),
            ] {
                if ui.button(label).clicked() {
                    self.reflow(mode);
                    ui.close();
                }
            }
        });
        if self.has_branch() {
            ui.separator();
            ui.menu_button("Branch side", |ui| self.branch_side(ui));
        }
    }
    fn reflow(&mut self, mode: &str) {
        self.commit();
        let l = self.map_layout(0);
        self.snapshot();
        let d = &mut self.work.doc;
        if mode == "manual" {
            freeze(d, &l);
        }
        for n in &l.nodes {
            let Some(p) = n.parent else { continue };
            let t = &mut d.topics[n.i];
            if matches!(t.string("kind"), Some("callout" | "floating" | "summary")) {
                continue;
            }
            if mode == "manual" {
                let v = n.rect.center() - l.nodes[p].rect.center();
                t.fields.insert("pos".into(), json!([v.x, v.y]));
                t.fields
                    .insert("posSide".into(), json!(side_name(l.nodes[p].side)));
                t.fields.insert("pinned".into(), json!(true));
                t.fields.insert("frozen".into(), true.into());
            } else if t.fields.remove("frozen").is_some() || mode == "full" {
                t.fields.remove("pos");
                t.fields.remove("posSide");
                t.fields.remove("pinned");
            }
        }
        let cfg = d.style.entry("layout").or_insert_with(|| json!({}));
        if cfg.is_object() {
            cfg["auto"] = json!(mode);
            if mode == "manual" {
                cfg["balanced"] = json!(false);
            }
        }
        self.view.fit = true;
    }
    pub(super) fn layout_controls(&mut self, ui: &mut Ui, inline: bool) {
        let mode = direction(&self.work.doc).to_owned();
        if !inline {
            ui.strong("Branch layout");
        }
        ui.horizontal(|ui| {
            for (key, label) in [
                ("left", "Left"),
                ("balanced", "Both sides"),
                ("right", "Right"),
            ] {
                if ui.selectable_label(mode == key, label).clicked() && key != mode {
                    self.commit();
                    self.set_map_style("layout", "direction", json!(key));
                    self.view.fit = true;
                }
            }
        });
        let mut on = automatic(&self.work.doc);
        if ui.checkbox(&mut on, "Auto-balance").changed() {
            self.commit();
            self.set_map_style("layout", "balanced", json!(on));
        }
        self.align_levels(ui);
    }
    pub(super) fn new_branch_side(&mut self, previous: usize, at: usize) {
        let doc = &mut self.work.doc;
        if doc.topics[at].depth != 1 {
            return;
        }
        let previous = if previous >= at {
            previous + 1
        } else {
            previous
        };
        let side = match direction(doc) {
            mode @ ("left" | "right") => mode,
            _ if previous == 0 => "right",
            _ => {
                let t = &doc.topics[previous];
                if t.fields.get("pinned") == Some(&Value::Bool(true))
                    && let Some(x) = t.fields.get("pos").and_then(|v| v[0].as_f64())
                {
                    side_name(x as f32)
                } else {
                    t.string("side")
                        .filter(|s| matches!(*s, "left" | "right"))
                        .unwrap_or("right")
                }
            }
        };
        let value = json!(side);
        doc.topics[at].fields.insert("side".into(), value);
    }
    pub(super) fn place_dragged(&mut self, layout: &Layout, i: usize, pos: Vec2) {
        let doc = &mut self.work.doc;
        let t = &doc.topics[i];
        if doc
            .style
            .get("layout")
            .is_some_and(|v| v["alignLevels"] == true)
            && !matches!(t.string("kind"), Some("floating" | "callout" | "summary"))
        {
            self.selected = place_aligned(doc, layout, i, pos);
            return;
        }
        let node = layout.nodes.iter().find(|n| n.i == i);
        let crosses =
            !automatic(doc) && pos.x.abs() >= 1. && node.is_some_and(|n| n.side != pos.x.signum());
        let manual = self.focus == 0
            && (crosses
                || !doc
                    .style
                    .get("layout")
                    .is_some_and(|v| v["auto"] == "manual"))
            && !node.is_some_and(|n| n.vertical)
            && t.depth == 1
            && (!automatic(doc) || direction(doc) != "balanced")
            && branch(doc, i).is_some();
        if manual {
            let x = if pos.x.abs() < 1. {
                node.map_or(1., |n| n.side)
            } else {
                pos.x
            };
            self.selected = move_branch(doc, layout, i, vec2(x, pos.y));
        } else {
            let t = &mut doc.topics[i];
            t.fields.remove("frozen");
            t.fields.remove("reverseSide");
            t.fields.insert("pos".into(), json!([pos.x, pos.y]));
            if let Some(parent) = node.and_then(|n| n.parent) {
                t.fields.insert(
                    "posSide".into(),
                    json!(side_name(layout.nodes[parent].side)),
                );
            }
            t.fields.insert("pinned".into(), true.into());
            let id = t.id().to_owned();
            let cfg = doc.style.entry("layout").or_insert_with(|| json!({}));
            if cfg.is_object() {
                cfg["lastMoved"] = json!(id);
            }
            self.selected = i;
            self.view.fit = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_opted_in_first_tier_moves_balance_visible_spans() {
        let mut d = Document::new();
        assert!(!should_balance(&d, true));
        d.style.insert("layout".into(), json!({"balanced":true}));
        assert!(!should_balance(&d, false));
        assert!(should_balance(&d, true));
        d.insert(1, 1, "Tall");
        for _ in 0..10 {
            d.insert(d.topics.len(), 2, "Leaf");
        }
        for name in ["A", "B", "C"] {
            d.insert(d.topics.len(), 1, name);
        }
        assign(&mut d, 1, "right");
        let layout = Layout::build(&d, 0);
        balance_branches(&mut d, &layout);
        d.topics[1].fields.insert("folded".into(), true.into());
        let after = Layout::build(&d, 0);
        assert_eq!(after.nodes[1].side, 1.);
        assert!(after.nodes[2..].iter().all(|n| n.side == -1.));
    }
    #[test]
    fn aligned_drag_reorders_the_subtree_and_clears_free_positioning() {
        let mut d = Document::new();
        for (depth, title) in [(1, "Parent"), (2, "A"), (3, "A child"), (2, "B")] {
            d.insert(d.topics.len(), depth, title);
        }
        d.style.insert(
            "layout".into(),
            json!({"direction":"right","alignLevels":true}),
        );
        d.topics[2].fields.insert("pinned".into(), true.into());
        d.topics[2].fields.insert("pos".into(), json!([600, 0]));
        let layout = Layout::build(&d, 0);
        let moved = place_aligned(&mut d, &layout, 2, vec2(650., 900.));
        assert_eq!(d.topics[moved].title, "A");
        assert_eq!(d.topics[moved + 1].title, "A child");
        assert_eq!(d.topics[moved - 1].title, "B");
        assert!(d.topics[moved].fields.get("pinned").is_none());
        let l = Layout::build(&d, 0);
        assert_eq!(l.nodes[moved].rect.left(), l.nodes[moved - 1].rect.left());
    }
    #[test]
    fn adding_a_right_branch_does_not_flip_existing_manual_branches() {
        let mut d = Document::new();
        for name in ["Left", "Existing right", "Existing unset"] {
            d.insert(d.topics.len(), 1, name);
        }
        d.topics[1].fields.insert("side".into(), "left".into());
        d.topics[2].fields.insert("side".into(), "right".into());
        d.style.insert("layout".into(), json!({"balanced":false}));
        let sides = |d: &Document| {
            Layout::build(d, 0)
                .nodes
                .into_iter()
                .skip(1)
                .map(|n| (d.topics[n.i].title.clone(), n.side))
                .collect::<HashMap<_, _>>()
        };
        let before = sides(&d);
        let i = d.insert(1, 1, "New right");
        d.topics[i].fields.insert("side".into(), "right".into());
        let after = sides(&d);
        assert_eq!(after["New right"], 1.);
        for (name, side) in before {
            assert_eq!(after[&name], side);
        }
    }
    #[test]
    fn manual_aligned_drag_can_cross_to_either_side_and_flip_descendants() {
        let mut d = Document::new();
        for (depth, name) in [
            (1, "Moving"),
            (2, "Pinned child"),
            (3, "Leaf"),
            (1, "Stays right"),
        ] {
            d.insert(d.topics.len(), depth, name);
        }
        d.topics[2].fields.insert("pinned".into(), true.into());
        d.topics[2].fields.insert("pos".into(), json!([240, 40]));
        d.topics[2].fields.insert("posSide".into(), "right".into());
        d.style.insert(
            "layout".into(),
            json!({"direction":"right","balanced":false,"alignLevels":true}),
        );
        let mut moving = 1;
        for target in [-1., 1.] {
            let layout = Layout::build(&d, 0);
            moving = place_aligned(&mut d, &layout, moving, vec2(target * 350., 90.));
            let layout = Layout::build(&d, 0);
            let node = |i| layout.nodes.iter().find(|n| n.i == i).unwrap();
            for i in moving..=moving + 2 {
                assert_eq!(node(i).side, target);
            }
            assert!(
                (node(moving + 1).rect.center().x - node(moving).rect.center().x) * target > 0.
            );
            assert_eq!(
                node(
                    d.topics
                        .iter()
                        .position(|t| t.title == "Stays right")
                        .unwrap()
                )
                .side,
                1.
            );
        }
        assert!(!automatic(&d));
    }
    #[test]
    fn moving_one_branch_out_of_a_one_sided_map_keeps_the_others_in_place() {
        let mut d = Document::new();
        for name in ["A", "B", "C"] {
            d.insert(d.topics.len(), 1, name);
        }
        d.style.insert(
            "layout".into(),
            json!({"direction":"right","balanced":true,"alignLevels":true}),
        );
        assign(&mut d, 2, "left");
        assert_eq!(
            Layout::build(&d, 0)
                .nodes
                .iter()
                .skip(1)
                .map(|n| n.side)
                .collect::<Vec<_>>(),
            [1., -1., 1.]
        );
        assert_eq!(d.style["layout"]["alignLevels"], true);
        assert!(!automatic(&d));
    }
    #[test]
    fn manual_branch_sides_survive_alignment_and_reopen() {
        let mut d = Document::new();
        for name in ["A", "B", "C", "D"] {
            let i = d.insert(d.topics.len(), 1, name);
            if matches!(name, "B" | "D") {
                d.topics[i].fields.insert("side".into(), "left".into());
            }
            d.insert(d.topics.len(), 2, "Leaf");
        }
        let l = Layout::build(&d, 0);
        freeze(&mut d, &l);
        d.style.insert(
            "layout".into(),
            json!({"direction":"balanced","balanced":false}),
        );
        let i = move_branch(&mut d, &l, 1, vec2(-300., 1000.));
        assert_eq!(d.topics[i].title, "A");
        assert_eq!(d.topics[i + 1].title, "Leaf");
        for align in [true, false] {
            d.style.get_mut("layout").unwrap()["alignLevels"] = json!(align);
            let saved = crate::records::parse(&crate::records::encode(&d).unwrap()).unwrap();
            let layout = Layout::build(&saved, 0);
            let left = layout
                .nodes
                .iter()
                .filter(|n| n.parent == Some(0) && n.side < 0.)
                .map(|n| saved.topics[n.i].title.as_str())
                .collect::<Vec<_>>();
            assert_eq!(left, ["B", "D", "A"]);
            assert!(!automatic(&saved));
        }
    }
}
