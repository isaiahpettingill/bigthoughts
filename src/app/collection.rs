//! Embedded collections share the document, selection, undo and title editor
//! with the map. Only the viewport and uncommitted form live outside the branch.
use super::*;
mod model;
mod render;
use model::{Column, Grid};

#[derive(Default)]
pub(super) struct State {
    full: Option<String>,
    heights: HashMap<u64, f32>,
    column: Option<ColumnForm>,
    menu: Option<(String, Pos2)>,
}
impl State {
    pub fn leave_fullscreen(&mut self) {
        self.full = None;
    }
    pub fn modal(&self) -> bool {
        self.column.is_some()
    }
}
struct ColumnForm {
    root: String,
    column: Column,
    insert_at: Option<usize>,
}
const TYPES: [&str; 7] = [
    "Node",
    "Text",
    "Numeric",
    "Category",
    "Boolean",
    "Date",
    "Reference",
];

fn owner(doc: &Document, mut i: usize) -> Option<usize> {
    loop {
        if doc.topics.get(i)?.collection() {
            return Some(i);
        }
        if i == 0 {
            return None;
        }
        i = placement::parent(doc, i);
    }
}
impl BigThoughts {
    pub(super) fn selected_cell(&self) -> bool {
        let i = self.selected;
        i > 0 && self.work.doc.topics[placement::parent(&self.work.doc, i)].embedded()
    }
    pub(super) fn paste_cell(&mut self, text: &str) {
        self.commit();
        if self.work.doc.topics[self.selected].title != text {
            self.snapshot();
            self.work.doc.topics[self.selected].title = text.into();
        }
        self.reveal = true;
    }
    pub(super) fn add_collection(&mut self, child: bool) {
        if self
            .graph_root(self.selected)
            .is_some_and(|root| child || root != self.selected)
        {
            return;
        }
        self.outline_active = false;
        self.add(child, false);
        self.work.doc.topics[self.selected].title = "Table".into();
        self.draft = None;
        self.initialize_table();
        self.edit();
        if let Some(d) = &mut self.draft {
            d.created = true;
        }
    }
    pub(super) fn convert_to_table(&mut self) {
        if self.work.doc.topics[self.selected].collection()
            || self.graph_root(self.selected).is_some()
        {
            return;
        }
        self.commit();
        self.snapshot();
        self.outline_active = false;
        self.link_from = None;
        self.initialize_table();
    }
    fn initialize_table(&mut self) {
        let root = self.selected;
        model::initialize(&mut self.work.doc, root);
        self.reveal = true;
        self.collection.full = None;
        self.view.fit = false;
        if self.view.zoom < 0.65 {
            self.view.zoom = 0.8;
        }
        if root != 0 && owner(&self.work.doc, placement::parent(&self.work.doc, root)).is_some() {
            self.collection.full = Some(self.work.doc.topics[root].id().into());
        }
    }
    fn show_collection(&mut self, root: usize, full: bool) {
        self.select(root);
        self.commit();
        if self.work.doc.topics[root].folded() {
            self.fold(root);
        }
        self.collection.full = full.then(|| self.work.doc.topics[root].id().to_owned());
        self.reveal = true;
    }
    pub(super) fn full_collection(&mut self) -> Option<usize> {
        let id = self.collection.full.as_deref()?;
        if let Some(i) = self
            .work
            .doc
            .topics
            .iter()
            .position(|t| t.id() == id && t.embedded())
            && (i..self.work.doc.branch_end(i)).contains(&self.selected)
        {
            return Some(i);
        }
        self.collection.full = None;
        None
    }
    fn collection_row(
        &mut self,
        root: usize,
        grid: &Grid,
        after: Option<usize>,
        col: usize,
        edit: bool,
    ) {
        self.commit();
        self.snapshot();
        self.work.doc.topics[root].fields.remove("folded");
        let first = grid.insert_after(&mut self.work.doc, root, after);
        self.selected = first + col.min(grid.columns.len() - 1);
        self.reveal = true;
        if edit {
            self.edit();
            if let Some(d) = &mut self.draft {
                d.created = true;
            }
        }
    }
    fn open_cell(&mut self, root: usize, row: &model::Record, col: usize, grid: &Grid, edit: bool) {
        let i = if let Some(i) = row.cells[col] {
            i
        } else {
            self.commit();
            self.snapshot();
            model::add_cell(&mut self.work.doc, root, row.id, grid.columns[col].id)
        };
        self.select(i);
        self.reveal = true;
        if edit {
            self.edit();
        }
    }
    pub(super) fn collection_keys(&mut self, ctx: &egui::Context, command: Option<&str>) -> bool {
        if !ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))
        }) || self.outline_active
            || self.editing_table()
            || (self.draft.is_none() && ctx.text_edit_focused())
        {
            return false;
        }
        if self.draft.is_none()
            && ctx.input(|i| i.key_pressed(Key::Escape))
            && self.jump_source.is_none()
            && self.link_from.is_none()
            && let Some(root) = self.full_collection()
        {
            self.show_collection(root, false);
            return true;
        }
        let Some(root) = owner(&self.work.doc, self.selected) else {
            return false;
        };
        if !self.work.doc.topics[root].embedded() {
            return false;
        }
        if root == self.selected {
            if command == Some("Child")
                || (self.draft.is_some() && command == Some("Sibling after"))
            {
                ctx.input_mut(|i| {
                    i.events.retain(|e| {
                        !matches!(
                            e,
                            egui::Event::Key {
                                pressed: true,
                                key: Key::Tab | Key::Enter,
                                ..
                            }
                        )
                    })
                });
                let grid = Grid::read(&self.work.doc, root);
                let edit = command != Some("Child");
                if let Some(row) = grid.rows.first() {
                    self.open_cell(root, row, 0, &grid, edit);
                } else {
                    self.collection_row(root, &grid, None, 0, edit);
                }
                return true;
            }
            return false;
        }
        let Some((dx, dy)) = ctx.input(|i| {
            if i.modifiers.command || i.modifiers.alt || i.modifiers.ctrl {
                return None;
            }
            if i.key_pressed(Key::Tab) {
                return Some((if i.modifiers.shift { -1 } else { 1 }, 0));
            }
            if !i.modifiers.shift && i.key_pressed(Key::Enter) {
                return Some((0, 1));
            }
            if self.draft.is_some() || i.modifiers.shift {
                return None;
            }
            match command {
                Some("Move right") => Some((1, 0)),
                Some("Move left") => Some((-1, 0)),
                Some("Move down") => Some((0, 1)),
                Some("Move up") => Some((0, -1)),
                _ => None,
            }
        }) else {
            return false;
        };
        let grid = Grid::read(&self.work.doc, root);
        let Some((row, col)) = grid.locate(self.selected) else {
            return false;
        };
        let (tab, enter) = ctx.input(|i| (i.key_pressed(Key::Tab), i.key_pressed(Key::Enter)));
        if tab || enter {
            if let Some(id) = ctx.memory(|m| m.focused()) {
                ctx.memory_mut(|m| m.surrender_focus(id));
            }
            self.commit();
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        egui::Event::Key {
                            pressed: true,
                            key: Key::Tab | Key::Enter,
                            ..
                        }
                    )
                })
            });
        }
        if enter {
            self.collection_row(root, &grid, Some(row), col, true);
            return true;
        }
        let width = grid.columns.len() as isize;
        let mut c = col as isize + dx;
        let mut r = row as isize + dy;
        if tab {
            r += c.div_euclid(width);
            c = c.rem_euclid(width);
        }
        if r >= 0 && (0..width).contains(&c) {
            if let Some(record) = grid.rows.get(r as usize) {
                self.open_cell(root, record, c as usize, &grid, false);
            } else if tab {
                self.collection_row(root, &grid, None, 0, false);
            }
        }
        true
    }
    fn column_form(&mut self, root: usize, column: Option<Column>, at: usize) {
        self.commit();
        self.outline_active = false;
        if column.is_none()
            && self.work.doc.topics[root].fields["collection"]["columns"]
                .as_array()
                .is_some_and(|v| v.len() >= 128)
        {
            self.notice = Some("Maximum 128 columns".into());
            return;
        }
        self.collection.column = Some(ColumnForm {
            root: self.work.doc.topics[root].id().into(),
            insert_at: column.is_none().then_some(at),
            column: column.unwrap_or_else(|| Column::new(String::new())),
        });
    }
    pub(super) fn column_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut form) = self.collection.column.take() else {
            return;
        };
        let Some(root) = self
            .work
            .doc
            .topics
            .iter()
            .position(|t| t.id() == form.root && t.collection())
        else {
            return;
        };
        let mut save = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("collection column")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 50.).clamp(230., 340.));
            ui.heading(if form.insert_at.is_some() {
                "Add column"
            } else {
                "Edit column"
            });
            let field = modal_field(
                ui,
                egui::TextEdit::singleline(&mut form.column.name)
                    .hint_text("Column name")
                    .desired_width(f32::INFINITY),
            );
            egui::ComboBox::from_label("Type")
                .selected_text(&form.column.kind)
                .show_ui(ui, |ui| {
                    for kind in TYPES {
                        ui.selectable_value(&mut form.column.kind, kind.into(), kind);
                    }
                });
            let sort = [(0, "None"), (1, "Ascending"), (-1, "Descending")];
            egui::ComboBox::from_label("Sort")
                .selected_text(
                    sort.iter()
                        .find(|(k, _)| *k == form.column.sort)
                        .map_or("None", |(_, label)| *label),
                )
                .show_ui(ui, |ui| {
                    for (value, label) in sort {
                        ui.selectable_value(&mut form.column.sort, value, label);
                    }
                });
            modal_actions(ui, |ui| {
                let valid = !form.column.name.trim().is_empty();
                save = ui
                    .add_enabled(
                        valid,
                        egui::Button::new(if form.insert_at.is_some() {
                            "Add"
                        } else {
                            "Save"
                        }),
                    )
                    .clicked()
                    || valid && field.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter));
                cancel = ui.button("Cancel").clicked();
            });
        });
        if save {
            let mut grid = Grid::read(&self.work.doc, root);
            if form.column.sort != 0 {
                for col in &mut grid.columns {
                    col.sort = 0;
                }
            }
            self.select(root);
            self.snapshot();
            if let Some(at) = form.insert_at {
                grid.pin_first_column(&mut self.work.doc);
                if !grid.rows.is_empty() && self.work.doc.topics[root].embedded() {
                    self.selected = self.work.doc.branch_end(root);
                    self.reveal = true;
                }
                model::add_column(&mut self.work.doc, root, &grid.rows, form.column.id);
                grid.columns.insert(at.min(grid.columns.len()), form.column);
            } else if let Some(target) = grid.columns.iter_mut().find(|c| c.id == form.column.id) {
                *target = form.column;
            }
            self.work.doc.topics[root]
                .fields
                .get_mut("collection")
                .unwrap()["columns"] = json!(grid.columns);
        } else if !cancel && !modal.should_close() {
            self.collection.column = Some(form);
        }
    }
    fn delete_cells(&mut self, root: usize, indices: Vec<usize>) {
        self.commit();
        self.select(root);
        if let Some((&first, rest)) = indices.split_first() {
            self.selected = first;
            self.extra = rest
                .iter()
                .map(|&i| self.work.doc.topics[i].id().to_owned())
                .collect();
            self.remove_selected();
            self.selected = root;
        } else {
            self.snapshot();
        }
    }
    fn move_column(&mut self, root: usize, grid: &Grid, from: usize, to: usize) {
        self.commit();
        self.snapshot();
        grid.pin_first_column(&mut self.work.doc);
        self.work.doc.topics[root]
            .fields
            .get_mut("collection")
            .unwrap()["columns"]
            .as_array_mut()
            .unwrap()
            .swap(from, to);
    }
    fn delete_column(&mut self, root: usize, grid: &Grid, c: usize) {
        self.delete_cells(root, grid.rows.iter().filter_map(|r| r.cells[c]).collect());
        self.work.doc.topics[root]
            .fields
            .get_mut("collection")
            .unwrap()["columns"]
            .as_array_mut()
            .unwrap()
            .remove(c);
    }
    pub(super) fn collection_menu(&mut self, ui: &mut Ui, i: usize) {
        for name in ["Child table", "Sibling table", "Convert to table"] {
            if name == "Convert to table" && self.work.doc.topics[i].collection() {
                continue;
            }
            if ui
                .add(egui::Button::new(name).shortcut_text(self.keys.label(name)))
                .clicked()
            {
                ui.close();
                self.run_command(ui.ctx(), name);
                return;
            }
        }
        let Some(root) = owner(&self.work.doc, i) else {
            return;
        };
        ui.separator();
        let full = self.collection.full.as_deref() == Some(self.work.doc.topics[root].id());
        if ui
            .button(if full {
                "Exit fullscreen"
            } else {
                "Fullscreen"
            })
            .clicked()
        {
            ui.close();
            self.show_collection(root, !full);
            return;
        }
        if ui
            .button(if self.work.doc.topics[root].folded() {
                "Expand table"
            } else {
                "Collapse table"
            })
            .clicked()
        {
            ui.close();
            self.select(root);
            self.fold(root);
            return;
        }
        let grid = Grid::read(&self.work.doc, root);
        if ui.button("Add row").clicked() {
            ui.close();
            self.collection_row(root, &grid, grid.locate(i).map(|(r, _)| r), 0, true);
            return;
        }
        if ui.button("Add column…").clicked() {
            ui.close();
            self.column_form(root, None, grid.columns.len());
            return;
        }
        if i == root && grid.columns.len() > 1 {
            ui.menu_button("Delete column", |ui| {
                for (c, column) in grid.columns.iter().enumerate() {
                    if ui.button(&column.name).clicked() {
                        self.delete_column(root, &grid, c);
                        ui.close();
                        break;
                    }
                }
            });
        }
        if let Some((r, c)) = grid.locate(i) {
            if ui.button("Edit column…").clicked() {
                ui.close();
                self.column_form(root, Some(grid.columns[c].clone()), c);
                return;
            }
            if ui.button("Delete row").clicked() {
                ui.close();
                self.delete_cells(root, grid.rows[r].cells.iter().flatten().copied().collect());
                return;
            }
            if grid.columns.len() > 1 && ui.button("Delete column").clicked() {
                ui.close();
                self.delete_column(root, &grid, c);
                return;
            }
        }
        if grid.columns.len() == 4 && ui.button("Vocabulary headers").clicked() {
            self.commit();
            self.snapshot();
            ui.close();
            let schema = self.work.doc.topics[root]
                .fields
                .get_mut("collection")
                .unwrap();
            for (c, name) in ["English", "Spanish", "Portuguese", "Notes"]
                .iter()
                .enumerate()
            {
                schema["columns"][c]["name"] = json!(name);
            }
        }
    }
    pub(super) fn collection_popup(&mut self, ui: &mut Ui) {
        let Some((id, pos)) = self.collection.menu.take() else {
            return;
        };
        let Some(i) = self.work.doc.topics.iter().position(|t| t.id() == id) else {
            return;
        };
        let mut open = true;
        egui::Popup::new(
            egui::Id::unique("collection context"),
            ui.ctx().clone(),
            pos,
            ui.layer_id(),
        )
        .kind(egui::PopupKind::Menu)
        .open_bool(&mut open)
        .layout(egui::Layout::top_down_justified(egui::Align::Min))
        .show(|ui| self.topic_menu(ui, i));
        if open {
            self.collection.menu = Some((id, pos));
        }
    }
}
