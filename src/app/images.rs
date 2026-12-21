use super::*;
use std::sync::mpsc;
mod viewer;
pub(super) use viewer::{Source, Viewer, expand_button};
type Loaded = Result<media::Graphic, String>;
struct Entry {
    image: Loaded,
    bytes: usize,
    used: u64,
}
#[derive(Default)]
pub(super) struct Cache {
    entries: HashMap<String, Entry>,
    loading: HashMap<String, mpsc::Receiver<Loaded>>,
    bytes: usize,
    frame: u64,
}
impl Cache {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn begin(&mut self) {
        self.frame += 1;
        let frame = self.frame;
        self.loading.retain(|file, rx| {
            let result = match rx.try_recv() {
                Ok(g) => g,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(_) => Err("Decode stopped".into()),
            };
            let bytes = result
                .as_ref()
                .map(|g| g.frames.iter().map(|f| f.tex.byte_size()).sum())
                .unwrap_or(0);
            self.bytes += bytes;
            self.entries.insert(
                file.clone(),
                Entry {
                    image: result,
                    bytes,
                    used: frame,
                },
            );
            false
        });
        let limit = if cfg!(target_os = "android") { 24 } else { 48 } * 1024 * 1024;
        if self.bytes > limit {
            let mut evict: Vec<_> = self
                .entries
                .iter()
                .filter(|(_, e)| e.used + 1 < frame)
                .map(|(k, e)| (e.used, k.clone()))
                .collect();
            evict.sort_unstable();
            for (_, k) in evict {
                if self.bytes <= limit {
                    break;
                }
                self.bytes -= self.entries.remove(&k).unwrap().bytes;
            }
        }
    }
    pub fn get(
        &mut self,
        ctx: &egui::Context,
        doc: &Path,
        file: &str,
        edge: u32,
    ) -> Option<&Loaded> {
        let key = format!("{edge}:{file}");
        let file = file.to_owned();
        let doc = doc.to_owned();
        self.load(ctx, key, move |ctx| {
            document::resolve_media(&doc, &file)
                .and_then(|p| media::read_file(&p, 32 * 1024 * 1024))
                .and_then(|bytes| media::decode(ctx, &file, &bytes, edge))
        })
    }
    pub(super) fn clipart(&mut self, ctx: &egui::Context, index: usize) -> Option<&Loaded> {
        let art = &crate::clipart::ITEMS[index];
        self.load(ctx, format!("openclipart:{index}"), move |ctx| {
            media::decode(ctx, art.file, art.bytes, 100)
        })
    }
    fn load(
        &mut self,
        ctx: &egui::Context,
        cache_key: String,
        decode: impl FnOnce(&egui::Context) -> Loaded + Send + 'static,
    ) -> Option<&Loaded> {
        if let Some(e) = self.entries.get_mut(&cache_key) {
            e.used = self.frame;
            return Some(&e.image);
        }
        if self.loading.len() < 2 && !self.loading.contains_key(&cache_key) {
            let (tx, rx) = mpsc::sync_channel(1);
            self.loading.insert(cache_key, rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(decode(&ctx));
                ctx.request_repaint();
            });
        }
        None
    }
}
#[derive(Clone)]
pub(super) enum Asset {
    File(PathBuf),
    Clipart(usize),
}
#[derive(Default, PartialEq, Eq)]
pub(super) enum Collection {
    #[default]
    Clipart,
    Imported,
}
pub(super) fn tile(ui: &mut Ui, response: egui::Response, asset: Asset) {
    response.dnd_set_drag_payload(asset);
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
}
pub(super) fn placement(rect: Rect, pos: Pos2) -> &'static str {
    let delta = pos - rect.center();
    if delta.x.abs() > rect.width() * 0.25 {
        if delta.x < 0. { "left" } else { "right" }
    } else if delta.y > rect.height() * 0.18 {
        "bottom"
    } else {
        "top"
    }
}
#[cfg(test)]
#[test]
fn clipboard_png_preserves_transparency_and_checks_dimensions() {
    let image = egui::ColorImage::from_rgba_unmultiplied([2, 1], &[255, 0, 0, 128, 0, 0, 0, 0]);
    let png = clipboard_png(&image).unwrap();
    let actual = image::load_from_memory(&png).unwrap().to_rgba8();
    assert_eq!(actual.dimensions(), (2, 1));
    assert_eq!(actual.as_raw(), &[255, 0, 0, 128, 0, 0, 0, 0]);
    let too_wide = egui::ColorImage::filled([4097, 1], Color32::TRANSPARENT);
    assert!(clipboard_png(&too_wide).is_err());
}

pub(super) fn clipboard_png(image: &egui::ColorImage) -> Result<Vec<u8>, String> {
    use image::{
        ExtendedColorType, ImageEncoder,
        codecs::png::{CompressionType, FilterType, PngEncoder},
    };
    const MAX_PIXELS: usize = 8 * 1024 * 1024;
    let [width, height] = image.resolution();
    if width == 0
        || height == 0
        || width > 4096
        || height > 4096
        || width.checked_mul(height) != Some(image.pixels().len())
        || image.pixels().len() > MAX_PIXELS
    {
        return Err("Clipboard image exceeds the image limit or is invalid".into());
    }
    let rgba: Vec<_> = image
        .pixels()
        .iter()
        .flat_map(|pixel| pixel.to_srgba_unmultiplied())
        .collect();
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Sub)
        .write_image(&rgba, width as u32, height as u32, ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    if png.len() as u64 > media::MAX_FILE {
        return Err("Clipboard image exceeds the file size limit".into());
    }
    Ok(png)
}

pub(super) fn validate_clipboard_image(bytes: &[u8], ext: &str) -> Result<(), String> {
    if bytes.len() as u64 > media::MAX_FILE {
        return Err("Clipboard image exceeds the file size limit".into());
    }
    let format = image::guess_format(bytes).map_err(|e| e.to_string())?;
    if !matches!(
        (ext, format),
        ("png", image::ImageFormat::Png)
            | ("jpg", image::ImageFormat::Jpeg)
            | ("webp", image::ImageFormat::WebP)
            | ("gif", image::ImageFormat::Gif)
    ) {
        return Err("Unrecognized clipboard image format".into());
    }
    let (w, h) = image::ImageReader::with_format(std::io::Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|e| e.to_string())?;
    if w > 4096 || h > 4096 || u64::from(w) * u64::from(h) > 8 * 1024 * 1024 {
        return Err("Clipboard image exceeds the image limit".into());
    }
    Ok(())
}

impl BigThoughts {
    pub(super) fn paste_image(
        &mut self,
        ctx: &egui::Context,
        image: &egui::ColorImage,
        placement: Option<Placement>,
    ) {
        match clipboard_png(image) {
            Ok(png) => self.paste_image_data(ctx, &png, "png", placement),
            Err(e) => self.notice = Some(e),
        }
    }
    pub(super) fn paste_image_data(
        &mut self,
        ctx: &egui::Context,
        bytes: &[u8],
        ext: &str,
        placement: Option<Placement>,
    ) {
        let file = if ext == "svg" {
            media::clipboard_svg(bytes)
                .and_then(|svg| media::copy_into(&self.work.path, "pasted-image.svg", &svg))
        } else {
            validate_clipboard_image(bytes, ext).and_then(|()| {
                media::copy_into(&self.work.path, &format!("pasted-image.{ext}"), bytes)
            })
        };
        match file {
            Ok(path) if self.writer.is_some() => {
                self.writer.as_mut().unwrap().paste_image(ctx, &path)
            }
            Ok(path)
                if let Some(placement) = placement
                    && (placement.sibling() || !self.selected_cell()) =>
            {
                let mut forest = Document::default();
                forest.insert(0, 0, "");
                forest.topics[0]
                    .fields
                    .insert("graphic".into(), json!(path));
                self.paste_forest(forest, placement);
            }
            Ok(path) => {
                self.commit();
                self.snapshot();
                self.work.doc.topics[self.selected]
                    .fields
                    .insert("graphic".into(), json!(path));
                self.reveal = true;
            }
            Err(e) => self.notice = Some(e),
        }
    }

    pub(super) fn drop_asset(
        &mut self,
        asset: Asset,
        target: Option<usize>,
        pos: Pos2,
        r: Rect,
        placement: &str,
    ) -> Result<(), String> {
        let value = match asset {
            Asset::Clipart(index) => {
                let art = &crate::clipart::ITEMS[index];
                media::copy_into(&self.work.path, art.file, art.bytes)?
            }
            Asset::File(path) => {
                let bytes = media::read_file(&path, media::MAX_FILE)?;
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or("Invalid image name")?;
                media::copy_into(&self.work.path, name, &bytes)?
            }
        };
        self.commit();
        self.link_from = None;
        self.snapshot();
        let i = if let Some(i) = target {
            i
        } else {
            let parent = self.focus;
            let at = self.work.doc.branch_end(parent);
            let depth = self.work.doc.topics[parent].depth + 1;
            let i = self.work.doc.insert(at, depth, "");
            let off = (pos - r.center() - self.view.pan) / self.view.zoom;
            let t = &mut self.work.doc.topics[i];
            t.fields.insert("kind".into(), json!("floating"));
            t.fields.insert("pos".into(), json!([off.x, off.y]));
            self.work.doc.topics[parent].fields.remove("folded");
            self.view.fit = false;
            i
        };
        self.selected = i;
        let fields = &mut self.work.doc.topics[i].fields;
        fields.insert("graphic".into(), json!(value));
        fields.insert("imagePosition".into(), json!(placement));
        Ok(())
    }
    pub(super) fn drops(
        &mut self,
        ctx: &egui::Context,
        p: &egui::Painter,
        layout: &Layout,
        r: Rect,
    ) {
        let asset = egui::DragAndDrop::payload::<Asset>(ctx);
        let (hovered, files, pointer) = ctx.input(|i| {
            (
                !i.raw.hovered_files.is_empty(),
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_owned())
                    .collect::<Vec<_>>(),
                i.pointer.latest_pos(),
            )
        });
        #[cfg(target_os = "linux")]
        let (hovered, files, pointer) = match self.wayland.as_mut().and_then(|w| w.poll(ctx)) {
            Some((pos, paths)) => (true, paths, Some(pos / ctx.zoom_factor())),
            None => (hovered, files, pointer),
        };
        if asset.is_none() && !hovered && files.is_empty() {
            self.drop_pos = None;
            return;
        }
        if let Some(pos) = pointer {
            self.drop_pos = Some(pos);
        }
        let Some(pos) = self.drop_pos.filter(|pos| r.contains(*pos)) else {
            return;
        };
        let hit = layout.nodes.iter().rev().find_map(|n| {
            let rc = self.view.rect(r, n.rect);
            rc.expand(4.).contains(pos).then_some((n.i, rc))
        });
        let mut place = "top";
        let c = self.appearance_color("accent", accent);
        if let Some((_, rc)) = hit {
            place = placement(rc, pos);
            p.rect_stroke(
                rc.expand(4.),
                8.,
                Stroke::new(2., c),
                egui::StrokeKind::Outside,
            );
            let edge = match place {
                "left" => [rc.left_top(), rc.left_bottom()],
                "right" => [rc.right_top(), rc.right_bottom()],
                "bottom" => [rc.left_bottom(), rc.right_bottom()],
                _ => [rc.left_top(), rc.right_top()],
            };
            p.line_segment(edge, Stroke::new(4., c));
        }
        let target = hit.map(|(i, _)| i);
        if let Some(a) = asset {
            let preview = Rect::from_center_size(pos + vec2(16., 16.), Vec2::splat(26.));
            match a.as_ref() {
                Asset::File(file) => {
                    if let Some(t) = self.vectors.get(file) {
                        p.image(t.id(), preview, UV, Color32::WHITE);
                    }
                }
                Asset::Clipart(index) => {
                    if let Some(Ok(g)) = self.graphics.clipart(ctx, *index) {
                        p.image(g.frames[0].tex.id(), preview, UV, Color32::WHITE);
                    }
                }
            }
            if ctx.input(|i| i.pointer.any_released()) {
                egui::DragAndDrop::take_payload::<Asset>(ctx);
                if let Err(e) = self.drop_asset((*a).clone(), target, pos, r, place) {
                    self.notice = Some(e);
                }
            }
        }
        for (i, path) in files.into_iter().enumerate() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            if crate::workspace::drive_url(&path)
                || crate::workspace::native(&path)
                || matches!(
                    ext.as_str(),
                    "md" | "jsonl" | "json" | "zip" | "xmind" | "canvas" | "mm" | "opml" | "itmz"
                )
                || path.is_dir()
            {
                self.action(Action::Open(path), ctx);
                break;
            }
            let result = if matches!(
                ext.as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg"
            ) {
                self.drop_asset(
                    Asset::File(path),
                    if i == 0 { target } else { None },
                    pos + vec2(0., i as f32 * 125. * self.view.zoom),
                    r,
                    place,
                )
            } else {
                if let Some(i) = target {
                    self.select(i);
                }
                self.attach(&path, false)
            };
            if let Err(e) = result {
                self.notice = Some(e);
                break;
            }
        }
    }
}
