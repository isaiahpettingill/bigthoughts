use super::*;
use crate::topic_markdown::{Block, Marker, Rich};
use std::sync::Arc;

pub(super) enum Hit {
    Link(Arc<str>),
    Task(usize),
    Drawing(crate::drawing::Kind, String),
}

enum Paint {
    Text(Pos2, Arc<egui::Galley>, Vec<TitleLink>),
    Line([Pos2; 2]),
    Fill(Rect),
    Check(Rect, bool, usize),
    Bullet(Pos2, f32),
    Formula(Rect, egui::TextureHandle, Option<Arc<str>>),
    Drawing(Rect, drawings::Preview, crate::drawing::Kind, String),
}

pub(super) struct TopicStyle<'a> {
    pub doc: &'a Document,
    pub topic: &'a document::Topic,
    pub family: &'a egui::FontFamily,
    pub bold_weight: Option<f32>,
    pub color: Color32,
}
impl TopicStyle<'_> {
    fn typeset(
        &self,
        p: &egui::Painter,
        cache: &writer::MathCache,
        spans: Vec<crate::inline::Span<'_>>,
        at: Pos2,
        font: f32,
        width: f32,
        align: egui::Align,
        bold: bool,
        items: &mut Vec<Paint>,
    ) -> f32 {
        let format = |mut style: crate::inline::Style, link| {
            style.bold |= bold;
            title_format(
                self.doc,
                self.topic,
                self.family,
                font,
                self.color,
                style,
                link,
                false,
                self.bold_weight,
            )
        };
        if spans.iter().any(|s| s.math.is_some())
            && let Some(box_) = crate::formula::typeset_shaped(
                spans.iter().cloned(),
                font,
                width,
                None,
                Some(&|s, _, st| p.layout_job(math_text_job(s, format(st, false))).size().x),
                align,
            )
        {
            let left = match align {
                egui::Align::LEFT => at.x,
                egui::Align::Center => at.x + (width - box_.size.x) / 2.,
                egui::Align::RIGHT => at.x + width - box_.size.x,
            };
            let center = pos2(left + box_.size.x / 2., at.y + box_.size.y / 2.);
            for run in box_.runs {
                let pos = center + run.offset;
                if let Some(inline) = run.math
                    && let Some((tex, _)) = writer::texture(cache, p.ctx(), &run.raw, inline)
                {
                    items.push(Paint::Formula(
                        Rect::from_center_size(pos, run.size),
                        tex,
                        run.link,
                    ));
                } else {
                    let links = run.link.map_or_else(Vec::new, |url| {
                        vec![TitleLink {
                            chars: 0..run.raw.chars().count(),
                            url,
                        }]
                    });
                    let gal = p.layout_job(math_text_job(
                        &run.raw,
                        format(run.style, !links.is_empty()),
                    ));
                    items.push(Paint::Text(
                        pos2(pos.x - run.size.x / 2., pos.y - gal.size().y / 2.),
                        gal,
                        links,
                    ));
                }
            }
            return box_.size.y;
        }
        let (gal, links) = title_spans(p, spans, "", font, width, align, self, bold);
        let h = gal.size().y;
        let x = match align {
            egui::Align::LEFT => at.x,
            egui::Align::Center => at.x + width / 2.,
            egui::Align::RIGHT => at.x + width,
        };
        items.push(Paint::Text(pos2(x, at.y), gal, links));
        h
    }
    pub fn paint(
        &self,
        p: &egui::Painter,
        rich: Rich<'_>,
        body: Rect,
        font: f32,
        pointer: Option<Pos2>,
        math: &writer::MathCache,
        drawings: &drawings::Cache,
    ) -> Option<Hit> {
        let width = body.width().max(10.);
        let gap = font * 0.25;
        let mut items = Vec::new();
        let mut y = 0.;
        for block in rich.0 {
            match block {
                Block::Line(line) => {
                    let inset = line.inset(font).min(width / 2.);
                    let size = font * line.scale();
                    match line.marker {
                        Some(Marker::Task { checked, byte }) => {
                            let rect = Rect::from_center_size(
                                pos2(inset - 0.75 * font, y + size * 0.65),
                                Vec2::splat(size * 0.82),
                            );
                            items.push(Paint::Check(rect, checked, byte));
                        }
                        Some(Marker::Quote) => {}
                        Some(Marker::Bullet) => {
                            // List markers are geometry, independent of the topic font.
                            items.push(Paint::Bullet(
                                pos2((inset - 0.7 * font).max(size * 0.15), y + size * 0.62),
                                size * 0.14,
                            ));
                        }
                        Some(Marker::Number(n)) => {
                            let gal = p.layout_no_wrap(
                                format!("{n}."),
                                FontId::new(size, self.family.clone()),
                                self.color,
                            );
                            items.push(Paint::Text(
                                pos2((inset - size * 0.35 - gal.size().x).max(0.), y),
                                gal,
                                vec![],
                            ));
                        }
                        None => {}
                    }
                    let h = self
                        .typeset(
                            p,
                            math,
                            line.spans,
                            pos2(inset, y),
                            size,
                            (width - inset).max(10.),
                            egui::Align::LEFT,
                            line.heading != 0,
                            &mut items,
                        )
                        .max(size * 1.1);
                    if line.marker == Some(Marker::Quote) {
                        let x = (inset - font * 0.5).max(0.);
                        items.push(Paint::Line([pos2(x, y), pos2(x, y + h)]));
                    }
                    y += h + gap;
                }
                Block::Drawing(kind, source) => {
                    let preview = drawings.get(p.ctx(), kind, &source);
                    let natural = match &preview {
                        drawings::Preview::Ready(_, size) => Some(*size),
                        _ => drawings.size_hint(kind, &source),
                    };
                    let size = Rich::drawing_size(
                        width,
                        font,
                        font / canvas::text_size(self.doc, self.topic),
                        natural,
                    );
                    items.push(Paint::Drawing(
                        Rect::from_min_size(pos2((width - size.x) / 2., y), size),
                        preview,
                        kind,
                        source,
                    ));
                    y += size.y + gap;
                }
                Block::Table(table) => {
                    use pulldown_cmark::Alignment;
                    let cols = table.align.len();
                    if cols == 0 {
                        continue;
                    }
                    let cell_width = width / cols as f32;
                    let pad = (font * 0.35).min(cell_width * 0.12);
                    let top = y;
                    for (row_index, row) in table.rows.into_iter().enumerate() {
                        let mut height = font * 1.15;
                        let mut texts = vec![];
                        for (col, spans) in row.into_iter().enumerate().take(cols) {
                            let align = match table.align[col] {
                                Alignment::Right => egui::Align::RIGHT,
                                Alignment::Center => egui::Align::Center,
                                _ => egui::Align::LEFT,
                            };
                            let h = self.typeset(
                                p,
                                math,
                                spans,
                                pos2(col as f32 * cell_width + pad, y + pad),
                                font,
                                (cell_width - 2. * pad).max(1.),
                                align,
                                row_index == 0,
                                &mut texts,
                            );
                            height = height.max(h);
                        }
                        height += 2. * pad;
                        if row_index == 0 || row_index % 2 == 0 {
                            items.push(Paint::Fill(Rect::from_min_size(
                                pos2(0., y),
                                vec2(width, height),
                            )));
                        }
                        items.append(&mut texts);
                        items.push(Paint::Line([pos2(0., y), pos2(width, y)]));
                        y += height;
                    }
                    items.push(Paint::Line([pos2(0., y), pos2(width, y)]));
                    for col in 0..=cols {
                        let x = col as f32 * cell_width;
                        items.push(Paint::Line([pos2(x, top), pos2(x, y)]));
                    }
                    y += gap;
                }
            }
        }
        let origin = vec2(body.left(), body.center().y - (y - gap).max(0.) / 2.);
        let mut hit = None;
        for item in items {
            match item {
                Paint::Text(at, gal, links) => {
                    let at = at + origin;
                    if !links.is_empty()
                        && let Some(pos) = pointer
                        && let Some(url) = title_link_at(&gal, &links, pos - at.to_vec2())
                    {
                        hit = Some(Hit::Link(Arc::from(url)));
                    }
                    p.galley(at, gal, self.color);
                }
                Paint::Drawing(rect, result, kind, source) => {
                    let rect = rect.translate(origin);
                    if pointer.is_some_and(|p| rect.contains(p)) {
                        hit = Some(Hit::Drawing(kind, source));
                    }
                    match result {
                        drawings::Preview::Ready(texture, _) => {
                            p.image(texture.id(), rect, UV, Color32::WHITE);
                        }
                        drawings::Preview::Pending => {
                            p.text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                "…",
                                FontId::proportional(font),
                                self.color,
                            );
                        }
                        drawings::Preview::Error(error) => {
                            let gal = p.layout(
                                error,
                                FontId::proportional(font),
                                p.ctx().style_of(p.ctx().theme()).visuals.error_fg_color,
                                rect.width(),
                            );
                            p.with_clip_rect(rect).galley(rect.min, gal, self.color);
                        }
                    }
                }
                Paint::Formula(rect, tex, link) => {
                    let rect = rect.translate(origin);
                    p.image(tex.id(), rect, UV, self.color);
                    if let Some(url) = link {
                        p.line_segment(
                            [rect.left_bottom(), rect.right_bottom()],
                            Stroke::new(1., self.color),
                        );
                        if pointer.is_some_and(|pos| rect.contains(pos)) {
                            hit = Some(Hit::Link(url));
                        }
                    }
                }
                Paint::Line([a, b]) => {
                    p.line_segment(
                        [a + origin, b + origin],
                        Stroke::new(1., self.color.gamma_multiply(0.38)),
                    );
                }
                Paint::Fill(rect) => {
                    p.rect_filled(rect.translate(origin), 0., self.color.gamma_multiply(0.09));
                }
                Paint::Bullet(center, radius) => {
                    p.circle_filled(center + origin, radius, self.color);
                }
                Paint::Check(rect, checked, byte) => {
                    let rect = rect.translate(origin);
                    p.rect_stroke(
                        rect,
                        2.,
                        Stroke::new(1.2, self.color),
                        egui::StrokeKind::Inside,
                    );
                    if checked {
                        let a = rect.left_center() + vec2(rect.width() * 0.20, 0.);
                        let b =
                            rect.center_bottom() - vec2(rect.width() * 0.08, rect.height() * 0.24);
                        let c = rect.right_top() + vec2(-rect.width() * 0.19, rect.height() * 0.23);
                        p.add(egui::Shape::line(
                            vec![a, b, c],
                            Stroke::new(1.5, self.color),
                        ));
                    }
                    if pointer.is_some_and(|pos| rect.expand(3.).contains(pos)) {
                        hit = Some(Hit::Task(byte));
                    }
                }
            }
        }
        hit
    }
}

// Formatting a text selection also keeps it selected, so another style can be applied.
pub(super) fn wrap(
    text: &mut String,
    range: Option<egui::text::CCursorRange>,
    mark: &str,
) -> egui::text::CCursorRange {
    let count = text.chars().count();
    let (start, end) = range
        .map(|r| {
            let range = r.as_sorted_char_range();
            (range.start.0.min(count), range.end.0.min(count))
        })
        .unwrap_or((count, count));
    let byte = |i| text.char_indices().nth(i).map_or(text.len(), |(b, _)| b);
    let (a, b) = (byte(start), byte(end));
    let close = if mark == "<u>" { "</u>" } else { mark };
    let n = mark.len();
    // In ***bold italic***, the italic delimiters are the odd asterisks.
    // A pair of bold delimiters alone must not be mistaken for italic.
    let italic_wrapped = || {
        let left = text[..a].bytes().rev().take_while(|b| *b == b'*').count();
        let right = text[b..].bytes().take_while(|b| *b == b'*').count();
        left % 2 == 1 && right % 2 == 1
    };
    let wrapped = if mark == "*" {
        italic_wrapped()
    } else {
        text[..a].ends_with(mark) && text[b..].starts_with(close)
    };
    let (start, end) = if wrapped {
        text.replace_range(b..b + close.len(), "");
        text.replace_range(a - n..a, "");
        (start - n, end - n)
    } else {
        text.insert_str(b, close);
        text.insert_str(a, mark);
        (start + n, end + n)
    };
    egui::text::CCursorRange::two(
        egui::text::CCursor::new(start),
        egui::text::CCursor::new(end),
    )
}

pub(super) fn format_shortcut(ctx: &egui::Context) -> Option<&'static str> {
    ctx.input_mut(|i| {
        let (index, mark) = i
            .events
            .iter()
            .enumerate()
            .find_map(|(index, event)| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } if modifiers.command && !modifiers.alt => match key {
                    Key::B if !modifiers.shift => Some((index, "**")),
                    Key::I if !modifiers.shift => Some((index, "*")),
                    Key::U if !modifiers.shift => Some((index, "<u>")),
                    Key::Backtick => Some((index, "~~")),
                    _ => None,
                },
                _ => None,
            })?;
        i.events.remove(index);
        Some(mark)
    })
}

fn web_url(s: &str) -> Option<String> {
    let s = s.trim();
    let (scheme, rest) = s.split_once("://")?;
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
        || rest.split(['/', '?', '#']).next().is_none_or(str::is_empty)
        || rest
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '\\'))
    {
        return None;
    }
    Some(format!("{}://{rest}", scheme.to_ascii_lowercase()))
}

fn link_selection(text: &mut String, range: egui::text::CCursorRange, url: &str) -> usize {
    let range = range.as_sorted_char_range();
    let byte = |i| text.char_indices().nth(i).map_or(text.len(), |(b, _)| b);
    let (start, end) = (byte(range.start.0), byte(range.end.0));
    let label = text[start..end]
        .replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
        .replace(['\n', '\r'], " ");
    let markup = if url.contains(['(', ')']) {
        format!("[{label}](<{url}>)")
    } else {
        format!("[{label}]({url})")
    };
    text.replace_range(start..end, &markup);
    range.start.0 + markup.chars().count()
}

pub(super) fn paste_link(ctx: &egui::Context, id: egui::Id, text: &mut String) -> bool {
    if !ctx.memory(|m| m.has_focus(id)) {
        return false;
    }
    let Some(mut state) = egui::text_edit::TextEditState::load(ctx, id) else {
        return false;
    };
    let Some(range) = state.cursor.char_range().filter(|range| !range.is_empty()) else {
        return false;
    };
    let url = ctx.input_mut(|i| {
        let (index, url) = i
            .events
            .iter()
            .enumerate()
            .find_map(|(index, event)| match event {
                egui::Event::Paste(s) => web_url(s).map(|url| (index, url)),
                _ => None,
            })?;
        i.events.remove(index);
        Some(url)
    });
    let Some(url) = url else {
        return false;
    };
    let at = link_selection(text, range, &url);
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(at),
        )));
    state.store(ctx, id);
    true
}

pub(super) fn prepare_edit(ctx: &egui::Context, id: egui::Id, text: &mut String) -> bool {
    if !ctx.memory(|m| m.has_focus(id)) {
        return false;
    }
    let mut changed = false;
    while let Some(mark) = format_shortcut(ctx) {
        format_edit(ctx, id, text, mark);
        changed = true;
    }
    paste_link(ctx, id, text) || changed
}

pub(super) fn format_edit(ctx: &egui::Context, id: egui::Id, text: &mut String, mark: &str) {
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(wrap(text, state.cursor.char_range(), mark)));
    state.store(ctx, id);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn statistics_list_paints_four_bullets_and_equations() {
        let source = r"An important distinction in mathematical statistics:
- \(X_i\): a random variable.
- \(x_i\): an observed value of that random variable.
- \(\bar X\): a random variable that represents the sample mean.
- \(\bar x\): the calculated sample mean from a particular sample.
The capitalized sample mean has a probability distribution. The observed sample mean is a number.";
        let mut doc = Document::new();
        doc.topics[0].title = source.into();
        let ctx = egui::Context::default();
        let math = writer::MathCache::default();
        let mut body = Rect::NOTHING;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let style = TopicStyle {
                doc: &doc,
                topic: &doc.topics[0],
                family: &egui::FontFamily::Proportional,
                bold_weight: None,
                color: Color32::BLACK,
            };
            let rich = crate::topic_markdown::parse(&doc.topics[0].title).unwrap();
            let height = rich.height_measured(
                270.,
                16.,
                None,
                None,
                Some(&|s, f, _| {
                    ui.painter()
                        .layout_job(math_text_job(
                            s,
                            egui::TextFormat::simple(FontId::proportional(f), Color32::BLACK),
                        ))
                        .size()
                        .x
                }),
            );
            body = Rect::from_min_size(pos2(10., 10.), vec2(270., height));
            style.paint(
                ui.painter(),
                rich,
                body,
                16.,
                None,
                &math,
                &drawings::Cache::default(),
            );
        });
        output.textures_delta.clear();
        assert_eq!(
            output
                .shapes
                .iter()
                .filter(|s| matches!(s.shape, egui::Shape::Circle(_)))
                .count(),
            4
        );
        let images: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Mesh(mesh) => Some(mesh.calc_bounds()),
                _ => None,
            })
            .collect();
        assert_eq!(images.len(), 4);
        assert!(
            images
                .iter()
                .all(|r| (r.left() - body.left() - 1.4 * 16.).abs() < 1.)
        );
        for item in &output.shapes {
            let bounds = item.shape.visual_bounding_rect();
            assert!(
                body.expand(4.).contains_rect(bounds),
                "{bounds:?} outside {body:?}"
            );
        }
    }
    #[test]
    fn formatting_toggles_around_a_unicode_selection() {
        let mut text = "A café".to_owned();
        let range =
            egui::text::CCursorRange::two(egui::text::CCursor::new(2), egui::text::CCursor::new(6));
        let wrapped = wrap(&mut text, Some(range), "**");
        assert_eq!(text, "A **café**");
        let combined = wrap(&mut text, Some(wrapped), "*");
        assert_eq!(text, "A ***café***");
        assert_eq!(wrap(&mut text, Some(combined), "*"), wrapped);
        assert_eq!(text, "A **café**");
        assert_eq!(wrap(&mut text, Some(wrapped), "**"), range);
        assert_eq!(text, "A café");
    }
    #[test]
    fn url_paste_uses_selected_text_for_the_label() {
        let mut text = "A café [here] now".to_owned();
        let range = egui::text::CCursorRange::two(
            egui::text::CCursor::new(2),
            egui::text::CCursor::new(13),
        );
        let url = web_url(" https://example.org/page(a) \n").unwrap();
        link_selection(&mut text, range, &url);
        assert_eq!(
            text,
            "A [café \\[here\\]](<https://example.org/page(a)>) now"
        );
        assert!(web_url("regular pasted text").is_none());
        assert!(web_url("javascript:alert(1)").is_none());
        assert!(web_url("https:///missing").is_none());
    }
}
