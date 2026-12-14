use super::*;
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use latex_rust::{MathFont, SvgOptions};
use pulldown_cmark::{Event, Options, Parser, Tag};

// Keep the original source (including whitespace) instead of round-tripping a
// Markdown AST. Lists, tables and fenced code are single edit regions.
fn blocks(source: &str) -> Vec<String> {
    let mut starts = vec![0];
    let mut depth = 0usize;
    for (ev, r) in Parser::new_ext(
        source,
        Options::ENABLE_GFM
            | Options::ENABLE_TABLES
            | Options::ENABLE_MATH
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_STRIKETHROUGH,
    )
    .into_offset_iter()
    {
        if depth == 0 && r.start > 0 && source[..r.start].ends_with('\n') {
            starts.push(r.start);
        }
        match ev {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    starts.push(source.len());
    starts
        .windows(2)
        .map(|w| source[w[0]..w[1]].to_string())
        .collect()
}
fn formula(tex: &str, inline: bool) -> Option<(String, Vec2)> {
    if tex.len() > 2048 || tex.matches('\\').count() > 128 || tex.matches('{').count() > 128 {
        return None;
    }
    let options = SvgOptions {
        display: !inline,
        font_size_pt: latex_rust::Dim::from_i64(if inline { 13 } else { 17 }),
        color: latex_rust::Color::rgb(255, 255, 255),
    };
    let svg = latex_rust::latex_to_svg(tex, &MathFont::stix_two_math().ok()?, &options).ok()?;
    let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).ok()?;
    let size = vec2(tree.size().width(), tree.size().height());
    Some((svg, size))
}
type MathCache = std::rc::Rc<std::cell::RefCell<HashMap<egui::Id, (egui::TextureHandle, Vec2)>>>;
fn math(cache: &MathCache, ui: &mut Ui, tex: &str, inline: bool) {
    let id = egui::Id::unique(("tex", tex, inline));
    let cached = cache.borrow().get(&id).cloned();
    let rendered = cached.or_else(|| {
        let (svg, size) = formula(tex, inline)?;
        let edge = (size.max_elem() * 2.5).ceil().clamp(16., 1536.) as u32;
        let texture = media::svg_texture(ui.ctx(), "TeX", svg.as_bytes(), edge).ok()?;
        let mut c = cache.borrow_mut();
        if c.len() >= 128
            || c.values().map(|(t, _)| t.byte_size()).sum::<usize>() + texture.byte_size()
                > 24 * 1024 * 1024
        {
            c.clear();
        }
        c.insert(id, (texture.clone(), size));
        Some((texture, size))
    });
    if let Some((t, size)) = rendered {
        let size = size * (ui.max_rect().width() / size.x).min(1.);
        let color = ui.visuals().text_color();
        ui.add(egui::Image::new((t.id(), size)).tint(color))
            .on_hover_text(tex);
    } else {
        ui.monospace(tex);
    }
}

// TextEdit cursor positions refer to the source, so style spans without
// dropping any characters. Unfocused blocks use the rendered CommonMark view.
fn styled(ui: &Ui, buffer: &dyn egui::TextBuffer, width: f32) -> std::sync::Arc<egui::Galley> {
    let s = buffer.as_str();
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    let base = egui::TextFormat::simple(FontId::proportional(16.), ui.visuals().text_color());
    let mut muted = base.clone();
    muted.color = ui.visuals().weak_text_color();
    let mut stack = vec![base.clone()];
    let mut pos = 0;
    for (event, r) in Parser::new_ext(
        s,
        Options::ENABLE_MATH | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES,
    )
    .into_offset_iter()
    {
        let mut f = stack.last().cloned().unwrap_or_else(|| base.clone());
        match event {
            Event::Start(tag) => {
                match tag {
                    Tag::Heading { level, .. } => {
                        f.font_id.size = match level {
                            pulldown_cmark::HeadingLevel::H1 => 25.,
                            pulldown_cmark::HeadingLevel::H2 => 21.,
                            _ => 18.,
                        }
                    }
                    Tag::Strong => {
                        f.font_id.size += 1.;
                        f.color = ui.visuals().strong_text_color();
                    }
                    Tag::Emphasis => f.italics = true,
                    Tag::Strikethrough => f.strikethrough = Stroke::new(1., f.color),
                    Tag::Link { .. } => f.color = ui.visuals().hyperlink_color,
                    Tag::CodeBlock(_) => f.font_id = FontId::monospace(15.),
                    _ => {}
                }
                stack.push(f);
                continue;
            }
            Event::End(_) => {
                stack.pop();
                continue;
            }
            Event::Code(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {
                f.font_id = FontId::monospace(15.);
                f.background = ui.visuals().faint_bg_color;
            }
            _ => {}
        }
        if r.start >= pos && r.end <= s.len() {
            job.append(&s[pos..r.start], 0., muted.clone());
            job.append(&s[r.clone()], 0., f);
            pos = r.end;
        }
    }
    job.append(&s[pos..], 0., muted);
    ui.fonts_mut(|f| f.layout_job(job))
}

pub(super) struct Writer {
    id: String,
    title: String,
    parts: Vec<String>,
    active: Option<usize>,
    last_edit: Option<usize>,
    focus: bool,
    cache: CommonMarkCache,
    math: MathCache,
    source: bool,
    session: u64,
}
impl Writer {
    fn body(&self) -> String {
        self.parts.concat()
    }
    fn activate(&mut self, i: usize) {
        self.active = Some(i);
        self.last_edit = Some(i);
        self.focus = true;
    }
    fn field(&self, i: usize) -> egui::Id {
        egui::Id::unique(("writer", self.session, i))
    }
    fn format(&mut self, ctx: &egui::Context, wrap: &str) {
        let i = self
            .active
            .or(self.last_edit)
            .unwrap_or(self.parts.len() - 1);
        let id = self.field(i);
        let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        let s = &mut self.parts[i];
        let (start, end) = state
            .cursor
            .char_range()
            .map(|r| {
                let range = r.as_sorted_char_range();
                let byte = |n| s.char_indices().nth(n).map_or(s.len(), |(b, _)| b);
                (byte(range.start.0), byte(range.end.0))
            })
            .unwrap_or((s.trim_end().len(), s.trim_end().len()));
        let prefix = matches!(wrap, "## " | "- [ ] " | "> ");
        let left = s[..start].chars().count() + wrap.chars().count();
        let right = left + s[start..end].chars().count();
        if !prefix {
            s.insert_str(end, wrap);
        }
        s.insert_str(start, wrap);
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(left),
                egui::text::CCursor::new(right),
            )));
        state.store(ctx, id);
        self.activate(i);
    }
    fn render(&mut self, ui: &mut Ui, i: usize) -> Option<String> {
        let mut link = None;
        self.cache.link_hooks_clear();
        for e in Parser::new_ext(
            &self.parts[i],
            Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH,
        ) {
            if let Event::Start(Tag::Link { dest_url, .. }) = e {
                self.cache.add_link_hook(dest_url.to_string());
            }
        }
        let cache = self.math.clone();
        let response = ui
            .push_id((self.session, i), |ui| {
                CommonMarkViewer::new()
                    .render_math_fn(Some(&move |ui, tex, inline| math(&cache, ui, tex, inline)))
                    .show_mut(ui, &mut self.cache, &mut self.parts[i])
                    .response
            })
            .inner;
        for (url, clicked) in self.cache.link_hooks() {
            if *clicked {
                link = Some(url.clone());
            }
        }
        if !response.changed()
            && link.is_none()
            && ui.input(|input| {
                input.pointer.primary_clicked()
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|p| response.rect.contains(p))
            })
        {
            let end = self.parts[i].trim_end_matches(['\n', '\r']).chars().count();
            let mut state =
                egui::text_edit::TextEditState::load(ui.ctx(), self.field(i)).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(end),
                )));
            state.store(ui.ctx(), self.field(i));
            self.activate(i);
            ui.ctx().request_repaint();
        }
        link
    }
    fn show(&mut self, ctx: &egui::Context, icons: &mut Icons) -> (bool, bool, Option<String>) {
        let mut done = ctx.input(|i| i.key_pressed(Key::Escape));
        let mut save = false;
        let mut link = None;
        let width = (ctx.content_rect().width() - 48.).clamp(180., 800.);
        let height = (ctx.content_rect().height() - 145.).clamp(80., 780.);
        egui::Modal::new(egui::Id::unique("document editor")).show(ctx, |ui| {
            ui.set_width(width);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                for (icon, name, mark) in [
                    ("heading-2", "Heading", "## "),
                    ("bold", "Bold", "**"),
                    ("italic", "Italic", "*"),
                    ("strikethrough", "Strikethrough", "~~"),
                    ("code", "Code", "`"),
                    ("quote", "Quote", "> "),
                    ("list-checks", "Task", "- [ ] "),
                    ("sigma", "TeX", "$"),
                ] {
                    if tool(ui, icons, icon, name, false, 30.) {
                        self.format(ctx, mark);
                    }
                }
                ui.separator();
                if ui.selectable_label(self.source, "Source").clicked() {
                    self.source = !self.source;
                    let body = self.body();
                    self.parts = if self.source {
                        vec![body]
                    } else {
                        blocks(&body)
                    };
                    self.active = self.source.then_some(0);
                    self.last_edit = None;
                    self.focus = self.source;
                    self.session += 1;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Done").clicked() {
                        done = true;
                    }
                });
            });
            for (key, mark) in [(Key::B, "**"), (Key::I, "*")] {
                if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key)) {
                    self.format(ctx, mark);
                }
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt(("writer-scroll", &self.id))
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::TextEdit::multiline(&mut self.title)
                            .font(egui::TextStyle::Heading)
                            .desired_rows(1)
                            .desired_width(f32::INFINITY)
                            .frame(egui::Frame::NONE),
                    );
                    ui.add_space(8.);
                    let mut split = None;
                    for i in 0..self.parts.len() {
                        if self.active == Some(i) {
                            let id = self.field(i);
                            let mut layout = styled;
                            let mut editor = egui::TextEdit::multiline(&mut self.parts[i])
                                .id(id)
                                .desired_rows(if self.source { 12 } else { 1 })
                                .desired_width(f32::INFINITY)
                                .frame(egui::Frame::NONE);
                            if !self.source {
                                editor = editor.layouter(&mut layout);
                            }
                            let out = editor.show(ui);
                            let entering = self.focus;
                            if entering {
                                out.response.request_focus();
                                out.response.scroll_to_me(None);
                                self.focus = ctx.cumulative_frame_nr() == self.session;
                                ctx.request_repaint();
                            }
                            if out.response.changed()
                                && !self.source
                                && self.parts[i].ends_with("\n\n")
                                && out.cursor_range.is_some_and(|r| {
                                    r.primary.index.0 == self.parts[i].chars().count()
                                })
                                && !self.parts[i].trim().is_empty()
                                && !self.parts[i].trim_start().starts_with("```")
                            {
                                split = Some(i);
                            }
                            if !self.source && self.parts[i].contains('$') {
                                for event in Parser::new_ext(&self.parts[i], Options::ENABLE_MATH) {
                                    match event {
                                        Event::InlineMath(tex) => math(&self.math, ui, &tex, true),
                                        Event::DisplayMath(tex) => {
                                            math(&self.math, ui, &tex, false)
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            if out.response.lost_focus()
                                && !entering
                                && !self.source
                                && !self.parts[i].is_empty()
                            {
                                self.active = None;
                            }
                        } else if let Some(url) = self.render(ui, i) {
                            link = Some(url);
                        }
                        ui.add_space(5.);
                    }
                    if let Some(i) = split {
                        self.session += 1;
                        let mut completed = blocks(&self.parts[i]);
                        let next = i + completed.len();
                        completed.push(String::new());
                        self.parts.splice(i..=i, completed);
                        self.activate(next);
                        ctx.request_repaint();
                    }
                    let blank = ui.allocate_response(
                        vec2(ui.available_width(), ui.available_height().max(64.)),
                        Sense::click(),
                    );
                    if blank.clicked() {
                        let last = self.parts.len() - 1;
                        self.activate(last);
                    }
                });
        });
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::S)) {
            save = true;
            done = true;
        }
        (done, save, link)
    }
}
impl BigThoughts {
    pub(super) fn open_writer(&mut self, ctx: &egui::Context) {
        self.commit();
        self.note_open = false;
        let t = &self.work.doc.topics[self.selected];
        let body = self
            .work
            .doc
            .notes
            .iter()
            .find(|n| n.id == t.id())
            .map(|n| n.body.as_str())
            .unwrap_or_default();
        self.writer = Some(Writer {
            id: t.id().into(),
            title: t.title.clone(),
            parts: blocks(body),
            active: body.is_empty().then_some(0),
            last_edit: None,
            focus: body.is_empty(),
            source: false,
            cache: Default::default(),
            math: Default::default(),
            session: ctx.cumulative_frame_nr(),
        });
        ctx.request_repaint();
    }
    pub(super) fn finish_writer(&mut self) {
        let Some(w) = self.writer.take() else { return };
        let Some(i) = self.work.doc.topics.iter().position(|t| t.id() == w.id) else {
            return;
        };
        let body = w.body();
        let existing = self.work.doc.notes.iter().find(|n| n.id == w.id);
        if w.title == self.work.doc.topics[i].title
            && existing.map_or("", |n| n.body.as_str()) == body
        {
            return;
        }
        self.snapshot();
        let doc = &mut self.work.doc;
        doc.topics[i].title = w.title.clone();
        if body.is_empty() {
            doc.notes.retain(|n| n.id != w.id);
        } else if let Some(n) = doc.notes.iter_mut().find(|n| n.id == w.id) {
            n.body = body;
            n.title = w.title;
        } else {
            doc.notes.push(Note {
                id: w.id,
                title: w.title,
                body,
            });
        }
    }
    pub(super) fn writer_dialog(&mut self, ctx: &egui::Context) {
        if let Some(w) = &mut self.writer {
            let (done, save, link) = w.show(ctx, &mut self.icons);
            if done || link.is_some() {
                self.finish_writer();
                ctx.request_repaint();
            }
            if save {
                self.save(false);
            }
            if let Some(url) = link {
                self.follow_link(&url);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keep_source() {
        let s = "\n## Head\n\n|A|B|\n|-|-|\n|x|y|\n\n- [ ] a\n- [x] b\n\n```rs\nlet a=0;\n\n```\n";
        let parts = blocks(s);
        assert_eq!(parts.concat(), s);
        assert!(parts.iter().any(|s| s.contains("[ ] a\n- [x] b")));
    }
    #[test]
    fn native_tex() {
        let (s, size) = formula(r"\frac{\alpha}{\sqrt{x^2+1}}", true).unwrap();
        assert!(size.x > 3. && size.y > 10.);
        media::svg_check(s.as_bytes()).unwrap();
    }
}
