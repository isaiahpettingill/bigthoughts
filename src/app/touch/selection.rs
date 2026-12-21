use super::*;
use egui::text::{CCursor, CCursorRange};

#[derive(Clone)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(in crate::app) struct Command(pub egui::Id, pub &'static str, pub String);
#[derive(Clone, Default)]
struct Hold {
    word: std::ops::Range<usize>,
    range: CCursorRange,
    dragging: bool,
}
fn word(text: &str, at: usize) -> std::ops::Range<usize> {
    let mut iter = text.chars();
    let Some(ch) = iter.nth(at) else {
        return at..at;
    };
    let part = |c: char| c.is_alphanumeric() || c == '_';
    if !part(ch) {
        return at..at + 1;
    }
    let end = at + 1 + iter.clone().take_while(|&c| part(c)).count();
    let before = &text[..text.len() - iter.as_str().len() - ch.len_utf8()];
    at - before.chars().rev().take_while(|&c| part(c)).count()..end
}
fn extend(word: &std::ops::Range<usize>, at: usize) -> CCursorRange {
    let (a, b) = if at < word.start {
        (word.end, at)
    } else {
        (word.start, word.end.max(at))
    };
    CCursorRange::two(CCursor::new(a), CCursor::new(b))
}
// Keep the original word anchored while dragging. Galley coordinates account
// for zoom, line wrapping, horizontal scrolling and centered topic titles.
pub(in crate::app) fn update(out: &egui::text_edit::TextEditOutput, text: &str) -> bool {
    if !cfg!(target_os = "android") {
        return false;
    }
    let response = &out.response;
    let ctx = &response.ctx;
    let id = response.id.with("selection hold");
    let mut hold = ctx.data_mut(|d| d.remove_temp::<Hold>(id));
    let (origin, pos, down, pressed) = ctx.input(|i| {
        (
            i.pointer.press_origin(),
            i.pointer.interact_pos(),
            i.pointer.primary_down(),
            i.pointer.any_pressed(),
        )
    });
    let painted = out.galley_pos - vec2(out.galley.rect.left(), 0.);
    let index = |pos: Pos2| {
        out.galley
            .cursor_from_pos(pos - painted)
            .index
            .0
            .min(text.chars().count())
    };
    if response.long_touched()
        && let Some(pos) = origin.or(pos)
    {
        let word = word(text, index(pos));
        hold = Some(Hold {
            range: extend(&word, word.end),
            word,
            dragging: true,
        });
    }
    let Some(mut h) = hold else { return false };
    // The floating toolbar briefly takes focus on pointer-down. Keep both
    // the selection and the toolbar alive through the button's release.
    if response.changed()
        || (!h.dragging
            && !pressed
            && !response.has_focus()
            && !down
            && !ctx.input(|i| i.pointer.any_released()))
    {
        return false;
    }
    let mut keep = true;
    if h.dragging {
        if let Some(p) = pos {
            h.range = extend(&h.word, index(p));
        }
        h.dragging = down;
    } else {
        let screen = ctx.content_rect();
        let caret = out
            .galley
            .pos_from_cursor(h.range.primary)
            .translate(painted.to_vec2());
        let y = if caret.top() - screen.top() > 62. {
            caret.top() - 60.
        } else {
            caret.bottom() + 4.
        };
        let area = egui::Area::new(id)
            .order(egui::Order::Foreground)
            .movable(false)
            .constrain_to(screen)
            .fixed_pos(pos2((caret.center().x - 125.).max(screen.left()), y))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    targets(ui);
                    ui.horizontal(|ui| {
                        for label in ["Cut", "Copy", "Paste", "Select all"] {
                            if ui
                                .add_enabled(
                                    !h.range.is_empty() || matches!(label, "Paste" | "Select all"),
                                    egui::Button::new(label),
                                )
                                .clicked()
                            {
                                if label == "Select all" {
                                    h.range = CCursorRange::select_all_str(text);
                                } else {
                                    ctx.data_mut(|d| {
                                        d.insert_temp(
                                            egui::Id::NULL,
                                            Command(
                                                response.id,
                                                label,
                                                h.range.slice_str(text).to_owned(),
                                            ),
                                        )
                                    });
                                    keep = false;
                                }
                            }
                        }
                    });
                });
            });
        if pressed && !pos.is_some_and(|p| area.response.rect.contains(p)) {
            return false;
        }
    }
    response.request_focus();
    let mut state = out.state.clone();
    state.cursor.set_char_range(Some(h.range));
    state.store(ctx, response.id);
    if down || !keep || out.cursor_range != Some(h.range) {
        ctx.request_repaint();
    }
    if keep {
        ctx.data_mut(|d| d.insert_temp(id, h));
    }
    true
}

#[cfg(test)]
#[test]
fn held_word_extends_both_ways() {
    let text = "Été βeta\nthird";
    let w = word(text, 6);
    assert_eq!(extend(&w, 5).slice_str(text), "βeta");
    assert_eq!(extend(&w, 0).slice_str(text), "Été βeta");
    assert_eq!(extend(&w, 14).slice_str(text), "βeta\nthird");
    assert_eq!(word("", 0), 0..0);
}
