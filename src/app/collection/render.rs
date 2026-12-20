use super::*;

enum Action {
    Select(usize, bool),
    Context(usize, Pos2),
    Fold(usize),
    Full(usize, bool),
    Row,
    Column(Option<Column>),
    View(&'static str),
    Empty(usize, usize),
    Reference(usize),
    Link(usize, String),
    Jump(String, String),
    Files(usize),
    Task(usize, Option<usize>),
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
    fn cell_height(&mut self, ctx: &egui::Context, i: usize, w: f32, z: f32) -> f32 {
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
        let width = (w - 40. * z).max(32.);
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
            font * 1.5
        } else {
            let heights = &mut self.collection.heights;
            if heights.len() > 8192 {
                heights.clear();
            }
            let key = egui::util::hash((text, width.to_bits(), font.to_bits()));
            *heights.entry(key).or_insert_with(measure)
        };
        (h + 20. * z
            + if t.string("graphic").is_some() {
                88. * z
            } else {
                0.
            })
        .max(44. * z)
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
            visuals.selection.stroke
        } else if hit.hovered() {
            visuals.widgets.hovered.bg_stroke
        } else {
            visuals.widgets.noninteractive.bg_stroke
        };
        p.rect(rect, 6., fill, edge, egui::StrokeKind::Inside);
        if let Some(a) = click(&hit, i) {
            *action = Some(a);
        }
        let mut body = rect.shrink(5. * z);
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
        if t.string("graphic").is_some() {
            let image = Rect::from_min_size(body.min, vec2(body.width(), 82. * z));
            self.graphic(&p, &t, image, hit.hovered(), false, ui.input(|i| i.time));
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
                });
            }
        }
    }
    fn collection_grid(
        &mut self,
        ui: &mut Ui,
        grid: &Grid,
        cards: bool,
        z: f32,
        action: &mut Option<Action>,
    ) {
        let count = grid.columns.len();
        let width = ui.available_width();
        let col = if cards {
            (width - 15.).max(220. * z)
        } else {
            ((width - 15.) / count as f32).max(162. * z)
        };
        let start = ui.cursor().min;
        let mut y = start.y;
        let header =
            |ui: &mut Ui, c: usize, x: f32, y: f32, w: f32, action: &mut Option<Action>| {
                let rect = Rect::from_min_size(pos2(x, y), vec2(w, 32. * z)).shrink(2.);
                if ui.is_rect_visible(rect) {
                    let column = &grid.columns[c];
                    let label = if column.kind == "Node" {
                        column.name.clone()
                    } else {
                        format!("{} · {}", column.name, column.kind)
                    };
                    if ui
                        .put(
                            rect,
                            egui::Button::new(egui::RichText::new(label).strong().size(14. * z))
                                .truncate(),
                        )
                        .clicked()
                    {
                        *action = Some(Action::Column(Some(column.clone())));
                    }
                }
            };
        if !cards {
            for c in 0..count {
                header(ui, c, start.x + c as f32 * col, y, col, action);
            }
            y += 34. * z;
        }
        for (r, row) in grid.rows.iter().enumerate() {
            let mut bottom = y;
            for (c, cell) in row.cells.iter().enumerate() {
                let x = start.x + if cards { 0. } else { c as f32 * col };
                let mut top = y;
                if cards {
                    header(ui, c, x, top, col, action);
                    top += 34. * z;
                }
                if let Some(i) = *cell {
                    for j in visible(&self.work.doc, i) {
                        let indent = ((self.work.doc.topics[j].depth
                            - self.work.doc.topics[i].depth)
                            as f32
                            * 14.
                            * z)
                            .min(col * 0.38);
                        let w = col - indent - 6.;
                        let h = self.cell_height(ui.ctx(), j, w, z);
                        let rect = Rect::from_min_size(pos2(x + indent + 3., top), vec2(w, h));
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
                        top += h + 4.;
                    }
                } else {
                    let rect = Rect::from_min_size(pos2(x + 3., top), vec2(col - 6., 44. * z));
                    if ui.is_rect_visible(rect)
                        && ui
                            .put(rect, icon_button(ui, &mut self.icons, "plus", "", "Add"))
                            .clicked()
                    {
                        *action = Some(Action::Empty(r, c));
                    }
                    top += 44. * z + 4.;
                }
                bottom = bottom.max(top);
                if cards {
                    y = bottom;
                }
            }
            y = bottom + if cards { 14. * z } else { 2. };
        }
        ui.expand_to_include_rect(Rect::from_min_max(
            start,
            pos2(start.x + col * if cards { 1. } else { count as f32 }, y),
        ));
    }
    fn collection_chart(&self, ui: &mut Ui, grid: &Grid) {
        for (c, col) in grid.columns.iter().enumerate() {
            if col.kind != "Numeric" && grid.columns.iter().any(|v| v.kind == "Numeric") {
                continue;
            }
            ui.strong(&col.name);
            let mut values = vec![];
            if col.kind == "Numeric" {
                for row in &grid.rows {
                    if let Some(i) = row.cells[c]
                        && let Ok(v) = self.work.doc.topics[i].title.trim().parse::<f64>()
                        && v.is_finite()
                    {
                        let label = row.cells[0]
                            .map(|j| self.work.doc.topics[j].title.clone())
                            .unwrap_or_default();
                        values.push((label, v));
                    }
                }
            } else {
                let mut counts = std::collections::BTreeMap::<String, usize>::new();
                for i in grid.rows.iter().filter_map(|row| row.cells[c]) {
                    let t = &self.work.doc.topics[i];
                    let label = if col.kind == "Boolean" {
                        t.checked.unwrap_or(false).to_string()
                    } else {
                        t.title.trim().into()
                    };
                    if !label.is_empty() {
                        *counts.entry(label).or_default() += 1;
                    }
                }
                values.extend(counts.into_iter().map(|(k, v)| (k, v as f64)));
            }
            let max = values
                .iter()
                .map(|(_, v)| v.abs())
                .fold(0., f64::max)
                .max(f64::MIN_POSITIVE);
            for (name, value) in values {
                ui.horizontal(|ui| {
                    ui.add_sized([156., 23.], egui::Label::new(name).truncate());
                    let (bar, _) = ui.allocate_exact_size(vec2(200., 16.), Sense::hover());
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            bar.min,
                            vec2(bar.width() * (value.abs() / max) as f32, bar.height()),
                        ),
                        3.,
                        if value < 0. {
                            ui.visuals().error_fg_color
                        } else {
                            ui.visuals().selection.bg_fill
                        },
                    );
                    ui.label(value.to_string());
                });
            }
        }
    }
    pub(in crate::app) fn render_collection(
        &mut self,
        ui: &mut Ui,
        root: usize,
        rect: Rect,
        full: bool,
    ) {
        let t = &self.work.doc.topics[root];
        let view = if model::view(t) == "Chart"
            && self.selected != root
            && (root..self.work.doc.branch_end(root)).contains(&self.selected)
        {
            "Table"
        } else {
            model::view(t)
        }
        .to_owned();
        let mut panel = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("collection", t.id(), full))
                .max_rect(rect.shrink(5.))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        panel.shrink_clip_rect(rect.shrink(3.));
        let ui = &mut panel;
        let ink = ui.visuals().text_color();
        ui.painter().rect_filled(rect, 7., ui.visuals().panel_fill);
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
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("view")
                .width(78.)
                .selected_text(&view)
                .show_ui(ui, |ui| {
                    for v in VIEWS {
                        if ui.selectable_label(view == v, v).clicked() {
                            action = Some(Action::View(v));
                        }
                    }
                });
            if ui
                .add(icon_button(ui, &mut self.icons, "plus", "Row", "Add row"))
                .clicked()
            {
                action = Some(Action::Row);
            }
            if ui
                .add(icon_button(
                    ui,
                    &mut self.icons,
                    "plus",
                    "Column",
                    "Add column",
                ))
                .clicked()
            {
                action = Some(Action::Column(None));
            }
        });
        if ui.available_height() > 12. {
            egui::ScrollArea::both()
                .id_salt(("records", &view))
                .auto_shrink([false, false])
                .min_scrolled_height(8.)
                .show(ui, |ui| {
                    if view == "Chart" {
                        self.collection_chart(ui, &grid);
                    } else {
                        self.collection_grid(ui, &grid, view == "Cards", z, &mut action);
                    }
                });
        }
        let ctx = ui.ctx();
        if let Some(a) = action {
            match a {
                Action::Select(i, _) if self.jump_source.is_some() => {
                    self.finish_jump_link(i, ctx);
                }
                Action::Select(i, edit) => {
                    self.outline_active = false;
                    self.click_topic(
                        i,
                        ctx.input(|i| i.modifiers),
                        root..self.work.doc.branch_end(root),
                    );
                    if (edit || (i != root && self.work.doc.topics[i].title.is_empty()))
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
                Action::View(view) => self.collection_view(root, view),
                Action::Row => self.collection_row(root, 0),
                Action::Column(col) => self.column_form(root, col),
                Action::Empty(r, c) => self.open_cell(root, &grid.rows[r], c, &grid, true),
                Action::Files(i) => {
                    self.select(i);
                    self.dock(Dock::Files);
                }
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
