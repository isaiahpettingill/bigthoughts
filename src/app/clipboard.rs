use super::*;

const FORMATS: &[(&str, &str)] = &[
    ("image/svg+xml", "svg"),
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/webp", "webp"),
    ("image/gif", "gif"),
];

// Browsers may supply the SVG only in the HTML fragment alongside a PNG.
// Never fetch remote URLs or interpret an entire copied web page as an image.
fn html_svg(html: &str) -> Option<&str> {
    let fragment = html
        .split_once("<!--StartFragment-->")
        .map_or(html, |(_, rest)| {
            rest.split_once("<!--EndFragment-->")
                .map_or(rest, |(s, _)| s)
        })
        .trim();
    if fragment.starts_with("<svg") && fragment.ends_with("</svg>") {
        return Some(fragment);
    }
    let img = fragment.strip_prefix("<img ")?.strip_suffix('>')?;
    if img.contains('<') {
        return None;
    }
    let (_, src) = img.split_once("src=")?;
    let quote = src.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let (url, _) = src[1..].split_once(quote)?;
    url.starts_with("data:image/svg+xml").then_some(url)
}

#[test]
fn browser_svg_fragment_is_self_contained() {
    let html = r#"<html><!--StartFragment--><img src="data:image/svg+xml,%3Csvg%20width='40'%20height='30'%3E%3Ctext%20y='20'%3EA%3C/text%3E%3C/svg%3E"><!--EndFragment--></html>"#;
    let url = html_svg(html).unwrap();
    assert!(media::clipboard_svg(url.as_bytes()).is_ok());
    assert!(html_svg(r#"<img src="https://example.org/diagram.svg">"#).is_none());
    assert!(html_svg("<p>Prose</p><svg></svg>").is_none());
}

#[cfg(target_os = "linux")]
fn mime_image() -> Option<Result<(Vec<u8>, &'static str), String>> {
    use std::io::Read;
    use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents, get_mime_types};
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return None;
    }
    let types = get_mime_types(ClipboardType::Regular, Seat::Unspecified).ok()?;
    let offered = |mime: &str| {
        types.iter().find(|t| {
            t.split(';')
                .next()
                .unwrap()
                .trim()
                .eq_ignore_ascii_case(mime)
        })
    };
    let read = |mime: &str, limit| {
        let (pipe, _) = get_contents(
            ClipboardType::Regular,
            Seat::Unspecified,
            MimeType::Specific(mime),
        )
        .ok()?;
        let mut bytes = Vec::new();
        pipe.take(limit + 1).read_to_end(&mut bytes).ok()?;
        (!bytes.is_empty()).then_some(bytes)
    };
    if let Some(bytes) = offered("image/svg+xml").and_then(|m| read(m, 4 * 1024 * 1024)) {
        return Some(Ok((bytes, "svg")));
    }
    if let Some(html) = offered("text/html").and_then(|m| read(m, 16 * 1024 * 1024))
        && let Ok(html) = std::str::from_utf8(&html)
        && let Some(svg) = html_svg(html)
    {
        return Some(Ok((svg.as_bytes().to_vec(), "svg")));
    }
    for &(mime, ext) in &FORMATS[1..] {
        if let Some(bytes) = offered(mime).and_then(|m| read(m, media::MAX_FILE)) {
            return Some(Ok((bytes, ext)));
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn mime_image() -> Option<Result<(Vec<u8>, &'static str), String>> {
    use clipboard_win::{formats::RawData, get_clipboard, is_format_avail, register_format};
    let (format, ext) = [
        ("image/svg+xml", "svg"),
        ("PNG", "png"),
        ("image/png", "png"),
    ]
    .into_iter()
    .find_map(|(name, ext)| {
        let format = register_format(name)?;
        is_format_avail(format.get()).then_some((format, ext))
    })?;
    Some(
        get_clipboard(RawData(format.get()))
            .map(|mut bytes: Vec<u8>| {
                while ext == "svg" && bytes.last() == Some(&0) {
                    bytes.pop();
                }
                (bytes, ext)
            })
            .map_err(|e| e.to_string()),
    )
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn mime_image() -> Option<Result<(Vec<u8>, &'static str), String>> {
    None
}

fn fallback_image() -> Option<Result<(Vec<u8>, &'static str), String>> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    if let Ok(html) = clipboard.get().html()
        && let Some(svg) = html_svg(&html)
    {
        return Some(Ok((svg.as_bytes().to_vec(), "svg")));
    }
    let paths = clipboard.get().file_list().unwrap_or_default();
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
    // The normal egui fallback prefers a browser's text URL over its bitmap.
    let image = clipboard.get_image().ok()?;
    if image.width > 4096 || image.height > 4096 || image.width * image.height > 8 * 1024 * 1024 {
        return Some(Err("Clipboard image exceeds the image limit".into()));
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([image.width, image.height], &image.bytes);
    Some(images::clipboard_png(&image).map(|png| (png, "png")))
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
            && let Some(image) = mime_image().or_else(fallback_image)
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
