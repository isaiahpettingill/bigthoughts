//! Markdown-aware edits are delivered through TextEdit so they participate in
//! its normal undo history and preserve Unicode cursor positions.
use super::*;
use std::ops::Range;

struct Change {
    bytes: Range<usize>,
    insert: String,
}

fn indent(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}
fn outdent(line: &str) -> &str {
    line.strip_prefix('\t')
        .or_else(|| line.strip_prefix("    "))
        .or_else(|| line.strip_prefix("  "))
        .or_else(|| line.strip_prefix(' '))
        .unwrap_or(line)
}
fn marker(line: &str) -> Option<(usize, String)> {
    let n = line.bytes().take_while(u8::is_ascii_digit).count();
    let symbol = line[n..].chars().next()?;
    let mut next = if n == 0 && matches!(symbol, '-' | '*' | '+') {
        format!("{symbol} ")
    } else if (1..=9).contains(&n) && matches!(symbol, '.' | ')') {
        let number = line[..n].parse::<u32>().ok()? + 1;
        if line.starts_with('0') {
            format!("{number:0n$}{symbol} ")
        } else {
            format!("{number}{symbol} ")
        }
    } else {
        return None;
    };
    let rest = &line[n + 1..];
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let mut body = rest.trim_start_matches([' ', '\t']);
    if let Some(task) = body.get(..3)
        && matches!(task, "[ ]" | "[x]" | "[X]")
        && (body.len() == 3 || body[3..].starts_with([' ', '\t']))
    {
        next.push_str("[ ] ");
        body = body[3..].trim_start_matches([' ', '\t']);
    }
    Some((line.len() - body.len(), next))
}

fn plan(text: &str, selection: Range<usize>, key: Key, shift: bool) -> Option<Change> {
    let at = selection.start;
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| i + at);
    let line = text[start..end].trim_end_matches('\r');
    let whitespace = indent(line);
    let mut rest = &line[whitespace.len()..];
    while let Some(inner) = rest.strip_prefix('>') {
        rest = inner.trim_start_matches([' ', '\t']);
    }
    let prefix = &line[..line.len() - rest.len()];
    let list = marker(rest);
    if key == Key::Tab {
        if list.is_none() && selection.is_empty() {
            return None;
        }
        let before = &text[start..selection.end];
        let mut insert = String::new();
        for chunk in before.split_inclusive('\n') {
            if shift {
                insert.push_str(outdent(chunk));
            } else {
                insert.push_str("    ");
                insert.push_str(chunk);
            }
        }
        if before.is_empty() && !shift {
            insert.push_str("    ");
        }
        return Some(Change {
            bytes: start..selection.end,
            insert,
        });
    }
    if key != Key::Enter {
        return None;
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let change = |insert: String| {
        Some(Change {
            bytes: selection.clone(),
            insert,
        })
    };
    if shift {
        return change(newline.into());
    }
    if !selection.is_empty() || at < start + prefix.len() {
        return None;
    }
    // A list-like line inside code or a display equation is literal.
    if text.contains(['`', '~'])
        && pulldown_cmark::Parser::new(text)
            .into_offset_iter()
            .any(|(e, r)| {
                matches!(
                    e,
                    pulldown_cmark::Event::Start(pulldown_cmark::Tag::CodeBlock(_))
                ) && r.start <= at
                    && at <= r.end
            })
        || crate::math_source::regions(text)
            .0
            .iter()
            .any(|r| !r.inline && r.source.start < at && at < r.source.end)
    {
        return change(format!("{newline}{whitespace}"));
    }
    if let Some((len, next)) = list {
        if at < start + prefix.len() + len {
            return None;
        }
        if rest[len..].trim().is_empty() {
            let insert = if !whitespace.is_empty() {
                outdent(line).to_owned()
            } else if !prefix.is_empty() {
                prefix.to_owned()
            } else if start > 0 {
                newline.into()
            } else {
                String::new()
            };
            return Some(Change {
                bytes: start..start + line.len(),
                insert,
            });
        }
        return change(format!("{newline}{prefix}{next}"));
    }
    if prefix.contains('>') {
        if rest.is_empty() {
            return Some(Change {
                bytes: start + prefix.rfind('>')?..start + line.len(),
                insert: String::new(),
            });
        }
        return change(format!("{newline}{prefix}"));
    }
    None
}

pub(super) fn prepare(ctx: &egui::Context, id: egui::Id, text: &str) {
    if !ctx.memory(|m| m.has_focus(id)) {
        return;
    }
    let Some((index, key, shift)) = ctx.input(|i| {
        i.events.iter().enumerate().find_map(|(index, e)| match e {
            egui::Event::Key {
                key: key @ (Key::Enter | Key::Tab),
                pressed: true,
                modifiers,
                ..
            } if !modifiers.command && !modifiers.ctrl && !modifiers.alt => {
                Some((index, *key, modifiers.shift))
            }
            _ => None,
        })
    }) else {
        return;
    };
    let Some(mut state) = egui::text_edit::TextEditState::load(ctx, id) else {
        return;
    };
    let Some(cursor) = state.cursor.char_range() else {
        return;
    };
    let range = cursor.as_sorted_char_range();
    let byte = |n| text.char_indices().nth(n).map_or(text.len(), |(i, _)| i);
    let Some(change) = plan(text, byte(range.start.0)..byte(range.end.0), key, shift) else {
        return;
    };
    if change.insert == text[change.bytes.clone()] {
        ctx.input_mut(|i| {
            i.events.remove(index);
        });
        return;
    }
    let cursor = |i| egui::text::CCursor::new(text[..i].chars().count());
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(
            cursor(change.bytes.start),
            cursor(change.bytes.end),
        )));
    state.store(ctx, id);
    ctx.input_mut(|i| {
        i.events[index] = if change.insert.is_empty() {
            egui::Event::Key {
                key: Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }
        } else {
            egui::Event::Paste(change.insert)
        };
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn markdown_enter_and_indent() {
        for (input, key, shift, expected) in [
            ("- α|β", Key::Enter, false, "- α\n- β"),
            ("3. record|", Key::Enter, false, "3. record\n4. "),
            ("  + [X] done|", Key::Enter, false, "  + [X] done\n  + [ ] "),
            ("- first\n- |", Key::Enter, false, "- first\n\n"),
            ("- first\n    - |", Key::Enter, false, "- first\n- "),
            ("- item|", Key::Enter, true, "- item\n"),
            ("> > quote|", Key::Enter, false, "> > quote\n> > "),
            ("> |", Key::Enter, false, ""),
            (
                "```text\n- literal|\n```",
                Key::Enter,
                false,
                "```text\n- literal\n\n```",
            ),
            ("$$\n- x|\n$$", Key::Enter, false, "$$\n- x\n\n$$"),
            ("- α|β", Key::Tab, false, "    - αβ"),
            ("    - α|β", Key::Tab, true, "- αβ"),
        ] {
            let at = input.find('|').unwrap();
            let mut text = input.replace('|', "");
            let edit = plan(&text, at..at, key, shift).unwrap();
            text.replace_range(edit.bytes, &edit.insert);
            assert_eq!(text, expected, "{input}");
        }
    }
    #[test]
    fn successive_editor_keys_preserve_the_caret() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("markdown test");
        let mut text = "- [x] α".to_string();
        for (key, expected) in [
            (None, "- [x] α"),
            (Some(Key::Enter), "- [x] α\n- [ ] "),
            (Some(Key::Tab), "- [x] α\n    - [ ] "),
            (Some(Key::Enter), "- [x] α\n- [ ] "),
            (Some(Key::Enter), "- [x] α\n\n"),
        ] {
            let mut input = egui::RawInput::default();
            if let Some(key) = key {
                input.events.push(egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                    physical_key: None,
                });
            }
            ctx.run_ui(input, |ui| {
                if key.is_none() {
                    ui.memory_mut(|m| m.request_focus(id));
                }
                prepare(&ctx, id, &text);
                let out = egui::TextEdit::multiline(&mut text)
                    .id(id)
                    .lock_focus(true)
                    .cursor_at_end(true)
                    .show(ui);
                assert_eq!(
                    out.cursor_range.unwrap().primary.index.0,
                    text.chars().count()
                );
            })
            .textures_delta
            .clear();
            assert_eq!(text, expected);
        }
    }
}
