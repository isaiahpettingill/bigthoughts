use super::*;
use egui::emath::GuiRounding;

enum Action {
    Select(usize, bool),
    Context(usize, Pos2),
    Fold(usize),
    Full(usize, bool),
    Row(Option<usize>),
    EditColumn(usize),
    InsertColumn(usize),
    MoveColumn(usize, usize),
    DeleteColumn(usize),
    Empty(usize, usize),
    Preview(images::Source),
    Reference(usize),
    Link(usize, String),
    Jump(String, String),
    Files(usize),
    Task(usize, Option<usize>),
}
fn header_menu(
    ui: &mut Ui,
    icons: &mut Icons,
    c: usize,
    count: usize,
    action: &mut Option<Action>,
) {
    if cfg!(target_os = "android") {
        ui.spacing_mut().interact_size.y = 44.;
    }
    for (icon, label, enabled, command) in [
        ("pencil", "Edit column…", true, Action::EditColumn(c)),
        (
            "panel-left-open",
            "Insert column left…",
            count < 128,
            Action::InsertColumn(c),
        ),
        (
            "panel-right-open",
            "Insert column right…",
            count < 128,
            Action::InsertColumn(c + 1),
        ),
        (
            "arrow-left",
            "Move left",
            c > 0,
            Action::MoveColumn(c, c.saturating_sub(1)),
        ),
        (
            "arrow-right",
            "Move right",
            c + 1 < count,
            Action::MoveColumn(c, c + 1),
        ),
        (
            "trash-2",
            "Delete column",
            count > 1,
            Action::DeleteColumn(c),
        ),
    ] {
        if matches!(command, Action::DeleteColumn(_)) {
            ui.separator();
        }
        if ui
            .add_enabled(
                enabled,
                icon_button(ui, icons, icon, label, label).frame_when_inactive(false),
            )
            .clicked()
        {
            *action = Some(command);
            ui.close();
        }
    }
}
fn click(response: &egui::Response, i: usize) -> Option<Action> {
    if response.secondary_clicked() {
        Some(Action::Context(
            i,
            response
                .interact_pointer_pos()
                .unwrap_or(response.rect.center()),
        ))
    } else if response.clicked() {
        Some(Action::Select(i, response.double_clicked()))
    } else {
        None
    }
}
fn visible(doc: &Document, start: usize) -> Vec<usize> {
    let mut ids = vec![start];
    let mut i = start;
    let end = doc.branch_end(start);
    while i < end {
        if doc.topics[i].folded() || doc.topics[i].collection() {
            i = doc.branch_end(i);
        } else {
            i += 1;
        }
        if i < end {
            ids.push(i);
        }
    }
    ids
}
impl BigThoughts {
    fn cell_height(&mut self, ctx: &egui::Context, i: usize, w: f32, z: f32, kind: &str) -> f32 {
        let t = &self.work.doc.topics[i];
        let font = canvas::text_size(&self.work.doc, t) * z;
        let text = self
            .draft
            .as_ref()
            .filter(|d| d.index == i)
            .map_or(t.title.as_str(), |d| &d.text);
        // Rows above the viewport still contribute to scroll geometry. Keep
        // plain phrase measurements, but remeasure live diagrams and math.
        let plain = !text.contains(['\n', '`', '$', '%', '\\', '#', '<']);
        let badges = [
            t.collection()
                || self
                    .work
                    .doc
                    .topics
                    .get(i + 1)
                    .is_some_and(|next| next.depth > t.depth),
            t.checked.is_some() || kind == "Boolean",
            t.string("link").is_some() || kind == "Reference",
            t.fields.get("jumpLinks").is_some_and(|v| v[0].is_object()),
            t.attachments().next().is_some(),
        ]
        .into_iter()
        .filter(|v| *v)
        .count();
        let width = (w - 10. * z - badges as f32 * (20. * z + 2.)).max(10.);
        let measure = || {
            crate::topic_markdown::cell(text).height(
                width,
                font,
                None,
                Some(&|kind, src| self.drawings.measure(ctx, kind, src)),
            )
        };
        let h = if !plain {
            measure()
        } else if text.len() as f32 * font <= width {
            font * 1.28
        } else {
            let heights = &mut self.collection.heights;
            if heights.len() > 8192 {
                heights.clear();
            }
            let key = egui::util::hash((text, width.to_bits(), font.to_bits()));
            *heights.entry(key).or_insert_with(measure)
        };
        (h + (9. + media::player_height(t)) * z
            + if t.string("graphic").is_some() {
                88. * z
            } else {
                0.
            })
        .max(if cfg!(target_os = "android") {
            44.
        } else {
            32. * z
        })
    }
    fn collection_cell(
        &mut self,
        ui: &mut Ui,
        i: usize,
        rect: Rect,
        z: f32,
        kind: &str,
        action: &mut Option<Action>,
    ) {
        if self.selected == i && self.reveal {
            ui.scroll_to_rect(rect.expand(4.), None);
            self.reveal = false;
        }
        if !ui.is_rect_visible(rect) {
            return;
        }
        let t = self.work.doc.topics[i].clone();
        let editing = self
            .draft
            .as_ref()
            .is_some_and(|d| d.index == i && d.table.is_none())
            && !self.outline_active;
        let selected = self.is_selected(i);
        let hit = ui.interact(rect, ui.scope_id().with(("cell", t.id())), Sense::click());
        let p = ui.painter_at(rect);
        let visuals = ui.visuals();
        let fill = canvas::style(&self.work.doc, &t, "fill")
            .map(|v| canvas::color(v, visuals.faint_bg_color))
            .unwrap_or(visuals.faint_bg_color);
        let ink = canvas::style(&self.work.doc, &t, "textColor")
            .map(|v| canvas::color(v, visuals.text_color()))
            .unwrap_or(visuals.text_color());
        let edge = if selected {
            Stroke::new(2., canvas::mix(ink, fill, 0.8))
        } else if hit.hovered() {
            visuals.widgets.hovered.bg_stroke
        } else {
            visuals.widgets.noninteractive.bg_stroke
        };
        p.rect(rect, 4., fill, edge, egui::StrokeKind::Inside);
        if let Some(a) = click(&hit, i) {
            *action = Some(a);
        }
        let mut body = rect.shrink2(vec2(5., 3.) * z);
        if self.inline_media(
            &p,
            &t,
            &mut body,
            z,
            ink,
            hit.interact_pointer_pos()
                .filter(|_| hit.clicked() && !self.placing_share()),
        ) {
            *action = None;
        }
        let mut badge = |name: &str, act: Action| {
            let size = (20. * z).min(body.width() / 2.);
            let area = Rect::from_min_size(body.left_top(), Vec2::splat(size));
            paint_icon(&mut self.icons, &p, name, area.shrink(1.), ink);
            if hit.clicked()
                && hit
                    .interact_pointer_pos()
                    .is_some_and(|pt| area.contains(pt))
            {
                *action = Some(act);
            }
            body.min.x += size + 2.;
        };
        if t.collection() {
            badge("table-2", Action::Full(i, true));
        } else if self
            .work
            .doc
            .topics
            .get(i + 1)
            .is_some_and(|n| n.depth > t.depth)
        {
            badge(
                if t.folded() {
                    "chevron-right"
                } else {
                    "chevron-down"
                },
                Action::Fold(i),
            );
        }
        if t.checked.is_some() || kind == "Boolean" {
            badge(
                if t.checked == Some(true) {
                    "square-check"
                } else {
                    "square"
                },
                Action::Task(i, None),
            );
        }
        if let Some(link) = t.string("link") {
            badge("link", Action::Link(i, link.into()));
        } else if kind == "Reference" {
            badge("link-2", Action::Reference(i));
        }
        if let Some(link) = t.fields.get("jumpLinks").and_then(|v| v[0].as_object())
            && let (Some(page), Some(id)) = (
                link.get("page").and_then(Value::as_str),
                link.get("topic").and_then(Value::as_str),
            )
        {
            badge("arrow-up-right", Action::Jump(page.into(), id.into()));
        }
        if t.attachments().next().is_some() {
            badge("paperclip", Action::Files(i));
        }
        if editing {
            self.topic_editor(ui, body, z, ink, true);
            return;
        }
        if let Some(file) = t.string("graphic") {
            let image = Rect::from_min_size(body.min, vec2(body.width(), 82. * z));
            self.graphic(&p, &t, image, hit.hovered(), false, ui.input(|i| i.time));
            if self.jump_source.is_none()
                && self.link_from.is_none()
                && ((hit.double_clicked()
                    && hit
                        .interact_pointer_pos()
                        .is_some_and(|p| image.contains(p)))
                    || ((selected || ui.rect_contains_pointer(image))
                        && images::expand_button(ui, &mut self.icons, image)))
            {
                *action = Some(Action::Preview(images::Source::File(file.to_owned())));
            }
            body.min.y = image.bottom() + 4. * z;
        }
        let family = topic_font(&self.work.doc, &t, &self.map_font_id(ui.ctx()));
        let style = markdown::TopicStyle {
            doc: &self.work.doc,
            topic: &t,
            family: &family,
            bold_weight: self.fonts.current.as_ref().and_then(|f| f.bold_weight),
            color: ink,
        };
        if let Some(target) = style.paint(
            &p,
            crate::topic_markdown::cell(&t.title),
            body,
            canvas::text_size(&self.work.doc, &t) * z,
            hit.hover_pos(),
            &self.math,
            &self.drawings,
        ) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if hit.clicked() {
                *action = Some(match target {
                    markdown::Hit::Link(url) => Action::Link(i, url.to_string()),
                    markdown::Hit::Task(b) => Action::Task(i, Some(b)),
                    markdown::Hit::Drawing(kind, source)
                        if hit.double_clicked() && self.jump_source.is_none() =>
                    {
                        Action::Preview(images::Source::Drawing(kind, source))
                    }
                    markdown::Hit::Drawing(..) => Action::Select(i, false),
                });
            }
        }
    }
    fn collection_grid(&mut self, ui: &mut Ui, grid: &Grid, z: f32, action: &mut Option<Action>) {
        let count = grid.columns.len();
        let width = ui.available_width();
        let add = if cfg!(target_os = "android") {
            44.
        } else {
            28. * z
        };
        let col = ((width - add - 12.) / count as f32).max(134. * z);
        let span = col * count as f32;
        let header_h = (32. * z).max(add);
        let start = ui.cursor().min;
        let mut y = start.y;
        let column_rect = |c: usize, top: f32, h: f32| {
            Rect::from_min_size(pos2(start.x + c as f32 * col + 2., top), vec2(col - 4., h))
                .round_ui()
        };
        for c in 0..count {
            let rect = column_rect(c, y + 2., header_h - 4.);
            if ui.is_rect_visible(rect) {
                let column = &grid.columns[c];
                let label = if column.kind == "Node" {
                    column.name.clone()
                } else {
                    format!("{} · {}", column.name, column.kind)
                };
                let response = ui.place(
                    rect,
                    egui::Button::new(egui::RichText::new(label).strong().size(14. * z))
                        .min_size(rect.size())
                        .truncate(),
                );
                if response.clicked() {
                    *action = Some(Action::EditColumn(c));
                }
                response.context_menu(|ui| header_menu(ui, &mut self.icons, c, count, action));
            }
        }
        let edge = Rect::from_min_size(pos2(start.x + span, y), vec2(add, header_h));
        if ui
            .place(
                edge,
                icon_button(ui, &mut self.icons, "plus", "", "Add column").frame(false),
            )
            .on_hover_text("Add column")
            .clicked()
        {
            *action = Some(Action::InsertColumn(count));
        }
        y += header_h + 2.;
        if grid.rows.is_empty() {
            y += self.row_button(ui, start.x, y, span, None, action);
        }
        for (r, row) in grid.rows.iter().enumerate() {
            // Measure the whole record before painting. Expanded child topics
            // start below the shared row and retain their own natural height.
            let mut row_height = if cfg!(target_os = "android") {
                44.0_f32
            } else {
                32. * z
            };
            for (c, cell) in row.cells.iter().enumerate() {
                if let Some(i) = *cell {
                    row_height = row_height.max(self.cell_height(
                        ui.ctx(),
                        i,
                        col - 4.,
                        z,
                        &grid.columns[c].kind,
                    ));
                }
            }
            let mut bottom = y + row_height;
            for (c, cell) in row.cells.iter().enumerate() {
                let mut top = y;
                if let Some(i) = *cell {
                    for j in visible(&self.work.doc, i) {
                        let indent = ((self.work.doc.topics[j].depth
                            - self.work.doc.topics[i].depth)
                            as f32
                            * 14.
                            * z)
                            .min(col * 0.38);
                        let h = if j == i {
                            row_height
                        } else {
                            self.cell_height(ui.ctx(), j, col - 4. - indent, z, "Node")
                        };
                        let mut rect = column_rect(c, top, h);
                        rect.min.x += indent;
                        self.collection_cell(
                            ui,
                            j,
                            rect,
                            z,
                            if i == j {
                                &grid.columns[c].kind
                            } else {
                                "Node"
                            },
                            action,
                        );
                        bottom = bottom.max(rect.bottom());
                        top = rect.bottom() + 3.;
                    }
                } else {
                    let rect = column_rect(c, top, row_height);
                    if ui.is_rect_visible(rect)
                        && ui
                            .put(rect, icon_button(ui, &mut self.icons, "plus", "", "Add"))
                            .clicked()
                    {
                        *action = Some(Action::Empty(r, c));
                    }
                }
            }
            y = bottom + self.row_button(ui, start.x, bottom, span, Some(r), action);
        }
        ui.expand_to_include_rect(
            Rect::from_min_max(start, pos2(start.x + span + add, y)).round_ui(),
        );
    }
    fn row_button(
        &mut self,
        ui: &mut Ui,
        x: f32,
        y: f32,
        width: f32,
        row: Option<usize>,
        action: &mut Option<Action>,
    ) -> f32 {
        let h = if cfg!(target_os = "android") {
            36.
        } else {
            15.
        };
        let area = Rect::from_min_size(pos2(x, y), vec2(width, h)).intersect(ui.clip_rect());
        if area.is_positive() {
            let hit = ui
                .interact(
                    area,
                    ui.scope_id().with(("insert row", row)),
                    Sense::click(),
                )
                .on_hover_text("Insert row below");
            let ink = ui.visuals().text_color();
            let c = ink.gamma_multiply(if hit.hovered() { 0.95 } else { 0.42 });
            let center = pos2(area.center().x, y + h * 0.45);
            let p = ui.painter_at(area);
            for side in [-1., 1.] {
                p.line_segment(
                    [
                        center + vec2(side * 12., 0.),
                        center + vec2(side * (area.width() * 0.46), 0.),
                    ],
                    Stroke::new(1., c.gamma_multiply(0.36)),
                );
            }
            paint_icon(
                &mut self.icons,
                &p,
                "plus",
                Rect::from_center_size(center, Vec2::splat(14.)),
                c,
            );
            if hit.clicked() {
                *action = Some(Action::Row(row));
            }
        }
        h
    }
    pub(in crate::app) fn render_collection(
        &mut self,
        ui: &mut Ui,
        root: usize,
        rect: Rect,
        full: bool,
    ) {
        let t = &self.work.doc.topics[root];
        let doc = &self.work.doc;
        let parent = placement::parent(doc, root);
        let dark = self.dark_appearance();
        let palette = self
            .layout_cache
            .as_ref()
            .and_then(|(_, l)| l.nodes.iter().find(|n| n.i == parent));
        let fill = palette.map_or_else(
            || {
                canvas::topic_fill(
                    doc,
                    &doc.topics[parent],
                    self.appearance_color("accent", accent),
                    parent == 0,
                    dark,
                )
            },
            |n| canvas::node_fill(doc, n, dark),
        );
        // Keep distinct branch colors and explicit fills. Low-chroma paper
        // themes use a clean surface rather than tinting the entire grid.
        let [r, g, b, _] = fill.to_array();
        let fill = if r.max(g).max(b) - r.min(g).min(b) <= 24
            && canvas::style(doc, &doc.topics[parent], "fill").is_none()
        {
            if dark {
                Color32::from_rgb(35, 46, 62)
            } else {
                Color32::from_rgb(251, 253, 255)
            }
        } else {
            fill
        };
        let base = if doc.topics[parent].depth == 1
            && let Some(n) = palette
        {
            canvas::themed_color(doc, "ink").unwrap_or_else(|| {
                if dark {
                    canvas::mix(n.color, Color32::WHITE, 0.55)
                } else {
                    canvas::mix(n.color, Color32::BLACK, 0.70)
                }
            })
        } else {
            self.appearance_color("ink", tone)
        };
        let contrast = if dark { Color32::WHITE } else { Color32::BLACK };
        let ink = canvas::style(doc, &doc.topics[parent], "textColor").map_or_else(
            || canvas::mix(contrast, base, 0.25),
            |v| canvas::color(v, base),
        );
        let mut panel = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("collection", t.id(), full))
                .max_rect(rect.shrink(5.))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        panel.shrink_clip_rect(rect.shrink(3.));
        let ui = &mut panel;
        let visuals = ui.visuals_mut();
        visuals.override_text_color = Some(ink);
        visuals.faint_bg_color = fill;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1., canvas::mix(ink, fill, 0.27));
        for (style, strength) in [
            (&mut visuals.widgets.inactive, 0.0),
            (&mut visuals.widgets.hovered, 0.10),
            (&mut visuals.widgets.active, 0.16),
        ] {
            style.weak_bg_fill = canvas::mix(ink, fill, strength);
            style.bg_fill = style.weak_bg_fill;
            style.fg_stroke.color = ink;
        }
        ui.painter()
            .rect_filled(rect, 7., canvas::table_background(fill));
        let z = if full {
            1.
        } else {
            self.view.zoom.clamp(0.68, 1.25)
        };
        let mut action = None;
        if !full && rect.width() < 225. {
            let (area, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
            paint_icon(
                &mut self.icons,
                ui.painter(),
                "table-2",
                Rect::from_center_size(area.center(), Vec2::splat(area.height().min(20.))),
                ink,
            );
            if response.clicked() {
                self.show_collection(root, true);
            }
            return;
        }
        let grid = Grid::read(&self.work.doc, root);
        ui.horizontal(|ui| {
            if full {
                if ui
                    .add(icon_button(
                        ui,
                        &mut self.icons,
                        "minimize-2",
                        "Exit",
                        "Exit",
                    ))
                    .clicked()
                {
                    action = Some(Action::Full(root, false));
                }
            } else {
                if ui
                    .add(icon_button(
                        ui,
                        &mut self.icons,
                        "chevron-down",
                        "",
                        "Collapse",
                    ))
                    .on_hover_text("Collapse table")
                    .clicked()
                {
                    action = Some(Action::Fold(root));
                }
                if ui
                    .add(icon_button(
                        ui,
                        &mut self.icons,
                        "maximize-2",
                        "",
                        "Fullscreen",
                    ))
                    .on_hover_text("Fullscreen")
                    .clicked()
                {
                    action = Some(Action::Full(root, true));
                }
            }
            let (area, hit) = ui
                .allocate_exact_size(vec2(ui.available_width().max(16.), 30. * z), Sense::click());
            if self
                .draft
                .as_ref()
                .is_some_and(|d| d.index == root && d.table.is_none())
                && !self.outline_active
            {
                self.topic_editor(ui, area, z, ink, true);
            } else {
                ui.painter_at(area).text(
                    area.left_center(),
                    egui::Align2::LEFT_CENTER,
                    &self.work.doc.topics[root].title,
                    FontId::proportional(18. * z),
                    ink,
                );
                if let Some(a) = click(&hit, root) {
                    action = Some(a);
                }
            }
        });
        if ui.available_height() > 12. {
            egui::ScrollArea::both()
                .id_salt("records")
                .auto_shrink([false, false])
                .min_scrolled_height(8.)
                .show(ui, |ui| {
                    self.collection_grid(ui, &grid, z, &mut action);
                });
        }
        let ctx = ui.ctx();
        if let Some(a) = action {
            match a {
                Action::Select(i, _) if self.jump_source.is_some() => {
                    self.finish_jump_link(i, ctx);
                }
                Action::Select(i, _) if self.placing_share() => self.select(i),
                Action::Select(i, edit) => {
                    self.outline_active = false;
                    self.click_topic(
                        i,
                        ctx.input(|i| i.modifiers),
                        root..self.work.doc.branch_end(root),
                    );
                    if (edit
                        || (i != root
                            && (cfg!(target_os = "android")
                                || self.work.doc.topics[i].title.is_empty())))
                        && ctx.input(|s| s.modifiers.is_none())
                    {
                        self.edit();
                    }
                }
                Action::Context(i, pos) => {
                    self.link_from = None;
                    if !self.is_selected(i) {
                        self.select(i);
                    } else if self.selected != i {
                        self.select_more(i, true);
                    }
                    if cfg!(target_os = "android") {
                        self.touch_menu = Some(touch::Menu::Topic(i));
                    } else {
                        self.collection.menu = Some((self.work.doc.topics[i].id().to_owned(), pos));
                    }
                }
                Action::Fold(i) => {
                    self.select(i);
                    self.commit();
                    self.fold(i);
                }
                Action::Full(i, full) => self.show_collection(i, full),
                Action::Row(after) => self.collection_row(root, &grid, after, 0, true),
                Action::EditColumn(c) => self.column_form(root, Some(grid.columns[c].clone()), c),
                Action::InsertColumn(c) => self.column_form(root, None, c),
                Action::MoveColumn(c, to) => self.move_column(root, &grid, c, to),
                Action::DeleteColumn(c) => self.delete_column(root, &grid, c),
                Action::Empty(r, c) => self.open_cell(root, &grid.rows[r], c, &grid, true),
                Action::Files(i) => {
                    self.select(i);
                    self.dock(Dock::Files);
                }
                Action::Preview(source) => self.viewer = Some(images::Viewer::new(source)),
                Action::Reference(i) => {
                    self.select(i);
                    self.start_jump_link(true);
                }
                Action::Link(i, url) => {
                    self.select(i);
                    self.follow_link(&url, ctx);
                }
                Action::Jump(page, id) => self.follow_jump_link(&page, &id, ctx),
                Action::Task(i, byte) => {
                    self.select(i);
                    self.commit();
                    self.snapshot();
                    let t = &mut self.work.doc.topics[i];
                    if let Some(b) = byte {
                        crate::topic_markdown::toggle_task(&mut t.title, b);
                    } else {
                        t.checked = Some(!t.checked.unwrap_or(false));
                    }
                }
            }
            ctx.request_repaint();
        }
    }
}
