use super::*;

const FORMATS: &[(&str, &str)] = &[
    ("image/svg+xml", "svg"),
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/webp", "webp"),
    ("image/gif", "gif"),
];

#[cfg(target_os = "linux")]
fn mime_image() -> Option<Result<(Vec<u8>, &'static str), String>> {
    use std::io::Read;
    use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents, get_mime_types};
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return None;
    }
    let types = get_mime_types(ClipboardType::Regular, Seat::Unspecified).ok()?;
    let &(mime, ext) = FORMATS.iter().find(|(mime, _)| types.contains(*mime))?;
    let (pipe, _) = get_contents(
        ClipboardType::Regular,
        Seat::Unspecified,
        MimeType::Specific(mime),
    )
    .ok()?;
    let mut bytes = Vec::new();
    Some(
        pipe.take(media::MAX_FILE + 1)
            .read_to_end(&mut bytes)
            .map(|_| (bytes, ext))
            .map_err(|e| e.to_string()),
    )
}

#[cfg(target_os = "windows")]
fn mime_image() -> Option<Result<(Vec<u8>, &'static str), String>> {
    use clipboard_win::{formats::RawData, get_clipboard, is_format_avail, register_format};
    let format = register_format("image/svg+xml")?;
    if !is_format_avail(format.get()) {
        return None;
    }
    Some(
        get_clipboard(RawData(format.get()))
            .map(|mut bytes: Vec<u8>| {
                while bytes.last() == Some(&0) {
                    bytes.pop();
                }
                (bytes, "svg")
            })
            .map_err(|e| e.to_string()),
    )
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn mime_image() -> Option<Result<(Vec<u8>, &'static str), String>> {
    None
}

fn file_image() -> Option<Result<(Vec<u8>, &'static str), String>> {
    let paths = arboard::Clipboard::new().ok()?.get().file_list().ok()?;
    for path in paths {
        let Some(ext) = path.extension().and_then(|v| v.to_str()) else {
            continue;
        };
        let ext = if ext.eq_ignore_ascii_case("jpeg") {
            Some("jpg")
        } else {
            FORMATS
                .iter()
                .find_map(|(_, kind)| ext.eq_ignore_ascii_case(kind).then_some(*kind))
        };
        if let Some(ext) = ext {
            return Some(media::read_file(&path, media::MAX_FILE).map(|b| (b, ext)));
        }
    }
    None
}

impl BigThoughts {
    pub(super) fn request_paste(&mut self, ctx: &egui::Context, placement: Placement) {
        if self.tabs.editing()
            && self.pending.is_none()
            && self.notice.is_none()
            && self.overlay.is_none()
            && self.tools.open.is_none()
            && !self.keys.open
            && self.show.is_none()
            && !self.fonts.open
            && (self.writer.is_some() || self.draft.is_some() || !ctx.text_edit_focused())
            && let Some(image) = mime_image().or_else(file_image)
        {
            self.paste_placement = None;
            match image {
                Ok((bytes, ext)) => {
                    let at = (self.writer.is_none() && self.draft.is_none()).then_some(placement);
                    self.paste_image_data(ctx, &bytes, ext, at);
                }
                Err(e) => self.notice = Some(e),
            }
            return;
        }
        self.queue_paste(ctx, placement);
    }

    pub(super) fn clipboard_shortcuts(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        raw.events.retain_mut(|event| {
            let egui::Event::Key {
                key,
                modifiers: m,
                pressed: true,
                ..
            } = *event
            else {
                return true;
            };
            if key == Key::Paste
                || m.command_only() && key == Key::V
                || cfg!(target_os = "windows") && m.shift && key == Key::Insert
            {
                self.request_paste(ctx, Placement::Child);
                false
            } else if key == Key::Copy
                || m.command_only() && key == Key::C
                || cfg!(target_os = "windows") && m.ctrl && key == Key::Insert
            {
                *event = egui::Event::Copy;
                true
            } else if key == Key::Cut
                || m.command_only() && key == Key::X
                || cfg!(target_os = "windows") && m.shift && key == Key::Delete
            {
                *event = egui::Event::Cut;
                true
            } else {
                true
            }
        });
    }
}
