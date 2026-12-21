use super::*;
use crate::canvas::graph::{self, HEADER};

pub(super) struct Motion {
    root: usize,
    index: usize,
    id: String,
    page: String,
    document: PathBuf,
    kind: Kind,
}
enum Kind {
    Move(Vec2),
    Size { start: Pos2, initial: Vec2 },
    Edge,
}

pub(super) enum Action {
    Add(usize, Option<Vec2>),
    Direction(usize),
    Collapse(usize),
}
fn directed(doc: &Document, root: usize) -> bool {
    doc.topics[root].fields["graph"]["directed"] != false
}
fn handle(r: Rect) -> Rect {
    Rect::from_min_max(
        r.max
            - Vec2::splat(if cfg!(target_os = "android") {
                38.
            } else {
                24.
            }),
        r.max,
    )
}

impl BigThoughts {
    pub(super) fn graph_root(&self, i: usize) -> Option<usize> {
        if self.work.doc.topics[i].graph() {
            Some(i)
        } else {
            self.work.doc.graph_owner(i)
        }
    }
    fn new_graph(&mut self, child: bool) {
        self.outline_active = false;
        self.add(child, false);
        let t = &mut self.work.doc.topics[self.selected];
        t.fields.insert("graph".into(), json!({"directed":true}));
        t.title = "Graph".into();
        self.draft.as_mut().unwrap().text = t.title.clone();
        self.link_from = None;
    }
    pub(super) fn prepare_graph_paste(&self, root: usize, forest: &mut Document) {
        // A pasted outline becomes peers, with its old hierarchy represented
        // by editable edges. Internal links are remapped by branches::insert.
        let mut ancestors = Vec::<String>::new();
        let first = self.work.doc.branch_end(root) - root - 1;
        let end = if directed(&self.work.doc, root) {
            "arrow"
        } else {
            "none"
        };
        for (k, t) in forest.topics.iter_mut().enumerate() {
            ancestors.truncate(t.depth);
            if let Some(parent) = ancestors.last() {
                forest
                    .links
                    .push(json!({"from":parent,"to":t.id(),"route":"straight","end":end}));
            }
            ancestors.push(t.id().to_owned());
            t.depth = 0;
            t.fields.remove("folded");
            let p = graph::slot(first + k);
            t.fields.insert("graphPoint".into(), json!([p.x, p.y]));
        }
    }
    pub(super) fn graph_node(&mut self, root: usize, at: Option<Vec2>, connect: Option<usize>) {
        self.commit();
        self.snapshot();
        self.link_from = None;
        let doc = &mut self.work.doc;
        let end = doc.branch_end(root);
        let at = at.unwrap_or_else(|| {
            let members = &doc.topics[root + 1..end];
            let used: Vec<_> = members
                .iter()
                .enumerate()
                .map(|(i, t)| graph::point(t).unwrap_or_else(|| graph::slot(i)))
                .collect();
            (0..(used.len() + 8).min(128))
                .map(graph::slot)
                .find(|p| used.iter().all(|q| (*q - *p).length() > 0.22))
                .unwrap_or_else(|| graph::slot(used.len()))
        });
        doc.topics[root].fields.remove("folded");
        let i = doc.insert(end, doc.topics[root].depth + 1, "");
        doc.topics[i]
            .fields
            .insert("graphPoint".into(), json!([at.x, at.y]));
        if let Some(source) = connect {
            self.graph_edge(root, source, i);
        }
        self.selected = i;
        self.draft = Some(Draft {
            index: i,
            text: String::new(),
            created: true,
            begin: true,
            table: None,
        });
        self.reveal = true;
    }
    // Graph edges use ordinary relationship records: editing, deleting, export,
    // branch copy and undo all use the same IDs and endpoints as map links.
    pub(super) fn graph_edge(&mut self, root: usize, source: usize, target: usize) {
        let d = &mut self.work.doc;
        let from = d.topics[source].id();
        let to = d.topics[target].id();
        let arrow = directed(d, root);
        let mut edge = json!({
            "id": format!("r{:016x}",getrandom::u64().expect("relationship id")),
            "from":from,"to":to,"route":"straight",
            "end": if arrow {"arrow"} else {"none"}
        });
        let parallel = d
            .links
            .iter()
            .filter(|l| {
                (l["from"] == from && l["to"] == to) || (l["from"] == to && l["to"] == from)
            })
            .count();
        if parallel > 0 {
            // Alternate sides, using a canonical direction for reciprocal links.
            let sign = if (from < to) == (parallel % 2 == 1) {
                1.
            } else {
                -1.
            };
            edge["route"] = json!("curved");
            edge["curveOffset"] = json!(sign * 40. * parallel.div_ceil(2) as f32);
        }
        d.links.push(edge);
    }
    pub(super) fn start_graph_edge(&mut self, i: usize) {
        self.commit();
        self.extra.clear();
        self.selected = i;
        self.link_from = Some(i);
        self.taps = None;
    }
    pub(super) fn graph_action(&mut self, action: Action) {
        match action {
            Action::Add(root, at) => self.graph_node(root, at, None),
            Action::Direction(root) => {
                self.commit();
                self.snapshot();
                let next = !directed(&self.work.doc, root);
                self.work.doc.topics[root].fields.get_mut("graph").unwrap()["directed"] =
                    json!(next);
            }
            Action::Collapse(root) => {
                self.link_from = None;
                self.select(root);
                self.commit();
                self.fold(root);
                self.reveal = true;
            }
        }
    }
    pub(super) fn graph_menu(&mut self, ui: &mut Ui, i: usize) {
        if let Some(root) = self.graph_root(i) {
            if ui.button("Add node").clicked() {
                self.graph_node(root, None, None);
                ui.close();
                return;
            }
            if root != i && ui.button("Connect to…").clicked() {
                self.start_graph_edge(i);
                ui.close();
            }
            let mut arrows = directed(&self.work.doc, root);
            if ui.checkbox(&mut arrows, "Directed by default").changed() {
                self.graph_action(Action::Direction(root));
                ui.close();
            }
            if self.work.doc.topics[root].graph_open() && ui.button("Fit graph").clicked() {
                self.commit();
                self.select(root);
                self.tools.fit = true;
                ui.close();
            }
            if ui
                .button(if self.work.doc.topics[root].folded() {
                    "Expand graph"
                } else {
                    "Collapse graph"
                })
                .clicked()
            {
                self.graph_action(Action::Collapse(root));
                ui.close();
            }
            if i == root && i != 0 && i != self.focus && ui.button("Sibling graph").clicked() {
                self.new_graph(false);
                ui.close();
            }
        } else {
            if ui.button("Child graph").clicked() {
                self.new_graph(true);
                ui.close();
                return;
            }
            if ui
                .add_enabled(
                    i != 0 && i != self.focus,
                    egui::Button::new("Sibling graph"),
                )
                .clicked()
            {
                self.new_graph(false);
                ui.close();
            }
        }
    }
    pub(super) fn graph_header(
        &mut self,
        ui: &mut Ui,
        n: &canvas::Node,
        rc: Rect,
        ink: Color32,
        sel: bool,
        interactive: bool,
    ) -> (Rect, Option<Action>) {
        let p = ui.painter();
        let z = self.view.zoom;
        let t = &self.work.doc.topics[n.i];
        let mut action = None;
        if sel {
            p.rect_stroke(
                rc.expand(3.),
                7.,
                Stroke::new(1.5, n.color),
                egui::StrokeKind::Outside,
            );
        }
        let h = (HEADER * z).min(rc.height());
        let mut title = Rect::from_min_size(rc.min, vec2(rc.width(), h));
        let button = h.min(rc.width() / 5.);
        let arrow = directed(&self.work.doc, n.i);
        for (name, label, cmd) in [
            ("shrink", "Collapse graph", Action::Collapse(n.i)),
            ("plus", "Add node", Action::Add(n.i, None)),
            (
                if arrow { "arrow-right" } else { "minus" },
                if arrow {
                    "Directed edges"
                } else {
                    "Undirected edges"
                },
                Action::Direction(n.i),
            ),
        ] {
            let b = Rect::from_min_size(title.right_top() - vec2(button, 0.), Vec2::splat(button));
            title.max.x -= button;
            if interactive {
                let hit = ui
                    .interact(b, ui.scope_id().with((t.id(), label)), Sense::click())
                    .on_hover_text(label);
                if hit.hovered() {
                    p.rect_filled(b.shrink(2.), 5., ink.gamma_multiply(0.10));
                }
                if hit.clicked() {
                    action = Some(cmd);
                }
                paint_icon(&mut self.icons, p, name, b.shrink(button * 0.26), ink);
            }
        }
        let grip = handle(rc);
        if interactive {
            paint_icon(&mut self.icons, p, "move-diagonal-2", grip.shrink(4.), ink);
            if ui
                .ctx()
                .pointer_hover_pos()
                .is_some_and(|pos| grip.contains(pos))
            {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
            }
        }
        title.min.x += 10. * z;
        if !self.draft.as_ref().is_some_and(|d| d.index == n.i) {
            p.with_clip_rect(title).text(
                title.left_center(),
                egui::Align2::LEFT_CENTER,
                &t.title,
                FontId::proportional(17. * z),
                ink,
            );
        }
        (title, action)
    }
    pub(super) fn graph_drag(
        &mut self,
        response: &egui::Response,
        layout: &Layout,
        r: Rect,
        pointer: Option<Pos2>,
        hit: Option<usize>,
    ) -> bool {
        let ctx = &response.ctx;
        if self.pinching
            || self.jump_source.is_some()
            || self.placing_share()
            || ctx.input(|i| i.key_pressed(Key::Escape))
        {
            self.graph_motion = None;
            return false;
        }
        let world = |pos: Pos2| ((pos - r.center() - self.view.pan) / self.view.zoom).to_pos2();
        if response.drag_started()
            && let Some(start) = ctx.input(|i| i.pointer.press_origin())
            && let Some(n) = layout
                .nodes
                .iter()
                .rev()
                .find(|n| self.view.rect(r, n.rect).contains(start))
        {
            let screen = self.view.rect(r, n.rect);
            let (root, kind) =
                if self.work.doc.topics[n.i].graph_open() && handle(screen).contains(start) {
                    (
                        n.i,
                        Kind::Size {
                            start: world(start),
                            initial: n.rect.size(),
                        },
                    )
                } else if let Some(parent) = n.parent
                    && self.work.doc.topics[layout.nodes[parent].i].graph_open()
                {
                    let kind = if ctx.input(|i| i.modifiers.shift) {
                        Kind::Edge
                    } else {
                        Kind::Move(n.rect.center() - world(start))
                    };
                    (layout.nodes[parent].i, kind)
                } else {
                    return false;
                };
            self.taps = None;
            self.link_from = None;
            self.drag = None;
            self.tools.bend = None;
            self.commit();
            self.select(n.i);
            if !matches!(kind, Kind::Edge) {
                self.snapshot();
                self.view.fit = false;
            }
            self.graph_motion = Some(Motion {
                root,
                index: n.i,
                id: self.work.doc.topics[n.i].id().to_owned(),
                page: self.work.pages.id().into(),
                document: self.work.path.clone(),
                kind,
            });
        }
        let Some(m) = self.graph_motion.take() else {
            return false;
        };
        if m.document != self.work.path
            || m.page != self.work.pages.id()
            || !self
                .work
                .doc
                .topics
                .get(m.root)
                .is_some_and(|t| t.graph_open())
            || !self
                .work
                .doc
                .topics
                .get(m.index)
                .is_some_and(|t| t.id() == m.id)
        {
            return false;
        }
        let Some(frame) = layout.nodes.iter().find(|n| n.i == m.root).map(|n| n.rect) else {
            return false;
        };
        let end = response.drag_stopped();
        if let Some(pos) = pointer.or_else(|| ctx.input(|i| i.pointer.latest_pos())) {
            let pt = ((pos - r.center() - self.view.pan) / self.view.zoom).to_pos2();
            match m.kind {
                Kind::Move(offset) => {
                    if let Some(n) = layout.nodes.iter().find(|n| n.i == m.index) {
                        let at = graph::fraction(frame, n.rect.size(), pt + offset);
                        self.work.doc.topics[m.index]
                            .fields
                            .insert("graphPoint".into(), json!([at.x, at.y]));
                    }
                }
                Kind::Size { start, initial } => {
                    // Layout can move the frame as its neighbors redistribute.
                    // Always measure from the original press, not last frame.
                    let dims = (initial + (pt - start)).clamp(graph::MIN, graph::MAX);
                    self.work.doc.topics[m.root]
                        .fields
                        .get_mut("graph")
                        .unwrap()["size"] = json!([dims.x, dims.y]);
                }
                Kind::Edge => {
                    if end
                        && let Some(to) = hit
                        && to != m.index
                        && self.work.doc.graph_owner(to) == Some(m.root)
                    {
                        self.snapshot();
                        self.graph_edge(m.root, m.index, to);
                    }
                }
            }
            if !matches!(m.kind, Kind::Edge) || end {
                self.layout_cache = None;
                ctx.request_repaint();
            }
        }
        if !end && response.dragged() {
            self.graph_motion = Some(m);
        }
        true
    }
    pub(super) fn folded_link_buttons(
        &mut self,
        ui: &mut Ui,
        layout: &Layout,
        r: Rect,
        highlight: Color32,
        surface: Color32,
    ) -> bool {
        if layout.folded_links.is_empty() || r.size().min_elem() < 36. {
            return false;
        }
        let mobile = cfg!(target_os = "android");
        let size = if mobile { 34. } else { 23. };
        let p = ui.painter_at(r);
        let d = &self.work.doc;
        let mut follow = None;
        for (&anchor, links) in &layout.folded_links {
            let n = &layout.nodes[anchor];
            let t = &d.topics[n.i];
            let rc = self.view.rect(r, n.rect);
            if !rc.intersects(r) {
                continue;
            }
            let dir = if n.side < 0. { -1. } else { 1. };
            let start = self.view.pos(
                r,
                canvas::boundary(d, n, n.rect.center() + vec2(dir, -0.75) * 1000.),
            );
            let center = r
                .shrink(size * 0.5)
                .clamp(start + vec2(dir, -0.9) * (size * 0.84));
            let area = Rect::from_center_size(center, Vec2::splat(size));
            let response = ui
                .interact(
                    area,
                    ui.scope_id().with(("collapsed connection", t.id())),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            p.line_segment([start, center], Stroke::new(1.5, highlight));
            p.circle_filled(center, size * 0.48, surface);
            p.circle_stroke(
                center,
                size * 0.48,
                Stroke::new(if response.hovered() { 2. } else { 1. }, highlight),
            );
            paint_icon(
                &mut self.icons,
                &p,
                "arrow-up-right",
                area.shrink(size * 0.16),
                highlight,
            );
            let label = |jump: &canvas::FoldedLink| {
                let dest = &d.topics[jump.target];
                let name = if dest.title.is_empty() {
                    dest.id()
                } else {
                    &dest.title
                };
                match d.links[jump.link]["label"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                {
                    Some(note) => format!("{note} · {name}"),
                    None => name.to_string(),
                }
            };
            if let [jump] = links.as_slice() {
                if response.clicked() {
                    follow = Some(*jump);
                }
                response.on_hover_text(label(jump));
            } else {
                let pos = area.right_bottom() - vec2(1., 1.);
                p.circle_filled(pos, 8., highlight);
                p.text(
                    pos,
                    egui::Align2::CENTER_CENTER,
                    links.len(),
                    FontId::proportional(11.),
                    surface,
                );
                egui::Popup::menu(&response).show(|ui| {
                    if mobile {
                        ui.spacing_mut().interact_size.y = 48.;
                    }
                    ui.set_max_width((r.width() - 42.).clamp(140., 360.));
                    egui::ScrollArea::vertical()
                        .max_height(r.height() * 0.55)
                        .show(ui, |ui| {
                            for jump in links {
                                if ui.link(label(jump)).clicked() {
                                    follow = Some(*jump);
                                    ui.close();
                                }
                            }
                        });
                });
            }
        }
        if let Some(jump) = follow {
            self.reveal_link(jump.target, Some(jump.other));
            ui.ctx().request_repaint();
            true
        } else {
            false
        }
    }
    pub(super) fn graph_edge_source(&self) -> Option<usize> {
        self.graph_motion
            .as_ref()
            .filter(|m| matches!(m.kind, Kind::Edge))
            .map(|m| m.index)
    }
}
