//! Render formulas in a TextEdit without changing its source or cursor indices.
use super::*;
use crate::math_source::{self, Display};
use std::ops::Range;

type Cursor = egui::text::CCursorRange;
pub(super) fn cursor(ctx: &egui::Context, id: egui::Id) -> Option<Cursor> {
    egui::text_edit::TextEditState::load(ctx, id)?
        .cursor
        .char_range()
}
fn chars(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start].chars().count();
    start..start + text[range].chars().count()
}
fn active(range: &Range<usize>, cursor: Option<Cursor>) -> bool {
    cursor.is_some_and(|c| {
        let selected = c.as_sorted_char_range();
        range.start < selected.end.0 && selected.start.0 < range.end
    })
}

pub(super) struct Preview {
    chars: Range<usize>,
    tex: String,
    inline: bool,
    size: Vec2,
    ascent: f32,
}
fn copy(job: &mut egui::text::LayoutJob, current: &egui::text::LayoutJob, range: Range<usize>) {
    for section in &current.sections {
        let start = range.start.max(section.byte_range.start.into());
        let end = range.end.min(section.byte_range.end.into());
        if start < end {
            job.append(&current.text[start..end], 0., section.format.clone());
        }
    }
}

pub(super) fn layout(
    ui: &Ui,
    text: &str,
    width: f32,
    base: egui::TextFormat,
    align: egui::Align,
    cursor: Option<Cursor>,
    previews: &mut Vec<Preview>,
) -> std::sync::Arc<egui::Galley> {
    let mut original = writer::styled_job(ui, text, width, base.clone());
    original.halign = align;
    original.keep_trailing_whitespace = true;
    let mut job = egui::text::LayoutJob {
        wrap: original.wrap.clone(),
        halign: align,
        keep_trailing_whitespace: true,
        ..Default::default()
    };
    previews.clear();
    let mut end = 0;
    for region in math_source::all(text).into_iter().take(128) {
        let range = chars(text, region.source.clone());
        if range.is_empty() || active(&range, cursor) {
            continue;
        }
        let Some(tex) = region.render_source(text) else {
            continue;
        };
        let Some(drawing) = crate::formula::formula(&tex, region.inline) else {
            continue;
        };
        let size =
            drawing.size * (base.font_id.size / 16.).min((width * 0.96).max(1.) / drawing.size.x);
        copy(&mut job, &original, end..region.source.start);
        end = region.source.end;
        // Shadow glyphs retain the source's *character count* (including line
        // breaks inside a display). Editing and clipboard operations still use
        // the original buffer, not these invisible layout-only glyphs.
        let mut f = egui::TextFormat::simple(FontId::monospace(1.), Color32::TRANSPARENT);
        let advance = ui.fonts_mut(|fonts| fonts.glyph_width(&f.font_id, 'x'));
        f.extra_letter_spacing = size.x / range.len() as f32 - advance;
        f.line_height = Some((base.font_id.size * 1.25).max(size.y + 2.));
        job.append(&"x".repeat(range.len()), 0., f);
        previews.push(Preview {
            chars: range,
            tex: tex.into_owned(),
            inline: region.inline,
            size,
            ascent: drawing.ascent * size.y / drawing.size.y,
        });
    }
    if previews.is_empty() {
        return ui.fonts_mut(|f| f.layout_job(original));
    }
    copy(&mut job, &original, end..text.len());
    debug_assert_eq!(job.text.chars().count(), text.chars().count());
    ui.fonts_mut(|f| f.layout_job(job))
}

fn caret_at(index: usize) -> egui::text::CCursor {
    let mut caret = egui::text::CCursor::new(index);
    caret.prefer_next_row = true;
    caret
}
fn place(out: &egui::text_edit::TextEditOutput, index: usize) -> Rect {
    out.galley
        .pos_from_cursor(caret_at(index))
        .translate(out.galley_pos.to_vec2() - vec2(out.galley.rect.left(), 0.))
}
fn active_source(text: &str, cursor: Cursor) -> Option<Display> {
    if let Some(region) = math_source::all(text)
        .into_iter()
        .find(|r| active(&chars(text, r.source.clone()), Some(cursor)))
    {
        return Some(region);
    }
    // Preview a valid prefix before the closing delimiter has been typed.
    if !cursor.is_empty() {
        return None;
    }
    let end = text
        .char_indices()
        .nth(cursor.primary.index.0)
        .map_or(text.len(), |(i, _)| i);
    math_source::open_at(&text[..end])
}
pub(super) fn paint(
    ui: &Ui,
    out: &egui::text_edit::TextEditOutput,
    text: &str,
    old: Option<Cursor>,
    previews: Vec<Preview>,
    cache: &writer::MathCache,
    font: &FontId,
    color: Color32,
) {
    let ctx = ui.ctx();
    let new = out.cursor_range;
    let painter = ui
        .painter()
        .with_clip_rect(out.text_clip_rect.expand2(vec2(0., font.size)));
    for item in previews {
        if let Some((image, _)) = writer::texture(cache, ctx, &item.tex, item.inline) {
            let start = place(out, item.chars.start);
            let row = out
                .galley
                .layout_from_cursor(caret_at(item.chars.start))
                .row;
            let top = if item.inline {
                out.galley.rows.get(row).and_then(|row| {
                    row.glyphs
                        .iter()
                        .find(|g| g.font_height >= font.size * 0.8)
                        .map(|glyph| out.galley_pos.y + row.pos.y + glyph.pos.y - item.ascent)
                })
            } else {
                None
            };
            let area = Rect::from_min_size(
                pos2(
                    start.left(),
                    top.unwrap_or(start.center().y - item.size.y / 2.),
                ),
                item.size,
            );
            painter.image(image.id(), area, UV, color);
        }
    }
    if !out.response.has_focus() {
        return;
    }
    if old != new {
        ctx.request_repaint();
    }
    let Some(cursor) = new else {
        return;
    };
    let Some(region) = active_source(text, cursor) else {
        return;
    };
    let Some(tex) = region.render_source(text) else {
        return;
    };
    let Some((image, native)) = writer::texture(cache, ctx, &tex, region.inline) else {
        return;
    };
    let screen = ctx.content_rect().shrink(5.);
    let size = native
        * (font.size / 14.)
            .min(320. / native.x)
            .min(150. / native.y)
            .min((screen.width() - 14.).max(1.) / native.x);
    let caret = place(out, cursor.primary.index.0);
    let panel_size = size + vec2(14., 10.);
    let x = (caret.left() - panel_size.x / 2.).clamp(
        screen.left(),
        (screen.right() - panel_size.x).max(screen.left()),
    );
    let formula_top = place(out, chars(text, region.source.clone()).start)
        .top()
        .min(caret.top());
    let y = (formula_top - panel_size.y - 5.).max(screen.top());
    let panel = Rect::from_min_size(pos2(x, y), panel_size);
    let tooltip = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        out.response.id.with("math preview"),
    ));
    let visuals = ui.visuals();
    tooltip.rect(
        panel,
        5.,
        visuals.window_fill,
        visuals.window_stroke,
        egui::StrokeKind::Inside,
    );
    tooltip.image(
        image.id(),
        Rect::from_center_size(panel.center(), size),
        UV,
        visuals.text_color(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caret_enters_math_without_including_the_outer_boundaries() {
        let s = "µ $x^2$ %% beta %%";
        let at = |i| Cursor::one(egui::text::CCursor::new(i));
        assert!(active_source(s, at(2)).is_none());
        assert_eq!(
            active_source(s, at(4)).unwrap().render_source(s).as_deref(),
            Some("x^2")
        );
        assert!(active_source(s, at(7)).is_none());
        assert_eq!(
            active_source(s, at(11))
                .unwrap()
                .render_source(s)
                .as_deref(),
            Some("%%beta%%")
        );
        let partial = "test %% alpha";
        assert_eq!(
            active_source(partial, at(partial.len()))
                .unwrap()
                .render_source(partial)
                .as_deref(),
            Some("%%alpha%%")
        );
    }
}
