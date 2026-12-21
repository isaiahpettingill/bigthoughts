use super::*;
use pulldown_cmark::{Alignment, Event, Options, Tag, TagEnd};
use std::ops::Range;

const MAX_CELLS: usize = 4096;

pub(super) struct Sheet {
    range: Range<usize>,
    align: Vec<Alignment>,
    rows: Vec<Vec<String>>,
    current: (usize, usize),
    focus: bool,
    session: Option<u64>,
}

impl Sheet {
    pub(super) fn typed(source: &str, before: usize, enter: bool) -> Option<Self> {
        // Don't steal focus while a separator is only partially typed.
        let last = source.lines().next_back()?.trim();
        let separator = last.ends_with('|')
            && last.contains('-')
            && last
                .chars()
                .all(|c| matches!(c, '-' | ':' | '|' | ' ' | '\t'));
        if enter || separator || source.len().saturating_sub(before) > 4 {
            Self::parse(source)
        } else {
            None
        }
    }
    pub(super) fn parse(source: &str) -> Option<Self> {
        if !source.contains('|') || !source.contains('\n') {
            return None;
        }
        // Use the renderer's ranges, not split('|'): TeX and Typst absolute
        // values, escaped pipes and Markdown links belong to the cell.
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut table = None;
        let mut depth = 0usize;
        let mut row_end = 0;
        let mut consumed = 0;
        for (event, range) in
            crate::markup::events(source, Options::ENABLE_TABLES | Options::ENABLE_MATH)
        {
            match event {
                Event::Start(Tag::Table(align)) if depth == 0 => {
                    if align.is_empty() || align.len() > MAX_CELLS / 2 {
                        return None;
                    }
                    let end =
                        range.start + source[range.clone()].trim_end_matches(['\n', '\r']).len();
                    table = Some((range.start..end, align));
                }
                Event::Start(Tag::TableHead | Tag::TableRow) if table.is_some() => {
                    if (rows.len() + 1) * table.as_ref()?.1.len() > MAX_CELLS {
                        return None;
                    }
                    row_end = range.end;
                    consumed = range.start;
                    rows.push(Vec::new());
                }
                Event::Start(Tag::TableCell) if table.is_some() => {
                    consumed = range.end;
                    rows.last_mut()?.push(source[range].trim().to_owned())
                }
                Event::End(TagEnd::TableRow | TagEnd::TableHead) if table.is_some() => {
                    // GFM ignores excess cells; never silently discard them on edit.
                    if consumed < row_end && !matches!(source[consumed..row_end].trim(), "" | "|") {
                        return None;
                    }
                }
                Event::End(TagEnd::Table) if table.is_some() => break,
                Event::Start(_) => depth += 1,
                Event::End(_) => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        let (range, align) = table?;
        if rows.is_empty() || rows.iter().any(|r| r.len() != align.len()) {
            return None;
        }
        let empty = rows.len() == 1;
        if empty {
            rows.push(vec![String::new(); align.len()]);
        }
        Some(Self {
            range,
            align,
            rows,
            current: (usize::from(empty), 0),
            focus: true,
            session: None,
        })
    }

    fn store(&mut self, source: &mut String) {
        let newline = if source[self.range.clone()].contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut out = String::new();
        for (i, row) in self.rows.iter().enumerate() {
            if i != 0 {
                out.push_str(newline);
            }
            out.push('|');
            for cell in row {
                out.push(' ');
                let math = crate::math_source::all(cell);
                let mut escaped = false;
                for (at, c) in cell.char_indices() {
                    if c == '|' && !escaped && !math.iter().any(|m| m.source.contains(&at)) {
                        out.push('\\');
                    }
                    out.push(if matches!(c, '\r' | '\n') { ' ' } else { c });
                    escaped = c == '\\' && !escaped;
                }
                out.push_str(" |");
            }
            if i == 0 {
                out.push_str(newline);
                out.push('|');
                for a in &self.align {
                    out.push_str(match a {
                        Alignment::Left => " :--- |",
                        Alignment::Center => " :---: |",
                        Alignment::Right => " ---: |",
                        Alignment::None => " --- |",
                    });
                }
            }
        }
        source.replace_range(self.range.clone(), &out);
        self.range.end = self.range.start + out.len();
    }

    fn add_row(&mut self, at: usize) {
        if (self.rows.len() + 1) * self.align.len() <= MAX_CELLS {
            self.rows.insert(at, vec![String::new(); self.align.len()]);
            self.current.0 = at;
        }
        self.focus = true;
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        source: &mut String,
        math: &writer::MathCache,
        icons: &mut Icons,
    ) {
        let ctx = ui.ctx().clone();
        let session = *self
            .session
            .get_or_insert_with(|| ctx.cumulative_frame_nr());
        let base = ui.make_persistent_id(("table cells", session));
        let cols = self.align.len();
        let mut changed = false;
        let (r, c) = self.current;
        if ctx.memory(|m| m.has_focus(base.with((r, c)))) {
            let key = ctx.input_mut(|i| {
                [Key::Tab, Key::Enter].into_iter().find_map(|k| {
                    let shift = i.modifiers.shift;
                    i.consume_key(
                        if shift {
                            egui::Modifiers::SHIFT
                        } else {
                            egui::Modifiers::NONE
                        },
                        k,
                    )
                    .then_some((k, shift))
                })
            });
            if let Some((key, back)) = key {
                let step = if key == Key::Tab { 1 } else { cols };
                let pos = r * cols + c;
                let next = if back {
                    pos.checked_sub(step).unwrap_or(pos)
                } else {
                    pos + step
                };
                if next / cols >= self.rows.len() {
                    self.add_row(self.rows.len());
                    changed = true;
                }
                self.current = ((next / cols).min(self.rows.len() - 1), next % cols);
                self.focus = true;
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    (self.rows.len() + 1) * cols <= MAX_CELLS,
                    icon_button(ui, icons, "plus", "Row", "Add row"),
                )
                .clicked()
            {
                self.add_row(self.current.0 + 1);
                changed = true;
            }
            if ui
                .add_enabled(
                    (cols + 1) * self.rows.len() <= MAX_CELLS,
                    icon_button(ui, icons, "plus", "Column", "Add column"),
                )
                .clicked()
            {
                self.current.1 += 1;
                self.align.insert(self.current.1, Alignment::None);
                for row in &mut self.rows {
                    row.insert(self.current.1, String::new());
                }
                changed = true;
                self.focus = true;
            }
            if ui
                .add_enabled(
                    self.current.0 > 0,
                    icon_button(ui, icons, "minus", "Row", "Remove row"),
                )
                .clicked()
            {
                self.rows.remove(self.current.0);
                self.current.0 = self.current.0.min(self.rows.len() - 1);
                changed = true;
                self.focus = true;
            }
            if ui
                .add_enabled(
                    self.align.len() > 1,
                    icon_button(ui, icons, "minus", "Column", "Remove column"),
                )
                .clicked()
            {
                self.align.remove(self.current.1);
                for row in &mut self.rows {
                    row.remove(self.current.1);
                }
                self.current.1 = self.current.1.min(self.align.len() - 1);
                changed = true;
                self.focus = true;
            }
        });
        if self.focus {
            ui.memory_mut(|m| m.request_focus(base.with(self.current)));
        }
        let width =
            ((ui.available_width() - 24.) / self.align.len() as f32 - 12.).clamp(110., 300.);
        egui::ScrollArea::both()
            .id_salt(base)
            .max_height((ctx.content_rect().height() - 180.).clamp(62., 480.))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(2., 2.);
                for (r, row) in self.rows.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [24., 28.],
                            egui::Label::new(if r == 0 { "#".into() } else { r.to_string() }),
                        );
                        for (c, cell) in row.iter_mut().enumerate() {
                            let id = base.with((r, c));
                            let focus = self.focus && self.current == (r, c);
                            if focus {
                                self.focus = false;
                            }
                            let color = ui.visuals().text_color();
                            let font = if r == 0 {
                                egui::TextStyle::Button
                            } else {
                                egui::TextStyle::Body
                            }
                            .resolve(ui.style());
                            let mut previews = Vec::new();
                            let mut layout = |ui: &Ui, text: &dyn egui::TextBuffer, w| {
                                math_edit::layout(
                                    ui,
                                    text.as_str(),
                                    w,
                                    egui::TextFormat::simple(font.clone(), color),
                                    egui::Align::LEFT,
                                    None,
                                    &mut previews,
                                )
                            };
                            let mut edit = egui::TextEdit::singleline(cell)
                                .id(id)
                                .font(font.clone())
                                .desired_width(width)
                                .lock_focus(true)
                                .margin(egui::Margin::symmetric(5, 6));
                            let active = ui.memory(|m| m.has_focus(id));
                            if !active {
                                edit = edit.layouter(&mut layout);
                            }
                            let out = edit.show(ui);
                            touch::selection::update(&out, cell);
                            if !active {
                                math_edit::paint(
                                    ui, &out, cell, None, previews, math, &font, color,
                                );
                            }
                            if out.response.has_focus() {
                                self.current = (r, c);
                            }
                            if focus {
                                out.response.scroll_to_me(None);
                            }
                            changed |= out.response.changed();
                        }
                    });
                }
            });
        if changed {
            self.store(source);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str =
        "| Transformation | Jacobian Shape |\n| --- | --- |\n| %bb(R) -> bb(R)% |  %1 times 1% |";
    #[test]
    fn jacobian_table_renders_two_native_equations() {
        use crate::topic_markdown::{Block, parse};
        let rich = parse(SAMPLE).unwrap();
        let [Block::Table(table)] = rich.0.as_slice() else {
            panic!()
        };
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[1].len(), 2);
        for cell in &table.rows[1] {
            let [span] = cell.as_slice() else { panic!() };
            assert_eq!(span.math, Some(true));
            assert!(crate::formula::formula(&span.text, true).is_some());
        }
        let sheet = Sheet::parse(SAMPLE).unwrap();
        assert_eq!(sheet.rows[1], ["%bb(R) -> bb(R)%", "%1 times 1%"]);
    }
    #[test]
    fn sheet_edit_preserves_alignment_pipes_and_surrounding_text() {
        let mut text =
            "Title\n\n| A | B |\n| :---: | ---: |\n| $|x|$ | %|y|% |\n\nAfter".to_string();
        let mut sheet = Sheet::parse(&text).unwrap();
        sheet.add_row(2);
        sheet.rows[2][0] = "a|b".into();
        sheet.store(&mut text);
        assert_eq!(
            text,
            "Title\n\n| A | B |\n| :---: | ---: |\n| $|x|$ | %|y|% |\n| a\\|b |  |\n\nAfter"
        );
        assert_eq!(Sheet::parse(&text).unwrap().rows.len(), 3);
        assert!(Sheet::parse("A|B\n---|---\na|b|unexpected").is_none());
        assert!(Sheet::parse("```\nA|B\n---|---\n```").is_none());
    }
    #[test]
    fn sheet_keyboard_navigation() {
        let ctx = egui::Context::default();
        let mut text = "| Transformation | Jacobian |\n| --- | ---".to_string();
        assert!(Sheet::typed(&text, text.len() - 1, false).is_none());
        assert!(Sheet::typed(&format!("{text} |"), text.len() + 1, false).is_some());
        let mut sheet = Sheet::typed(&text, text.len(), true).unwrap();
        let math = Default::default();
        let mut icons = Icons::new();
        for (key, position) in [
            (None, (1, 0)),
            (Some(Key::Tab), (1, 1)),
            (Some(Key::Enter), (2, 1)),
        ] {
            let mut raw = egui::RawInput::default();
            if let Some(key) = key {
                raw.events.push(egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            ctx.run_ui(raw, |ui| sheet.show(ui, &mut text, &math, &mut icons))
                .textures_delta
                .clear();
            assert_eq!(sheet.current, position);
            let mut input = egui::RawInput::default();
            input.events.push(egui::Event::Text("x".into()));
            ctx.run_ui(input, |ui| sheet.show(ui, &mut text, &math, &mut icons))
                .textures_delta
                .clear();
            assert_eq!(sheet.rows[position.0][position.1], "x");
        }
        assert_eq!(sheet.rows.len(), 3);
        assert_eq!(Sheet::parse(&text).unwrap().rows, sheet.rows);
    }
}

impl BigThoughts {
    pub(super) fn editing_table(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| d.table.is_some())
    }
    pub(super) fn table_dialog(&mut self, ctx: &egui::Context) {
        let Some(d) = &mut self.draft else { return };
        let Some(sheet) = &mut d.table else { return };
        if sheet.session.is_none() {
            // An inline paste or final separator keystroke can open this modal
            // in the same frame. It already belongs to the Markdown buffer.
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        egui::Event::Paste(_)
                            | egui::Event::Text(_)
                            | egui::Event::Key {
                                key: Key::Enter,
                                ..
                            }
                    )
                })
            });
        }
        let mut done = false;
        let mut raw = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::unique("topic table")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.).clamp(
                180.,
                (sheet.align.len() as f32 * 240. + 40.).clamp(360., 880.),
            ));
            sheet.show(ui, &mut d.text, &self.math, &mut self.icons);
            ui.separator();
            modal_actions(ui, |ui| {
                done = ui.button("Done").clicked();
                cancel = ui.button("Cancel").clicked();
                raw = ui.button("Source").clicked();
            });
        });
        if done {
            self.commit();
        } else if raw {
            d.table = None;
            d.begin = true;
            self.layout_cache = None;
        } else if cancel || modal.should_close() {
            self.draft = None;
            self.layout_cache = None;
        }
    }
}
