use super::*;
use crate::formula::formula;
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use pulldown_cmark::{Event, Options, Parser, Tag};

// Keep the original source (including whitespace) instead of round-tripping a
// Markdown AST. Lists, tables and fenced code are single edit regions.
fn blocks(source: &str) -> Vec<String> {
    let mut starts = vec![0];
    let mut depth = 0usize;
    let mut containers = Vec::new();
    for (ev, r) in crate::markup::events(
        source,
        Options::ENABLE_GFM
            | Options::ENABLE_TABLES
            | Options::ENABLE_MATH
            | Options::ENABLE_TASKLISTS
            | Options::ENABLE_STRIKETHROUGH,
    ) {
        if depth == 0
            && matches!(
                ev,
                Event::Start(
                    Tag::Table(_) | Tag::List(_) | Tag::Heading { .. } | Tag::BlockQuote(_)
                )
            )
        {
            containers.push(r.clone());
        }
        if depth == 0 && r.start > 0 && source[..r.start].ends_with('\n') {
            starts.push(r.start);
        }
        if depth == 1 && matches!(ev, Event::SoftBreak | Event::HardBreak) && r.end < source.len() {
            starts.push(r.end);
        }
        match ev {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    let (regions, open) = crate::math_source::regions(source);
    for span in regions
        .iter()
        .filter(|s| !s.inline && !containers.iter().any(|r| r.contains(&s.source.start)))
    {
        let from = span.source.start;
        let to = span.source.end;
        starts.retain(|&at| at <= from || at >= to);
        starts.push(from);
        // Keep the trailing newline(s) in the formula edit region.
        let after = source[to..].trim_start_matches(['\r', '\n']);
        starts.push(source.len() - after.len());
    }
    if let Some(from) = open {
        starts.retain(|&at| at <= from);
    }
    starts.sort_unstable();
    starts.dedup();
    starts.push(source.len());
    starts
        .windows(2)
        .map(|w| source[w[0]..w[1]].to_string())
        .collect()
}
fn end_of_text(s: &str) -> usize {
    s.trim_end_matches(['\n', '\r']).chars().count()
}
fn can_split(s: &str) -> bool {
    let s = s.trim_start();
    if s.starts_with("```") || s.starts_with("~~~") {
        return s.lines().count() > 1 && s.trim_end().ends_with(&s[..3]);
    }
    if crate::math_source::regions(s).1.is_some() {
        return false;
    }
    s.ends_with("\n\n")
        || !(s.starts_with(['|', '>'])
            || s.starts_with("- ")
            || s.starts_with("* ")
            || s.trim_start_matches(|c: char| c.is_ascii_digit())
                .starts_with(". "))
}
pub(super) type MathCache =
    std::rc::Rc<std::cell::RefCell<HashMap<egui::Id, (egui::TextureHandle, Vec2)>>>;
pub(super) fn texture(
    cache: &MathCache,
    ctx: &egui::Context,
    tex: &str,
    inline: bool,
) -> Option<(egui::TextureHandle, Vec2)> {
    let id = egui::Id::unique(("math", tex, inline, crate::preamble::key()));
    let cached = cache.borrow().get(&id).cloned();
    cached.or_else(|| {
        let drawing = formula(tex, inline)?;
        let size = drawing.size;
        let edge = (size.max_elem() * 2.5).ceil().clamp(16., 1536.) as u32;
        let texture = media::svg_texture(ctx, "TeX", drawing.svg.as_bytes(), edge).ok()?;
        let mut c = cache.borrow_mut();
        if c.len() >= 128
            || c.values().map(|(t, _)| t.byte_size()).sum::<usize>() + texture.byte_size()
                > 24 * 1024 * 1024
        {
            c.clear();
        }
        c.insert(id, (texture.clone(), size));
        Some((texture, size))
    })
}
fn math(cache: &MathCache, ui: &mut Ui, tex: &str, inline: bool) -> egui::Response {
    if let Some((t, size)) = texture(cache, ui.ctx(), tex, inline) {
        let size = size * (ui.max_rect().width() / size.x).min(1.);
        let color = ui.visuals().text_color();
        let image = egui::Image::new((t.id(), size))
            .tint(color)
            .sense(Sense::click());
        if inline {
            ui.add(image)
        } else {
            ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.add(image)
            })
            .inner
        }
    } else {
        ui.add(egui::Label::new(egui::RichText::new(tex).monospace()).sense(Sense::click()))
    }
}

// TextEdit cursor positions refer to the source, so style spans without
// dropping any characters. Unfocused blocks use the rendered CommonMark view.
pub(super) fn styled(
    ui: &Ui,
    buffer: &dyn egui::TextBuffer,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    styled_input(
        ui,
        buffer,
        width,
        egui::TextFormat::simple(FontId::proportional(16.), ui.visuals().text_color()),
    )
}
pub(super) fn styled_input(
    ui: &Ui,
    buffer: &dyn egui::TextBuffer,
    width: f32,
    base: egui::TextFormat,
) -> std::sync::Arc<egui::Galley> {
    let job = styled_job(ui, buffer.as_str(), width, base);
    ui.fonts_mut(|f| f.layout_job(job))
}
pub(super) fn styled_job(
    ui: &Ui,
    s: &str,
    width: f32,
    base: egui::TextFormat,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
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
                            pulldown_cmark::HeadingLevel::H1 => base.font_id.size * 1.55,
                            pulldown_cmark::HeadingLevel::H2 => base.font_id.size * 1.32,
                            _ => base.font_id.size * 1.15,
                        }
                    }
                    Tag::Strong => {
                        f.font_id.family = crate::map_font::bold_family(
                            f.font_id.family == egui::FontFamily::Monospace,
                        );
                    }
                    Tag::Emphasis => f.italics = true,
                    Tag::Strikethrough => f.strikethrough = Stroke::new(1., f.color),
                    Tag::Link { .. } => {
                        f.color = ui.visuals().hyperlink_color;
                        f.underline = Stroke::new(1., f.color);
                    }
                    Tag::CodeBlock(_) => f.font_id = FontId::monospace(base.font_id.size * 0.95),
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
                let size = base.font_id.size * 0.95;
                f.font_id = if f.font_id.family == crate::map_font::bold_family(false) {
                    FontId::new(size, crate::map_font::bold_family(true))
                } else {
                    FontId::monospace(size)
                };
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
    job
}

// A standalone, completed fence owns its controls. Do not install a click-to-edit
// handler over its sliders, and do not execute an unfinished fence.
fn interactive_body(source: &str) -> Option<String> {
    let source = source.trim();
    let first = source.lines().next()?;
    let ch = first.chars().next()?;
    if !matches!(ch, '`' | '~') {
        return None;
    }
    let n = first.chars().take_while(|c| *c == ch).count();
    if n < 3 || first[n..].trim() != "interactive-typst" {
        return None;
    }
    let last = source.lines().last()?.trim();
    if last.len() < n || !last.chars().all(|c| c == ch) {
        return None;
    }
    let mut fences = crate::drawing::fenced(source);
    if fences.len() != 1 {
        return None;
    }
    let (range, kind, body) = fences.pop()?;
    (kind == crate::drawing::Kind::InteractiveTypst
        && source[..range.start].trim().is_empty()
        && source[range.end..].trim().is_empty())
        .then_some(body)
}

#[derive(Clone)]
struct InteractiveState {
    values: Vec<f64>,
    submitted: Option<Vec<f64>>,
    displayed: Option<Vec<f64>>,
}

fn interactive_preview(ui: &mut Ui, drawings: &drawings::Cache, body: &str, id: egui::Id) {
    use crate::drawing::Kind;
    let block = match crate::interactive::Block::parse(body) {
        Ok(block) => block,
        Err(error) => {
            ui.label(egui::RichText::new(error).color(ui.visuals().error_fg_color));
            return;
        }
    };
    let mut state = ui
        .ctx()
        .data_mut(|data| data.get_temp::<InteractiveState>(id))
        .unwrap_or_else(|| InteractiveState {
            values: block.defaults(),
            submitted: None,
            displayed: None,
        });
    ui.push_id(id, |ui| {
        for (slider, value) in block.sliders.iter().zip(&mut state.values) {
            ui.add(
                egui::Slider::new(value, slider.min..=slider.max)
                    .step_by(slider.step)
                    .text(&slider.name),
            );
        }
        if ui.small_button("Reset parameters").clicked() {
            state.values = block.defaults();
        }
    });

    // Submit at most one outstanding value set per block. Slider movements
    // during compilation coalesce into the next request, not a queue of frames.
    let submitted = state.submitted.clone().unwrap_or_else(|| state.values.clone());
    state.submitted = Some(submitted.clone());
    let input = |values: &[f64]| block.typst_source(values);
    let preview = match input(&submitted) {
        Ok(source) => drawings.get(ui.ctx(), Kind::Typst, &source),
        Err(error) => drawings::Preview::Error(error),
    };
    let mut display = preview.clone();
    let pending = matches!(&preview, drawings::Preview::Pending);
    if pending {
        if let Some(values) = &state.displayed
            && let Ok(source) = input(values)
        {
            display = drawings.get(ui.ctx(), Kind::Typst, &source);
        }
    } else {
        if matches!(&preview, drawings::Preview::Ready(..)) {
            state.displayed = Some(submitted.clone());
        }
        if submitted != state.values {
            state.submitted = Some(state.values.clone());
            ui.ctx().request_repaint();
        }
    }
    match display {
        drawings::Preview::Ready(texture, natural) => {
            let size = crate::drawing::fit(natural, vec2(ui.available_width().min(640.), 380.));
            ui.add(egui::Image::new((texture.id(), size)));
        }
        drawings::Preview::Pending => {
            ui.spinner();
        }
        drawings::Preview::Error(error) => {
            ui.label(egui::RichText::new(error).color(ui.visuals().error_fg_color));
        }
    }
    if pending || submitted != state.values {
        ui.weak("Updating preview…");
    }
    ui.ctx().data_mut(|data| data.insert_temp(id, state));
}

pub(super) struct Writer {
    table: Option<table::Sheet>,
    id: String,
    title: String,
    parts: Vec<String>,
    active: Option<usize>,
    // Only the pre-existing separator belongs outside the active TextEdit.
    // Newlines typed inside lists, display math and fences stay editable.
    separator: usize,
    last_edit: Option<usize>,
    focus: bool,
    cache: CommonMarkCache,
    math: MathCache,
    source: bool,
    session: u64,
    media_doc: PathBuf,
    images: images::Cache,
}
impl Writer {
    fn body(&self) -> String {
        self.parts.concat()
    }
    fn activate(&mut self, i: usize) {
        if self.active != Some(i) {
            self.separator =
                self.parts[i].len() - self.parts[i].trim_end_matches(['\n', '\r']).len();
        }
        self.table = if self.source {
            None
        } else {
            table::Sheet::parse(&self.parts[i])
        };
        self.active = Some(i);
        self.last_edit = Some(i);
        self.focus = true;
    }
    fn caret(&mut self, ctx: &egui::Context, i: usize, at: usize) {
        let id = self.field(i);
        let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(at),
            )));
        state.store(ctx, id);
        self.activate(i);
        ctx.memory_mut(|m| m.request_focus(id));
        ctx.request_repaint();
    }
    fn navigate(&mut self, ctx: &egui::Context) {
        let Some(i) = self.active else { return };
        if self.source || self.table.is_some() || !ctx.memory(|m| m.has_focus(self.field(i))) {
            return;
        }
        let Some(range) = egui::text_edit::TextEditState::load(ctx, self.field(i))
            .and_then(|s| s.cursor.char_range())
        else {
            return;
        };
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, Key::A)) {
            let body = self.body();
            let end = body.chars().count();
            self.parts = vec![body];
            self.session += 1;
            self.caret(ctx, 0, end);
            self.separator = 0;
            let id = self.field(0);
            let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(end),
                )));
            state.store(ctx, id);
            return;
        }
        if !range.is_empty() {
            return;
        }
        let at = range.primary.index.0;
        let s = &self.parts[i];
        let end = end_of_text(s);
        let key = |key| {
            ctx.input_mut(|input| {
                input.modifiers.is_none() && input.consume_key(egui::Modifiers::NONE, key)
            })
        };
        if i > 0 && at == 0 && key(Key::Backspace) {
            let text = self.parts.remove(i);
            let prev = &mut self.parts[i - 1];
            if prev.ends_with('\n') {
                prev.pop();
                if prev.ends_with('\r') {
                    prev.pop();
                }
            }
            let at = prev.chars().count();
            prev.push_str(&text);
            self.session += 1;
            self.caret(ctx, i - 1, at);
        } else if i > 0
            && ((at == 0 && key(Key::ArrowLeft))
                || (at <= s.lines().next().unwrap_or_default().chars().count()
                    && key(Key::ArrowUp)))
        {
            self.caret(ctx, i - 1, end_of_text(&self.parts[i - 1]));
        } else if i + 1 < self.parts.len()
            && ((at >= end && key(Key::ArrowRight))
                || (at
                    >= end
                        .saturating_sub(s.lines().next_back().unwrap_or_default().chars().count())
                    && key(Key::ArrowDown)))
        {
            self.caret(ctx, i + 1, 0);
        }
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
        let s = &mut self.parts[i];
        if matches!(wrap, "**" | "*" | "<u>" | "~~" | "`" | "$") {
            markdown::format_edit(ctx, id, s, wrap);
            self.activate(i);
            return;
        }
        let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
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
    pub(super) fn paste_image(&mut self, ctx: &egui::Context, path: &str) {
        let i = self
            .active
            .or(self.last_edit)
            .unwrap_or(self.parts.len() - 1);
        let part = &mut self.parts[i];
        let range = egui::text_edit::TextEditState::load(
            ctx,
            egui::Id::unique(("writer", self.session, i)),
        )
        .and_then(|state| state.cursor.char_range())
        .map(|range| range.as_sorted_char_range());
        let byte = |n| part.char_indices().nth(n).map_or(part.len(), |(at, _)| at);
        let tail = part.trim_end_matches(['\n', '\r']).len();
        let (start, end) = range
            .map(|r| (byte(r.start.0), byte(r.end.0)))
            .unwrap_or((tail, tail));
        let lead = if part[..start].is_empty() || part[..start].ends_with("\n\n") {
            ""
        } else {
            "\n\n"
        };
        let markup = format!("{lead}![]({path})\n\n");
        let caret = part[..start].chars().count() + markup.chars().count();
        part.replace_range(start..end, &markup);
        if self.source {
            self.caret(ctx, i, caret);
            return;
        }
        let cursor_byte = start + markup.len();
        let mut pieces = blocks(&part[..cursor_byte]);
        pieces.push(part[cursor_byte..].to_owned());
        let next = i + pieces.len() - 1;
        self.parts.splice(i..=i, pieces);
        self.session += 1;
        self.caret(ctx, next, 0);
    }
    fn render(&mut self, ui: &mut Ui, i: usize, drawings: &drawings::Cache) -> Option<String> {
        let source = &self.parts[i];
        if let Some(body) = interactive_body(source) {
            // Include the editor session, block position and source hash so
            // identical blocks are independent and source edits reset controls.
            let id = egui::Id::unique((
                "interactive-typst",
                self.session,
                i,
                crate::media::digest(body.as_bytes()),
            ));
            interactive_preview(ui, drawings, &body, id);
            if ui.small_button("Edit visualization").clicked() {
                let end = end_of_text(source);
                self.caret(ui.ctx(), i, end);
            }
            return None;
        }
        if let Some(rich) = crate::topic_markdown::parse(source)
            && (rich.has_math() || crate::markup::has(source))
        {
            let mut doc = Document::new();
            doc.topics[0]
                .fields
                .insert("style".into(), json!({"fontSize":16}));
            let font = 16.;
            let width = ui.available_width().max(20.);
            let height = rich
                .height(
                    width,
                    font,
                    None,
                    Some(&|kind, source| drawings.measure(ui.ctx(), kind, source)),
                )
                .max(font * 1.2);
            let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
            let style = markdown::TopicStyle {
                doc: &doc,
                topic: &doc.topics[0],
                family: &egui::FontFamily::Proportional,
                bold_weight: None,
                color: ui.visuals().text_color(),
            };
            let hit = style.paint(
                ui.painter(),
                rich,
                rect,
                font,
                response.hover_pos(),
                &self.math,
                drawings,
            );
            if response.clicked() {
                match hit {
                    Some(markdown::Hit::Link(url)) => return Some(url.to_string()),
                    Some(markdown::Hit::Task(byte)) => {
                        crate::topic_markdown::toggle_task(&mut self.parts[i], byte);
                    }
                    None => {
                        let end = end_of_text(&self.parts[i]);
                        self.caret(ui.ctx(), i, end);
                    }
                }
            }
            return None;
        }
        let (regions, _) = crate::math_source::regions(source);
        if let Some(region) = regions
            .first()
            .filter(|r| !r.inline && source.trim() == &source[r.source.clone()])
        {
            let response = if let Some(input) = region.render_source(source) {
                math(&self.math, ui, &input, false)
            } else {
                ui.label(egui::RichText::new(source).monospace())
            };
            if response.clicked() {
                self.caret(ui.ctx(), i, end_of_text(source));
            }
            return None;
        }
        if let Some(path) = self.parts[i]
            .trim()
            .strip_prefix("![](")
            .and_then(|s| s.strip_suffix(')'))
            .filter(|s| s.starts_with("map.media/") && !s.contains(['\n', ')']))
        {
            let ctx = ui.ctx();
            let response = match self.images.get(ctx, &self.media_doc, path, 1024) {
                Some(Ok(image)) if !image.frames.is_empty() => {
                    let tex = &image.frames[0].tex;
                    ui.add(
                        egui::Image::new((tex.id(), tex.resolution_vec2()))
                            .max_width(ui.available_width())
                            .sense(Sense::click()),
                    )
                }
                _ => ui.add(egui::Label::new(self.parts[i].trim()).sense(Sense::click())),
            };
            if response.clicked() {
                self.caret(ui.ctx(), i, end_of_text(&self.parts[i]));
            }
            return None;
        }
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
                let render = move |ui: &mut Ui, tex: &str, inline| {
                    math(&cache, ui, tex, inline);
                };
                use crate::drawing::Kind;
                let handler = |kind| {
                    let drawings = drawings.clone();
                    move |ui: &mut Ui, source: String| drawings.block(ui, kind, &source)
                };
                let mermaid = handler(Kind::Mermaid);
                let pikchr = handler(Kind::Pikchr);
                let cetz = handler(Kind::CeTz);
                let typst = handler(Kind::Typst);
                let interactive_static = handler(Kind::InteractiveTypst);
                let viewer = CommonMarkViewer::new()
                    .render_math_fn(Some(&render))
                    .render_codeblock_fn("mermaid", Some(&mermaid))
                    .render_codeblock_fn("pikchr", Some(&pikchr))
                    .render_codeblock_fn("cetz", Some(&cetz))
                    .render_codeblock_fn("typst", Some(&typst))
                    .render_codeblock_fn("interactive-typst", Some(&interactive_static));
                if regions.is_empty() {
                    viewer
                        .show_mut(ui, &mut self.cache, &mut self.parts[i])
                        .response
                } else {
                    // Normalize only the preview. The editable part is always the exact original source.
                    let mut preview = String::new();
                    let mut copied = Vec::new();
                    let mut end = 0;
                    for region in regions {
                        if let Some(input) = region
                            .render_source(&self.parts[i])
                            .filter(|s| !s.contains('$'))
                        {
                            let range = end..region.source.start;
                            copied.push((preview.len(), range.clone()));
                            preview.push_str(&self.parts[i][range]);
                            end = region.source.end;
                            let delim = if region.inline { "$" } else { "$$" };
                            preview.push_str(delim);
                            preview.push_str(&input);
                            preview.push_str(delim);
                        }
                    }
                    let tail = end..self.parts[i].len();
                    copied.push((preview.len(), tail.clone()));
                    preview.push_str(&self.parts[i][tail]);
                    let len = preview.len();
                    let response = viewer.show_mut(ui, &mut self.cache, &mut preview).response;
                    if response.changed() && preview.len() == len {
                        // CommonMark mutates only the middle character of a task marker.
                        // Mirror those changes in copied text, never in math replacements.
                        for (at, range) in copied {
                            if let Some(text) = preview.get(at..at + range.len()) {
                                self.parts[i].replace_range(range, text);
                            }
                        }
                    }
                    response
                }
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
            let source = &self.parts[i];
            let end = end_of_text(source);
            let at = ui
                .input(|input| input.pointer.interact_pos())
                .map_or(end, |pos| {
                    let mut offset = pos - response.rect.min;
                    let layout = styled(ui, source, ui.available_width());
                    let prefix = source.chars().take_while(|c| *c == '#').count();
                    if prefix > 0 && source[prefix..].starts_with(' ') {
                        offset.x += layout
                            .pos_from_cursor(egui::text::CCursor::new(prefix + 1))
                            .left();
                    }
                    layout.cursor_from_pos(offset).index.0.min(end)
                });
            self.caret(ui.ctx(), i, at);
        }
        link
    }
    fn show(
        &mut self,
        ctx: &egui::Context,
        icons: &mut Icons,
        drawings: &drawings::Cache,
    ) -> (bool, bool, Option<String>) {
        self.images.begin();
        let mut done = ctx.input(|i| i.key_pressed(Key::Escape));
        let save = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::S));
        self.navigate(ctx);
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
                    ("underline", "Underline", "<u>"),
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
                    self.table = None;
                    self.source = !self.source;
                    let body = self.body();
                    self.parts = if self.source {
                        vec![body]
                    } else {
                        blocks(&body)
                    };
                    self.active = self.source.then_some(0);
                    self.separator = 0;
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
            let title_id = egui::Id::unique(("writer title", &self.id));
            if let Some(mark) = markdown::format_shortcut(ctx) {
                if ctx.memory(|m| m.has_focus(title_id)) {
                    markdown::format_edit(ctx, title_id, &mut self.title, mark);
                } else {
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
                    markdown::paste_link(ctx, title_id, &mut self.title);
                    if ctx.memory(|m| m.has_focus(title_id))
                        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter))
                    {
                        self.caret(ctx, 0, 0);
                    }
                    let title_font = egui::TextStyle::Heading.resolve(ui.style());
                    let title_color = ui.visuals().text_color();
                    let cursor = math_edit::cursor(ctx, title_id);
                    let mut previews = Vec::new();
                    let mut layout = |ui: &Ui, text: &dyn egui::TextBuffer, width| {
                        math_edit::layout(
                            ui,
                            text.as_str(),
                            width,
                            egui::TextFormat::simple(title_font.clone(), title_color),
                            egui::Align::LEFT,
                            cursor,
                            &mut previews,
                        )
                    };
                    let mut editor = egui::TextEdit::multiline(&mut self.title)
                        .id(title_id)
                        .hint_text("Title")
                        .font(egui::TextStyle::Heading)
                        .desired_rows(1)
                        .desired_width(f32::INFINITY)
                        .frame(egui::Frame::NONE);
                    if !self.source {
                        editor = editor.layouter(&mut layout);
                    }
                    let out = editor.show(ui);
                    if self.active.is_none()
                        && !ui.memory(|m| m.areas().visible_last_frame(&ui.layer_id()))
                    {
                        out.response.request_focus();
                    }
                    if !self.source {
                        math_edit::paint(
                            ui,
                            &out,
                            &self.title,
                            cursor,
                            previews,
                            &self.math,
                            &title_font,
                            title_color,
                        );
                    }
                    ui.add_space(8.);
                    let mut split = None;
                    for i in 0..self.parts.len() {
                        if self.active == Some(i)
                            && let Some(sheet) = &mut self.table
                        {
                            ui.push_id(i, |ui| sheet.show(ui, &mut self.parts[i], &self.math));
                        } else if self.active == Some(i) {
                            let id = self.field(i);
                            let before = self.parts[i].len();
                            markdown::paste_link(ctx, id, &mut self.parts[i]);
                            let base = egui::TextFormat::simple(
                                FontId::proportional(16.),
                                ui.visuals().text_color(),
                            );
                            let cursor = math_edit::cursor(ctx, id);
                            let mut previews = Vec::new();
                            let mut layout = |ui: &Ui, text: &dyn egui::TextBuffer, width| {
                                math_edit::layout(
                                    ui,
                                    text.as_str(),
                                    width,
                                    base.clone(),
                                    egui::Align::LEFT,
                                    cursor,
                                    &mut previews,
                                )
                            };
                            let suffix = if self.source {
                                String::new()
                            } else {
                                let len = self.parts[i].len();
                                let hidden = self
                                    .separator
                                    .min(len - self.parts[i].trim_end_matches(['\n', '\r']).len());
                                self.parts[i].split_off(len - hidden)
                            };
                            let mut editor = egui::TextEdit::multiline(&mut self.parts[i])
                                .id(id)
                                .desired_rows(if self.source { 12 } else { 1 })
                                .desired_width(f32::INFINITY)
                                .frame(egui::Frame::NONE);
                            if !self.source {
                                editor = editor.layouter(&mut layout);
                            }
                            let out = editor.show(ui);
                            if !self.source {
                                math_edit::paint(
                                    ui,
                                    &out,
                                    &self.parts[i],
                                    cursor,
                                    previews,
                                    &self.math,
                                    &base.font_id,
                                    base.color,
                                );
                            }
                            let entered_line = out.response.changed()
                                && !self.source
                                && self.parts[i].ends_with('\n')
                                && out.cursor_range.is_some_and(|r| {
                                    r.primary.index.0 == self.parts[i].chars().count()
                                })
                                && can_split(&self.parts[i]);
                            self.parts[i].push_str(&suffix);
                            let entering = self.focus;
                            if entering {
                                out.response.request_focus();
                                out.response.scroll_to_me(None);
                                self.focus = ctx.cumulative_frame_nr() == self.session;
                                ctx.request_repaint();
                            }
                            if !self.source
                                && out.response.changed()
                                && let Some(sheet) = table::Sheet::typed(
                                    &self.parts[i],
                                    before,
                                    ctx.input(|input| input.key_pressed(Key::Enter)),
                                )
                            {
                                self.table = Some(sheet);
                                ctx.request_repaint();
                            } else if entered_line {
                                split = Some((i, suffix));
                            }
                            if out.response.lost_focus()
                                && self.table.is_none()
                                && !entering
                                && !self.source
                                && !self.parts[i].is_empty()
                            {
                                self.active = None;
                            }
                        } else if let Some(url) = self.render(ui, i, drawings) {
                            link = Some(url);
                        }
                        ui.add_space(5.);
                    }
                    if let Some((i, suffix)) = split {
                        self.session += 1;
                        let end = self.parts[i].len() - suffix.len();
                        let mut completed = blocks(&self.parts[i][..end]);
                        let next = i + completed.len();
                        completed.push(suffix);
                        self.parts.splice(i..=i, completed);
                        self.caret(ctx, next, 0);
                    }
                    let blank = ui.allocate_response(
                        vec2(ui.available_width(), ui.available_height().max(64.)),
                        Sense::click(),
                    );
                    if blank.clicked() {
                        let last = self.parts.len() - 1;
                        self.caret(ctx, last, end_of_text(&self.parts[last]));
                    }
                });
        });
        (done, save, link)
    }
}
impl BigThoughts {
    pub(super) fn open_writer(&mut self, ctx: &egui::Context) {
        self.commit();
        if self.dock == Some(Dock::Notes) {
            self.dock = None;
        }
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
            table: None,
            id: t.id().into(),
            title: t.title.clone(),
            parts: blocks(body),
            active: body.is_empty().then_some(0),
            separator: 0,
            last_edit: None,
            focus: body.is_empty(),
            source: false,
            cache: Default::default(),
            math: Default::default(),
            session: ctx.cumulative_frame_nr(),
            media_doc: self.work.path.clone(),
            images: Default::default(),
        });
        ctx.request_repaint();
    }
    pub(super) fn finish_writer(&mut self) {
        if let Some(w) = self.writer.take() {
            self.apply_writer(&w);
        }
    }
    fn apply_writer(&mut self, w: &Writer) {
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
            n.title = w.title.clone();
        } else {
            doc.notes.push(Note {
                id: w.id.clone(),
                title: w.title.clone(),
                body,
            });
        }
    }
    pub(super) fn paste_editor_image(&mut self, ctx: &egui::Context) -> bool {
        let pasted = ctx.input_mut(|input| {
            input
                .events
                .iter()
                .position(|e| match e {
                    egui::Event::PasteImage(_) => true,
                    egui::Event::Paste(text) => media::svg_markup(text),
                    _ => false,
                })
                .map(|i| input.events.remove(i))
        });
        match pasted {
            Some(egui::Event::PasteImage(image)) => self.paste_image(ctx, &image, None),
            Some(egui::Event::Paste(svg)) => {
                self.paste_image_data(ctx, svg.as_bytes(), "svg", None)
            }
            _ => return false,
        }
        true
    }
    pub(super) fn writer_dialog(&mut self, ctx: &egui::Context) {
        self.paste_editor_image(ctx);
        if let Some(w) = &mut self.writer {
            let (done, save, link) = w.show(ctx, &mut self.icons, &self.drawings);
            if done || link.is_some() {
                self.finish_writer();
                ctx.request_repaint();
            }
            if save {
                if let Some(w) = self.writer.take() {
                    self.apply_writer(&w);
                    self.writer = Some(w);
                }
                self.save(false);
            }
            if let Some(url) = link {
                self.follow_link(&url, ctx);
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
    fn interactive_fence_is_a_single_standalone_editor_region() {
        let source = "```interactive-typst\n// slider x 0 1 0 0.1\n#x\n```";
        assert_eq!(blocks(source), vec![source.to_owned()]);
        assert!(interactive_body(source).unwrap().contains("// slider x"));
        assert!(interactive_body(&source[..source.len() - 3]).is_none());
        assert!(interactive_body(&format!("{source}\n\nText")).is_none());
        assert!(interactive_body(&source.replace("```", "~~~~")).is_some());
    }

    #[test]
    fn pasted_image_becomes_a_portable_markdown_block() {
        let ctx = egui::Context::default();
        let mut writer = Writer {
            table: None,
            id: "root".into(),
            title: "Map".into(),
            parts: vec!["Fish text".into()],
            active: Some(0),
            separator: 0,
            last_edit: None,
            focus: false,
            cache: Default::default(),
            math: Default::default(),
            source: false,
            session: 0,
            media_doc: PathBuf::new(),
            images: Default::default(),
        };
        writer.caret(&ctx, 0, 4);
        writer.paste_image(&ctx, "map.media/pasted-image.svg");
        assert_eq!(
            writer.body(),
            "Fish\n\n![](map.media/pasted-image.svg)\n\n text"
        );
        assert!(
            writer
                .parts
                .iter()
                .any(|s| s.trim() == "![](map.media/pasted-image.svg)")
        );
        assert_eq!(writer.parts[writer.active.unwrap()], " text");
    }
    #[test]
    fn display_environments_are_single_edit_regions_and_never_rewrite_the_note() {
        let source = "Lead text\n\n\\begin{align*}\na&=b \\\\ \n\nc&=d\n\\end{align*}\n\n%%\nalpha^2 +\nbeta^2\n%%\n\nMore";
        let parts = blocks(source);
        assert_eq!(parts.concat(), source);
        assert!(
            parts
                .iter()
                .any(|p| p.contains(r"\begin{align*}") && p.contains(r"\end{align*}"))
        );
        assert!(
            parts
                .iter()
                .any(|p| p.trim() == "%%\nalpha^2 +\nbeta^2\n%%")
        );
        assert!(!can_split("\\begin{align*}\na &= b\n"));
        assert!(can_split("\\begin{align*}\na &= b\n\\end{align*}\n"));
    }
    #[test]
    fn live_lines_preserve_tables_lists_code_math_and_unicode() {
        let source = "魚\nnext\n\n```rs\nfoo\n\nbar\n```\n\n$$\na+b\n$$\n\n|A|B|\n|-|-|\n|x|y|\n";
        let parts = blocks(source);
        assert_eq!(parts.concat(), source);
        assert_eq!(parts[0], "魚\n");
        assert_eq!(end_of_text(&parts[0]), 1);
        for s in ["foo\n\nbar", "$$\na+b\n$$", "|A|B|\n|-|-|\n|x|y|"] {
            assert!(parts.iter().any(|p| p.contains(s)));
        }
        assert!(!can_split("$$\n"));
        assert!(!can_split("```rs\n\n"));
        assert!(can_split("```rs\nfoo\n```\n"));
        assert!(can_split("# Fish\n"));
    }
    #[test]
    fn native_tex() {
        assert!(formula(r"\frac{1}{2} \int_a^b r^2 \d\theta", false).is_some());
        let drawing = formula(r"\frac{\alpha}{\sqrt{x^2+1}}", true).unwrap();
        let (s, size) = (drawing.svg, drawing.size);
        assert!(size.x > 3. && size.y > 10.);
        media::svg_check(s.as_bytes()).unwrap();
    }
}
