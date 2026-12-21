use crate::document::{self, Result};
use eframe::egui::{self, ColorImage, TextureHandle};
use image::{AnimationDecoder, ImageDecoder};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{BufReader, Cursor},
    path::{Path, PathBuf},
    time::Duration,
};

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
pub const MAX_FILE: u64 = 128 * 1024 * 1024;
pub fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut data = Vec::new();
    fs::File::open(path)
        .map_err(err)?
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(err)?;
    if data.len() as u64 > limit {
        return Err("File exceeds size limit".into());
    }
    Ok(data)
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    Audio,
    Video,
}
pub fn playable(path: &str) -> Option<Playback> {
    let ext = path.rsplit_once('.')?.1;
    if ["mp4", "webm"].iter().any(|x| ext.eq_ignore_ascii_case(x)) {
        Some(Playback::Video)
    } else if ["wav", "flac", "ogg", "oga", "opus", "mp3"]
        .iter()
        .any(|x| ext.eq_ignore_ascii_case(x))
    {
        Some(Playback::Audio)
    } else {
        None
    }
}
pub fn player_height(t: &crate::document::Topic) -> f32 {
    match t
        .attachments()
        .filter_map(playable)
        .max_by_key(|p| *p == Playback::Video)
    {
        Some(Playback::Video) => 170.,
        Some(Playback::Audio) => 48.,
        None => 0.,
    }
}
pub fn cache_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        crate::android_data()
    }
    #[cfg(not(target_os = "android"))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .or_else(|| std::env::var_os("APPDATA"))
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
            .unwrap_or_else(std::env::temp_dir)
            .join("bigthoughts")
    }
}
fn safe_name(s: &str) -> String {
    let name: String = s
        .chars()
        .take(90)
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    if name.trim_matches('.').is_empty() {
        "attachment.bin".into()
    } else {
        name.trim_start_matches('.').into()
    }
}
pub fn digest(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub fn copy_into(doc: &Path, original: &str, bytes: &[u8]) -> Result<String> {
    copy_into_folder(doc, None, original, bytes)
}
pub fn copy_into_folder(
    doc: &Path,
    folder: Option<&str>,
    original: &str,
    bytes: &[u8],
) -> Result<String> {
    let mkdir = |path: &Path| -> Result<()> {
        fs::create_dir_all(path).map_err(err)?;
        if fs::symlink_metadata(path)
            .map_err(err)?
            .file_type()
            .is_symlink()
        {
            return Err("Media folder may not be a symlink".into());
        }
        Ok(())
    };
    let mut name = document::media_name(doc);
    let mut dir = doc.parent().unwrap_or(Path::new(".")).join(&name);
    mkdir(&dir)?;
    if let Some(folder) = folder {
        dir.push(folder);
        mkdir(&dir)?;
        name = format!("{name}/{folder}");
    }
    let leaf = format!("{}-{}", &digest(bytes)[..16], safe_name(original));
    write_asset(&dir.join(&leaf), bytes)?;
    Ok(format!("{name}/{leaf}"))
}
pub fn write_asset(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut f) => {
            if let Err(e) = f.write_all(bytes) {
                let _ = fs::remove_file(path);
                Err(err(e))
            } else {
                Ok(())
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if !fs::symlink_metadata(path)
                .map_err(err)?
                .file_type()
                .is_file()
                || read_file(path, MAX_FILE)? != bytes
            {
                return Err("Media destination conflicts with an existing file".into());
            }
            Ok(())
        }
        Err(e) => Err(err(e)),
    }
}
pub fn png_texture(ctx: &egui::Context, name: &str, img: &[u8], w: u32, h: u32) -> TextureHandle {
    ctx.load_texture(
        name,
        ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img),
        egui::TextureOptions::LINEAR,
    )
}
pub(crate) fn svg_check(data: &[u8]) -> Result<()> {
    check_svg_source(data, false).map(|_| ())
}

fn check_svg_source(data: &[u8], flatten_styles: bool) -> Result<roxmltree::Document<'_>> {
    if data.len() > 4 * 1024 * 1024 {
        return Err("SVG is too large".into());
    }
    let src = std::str::from_utf8(data).map_err(err)?;
    let doc = roxmltree::Document::parse(src).map_err(err)?;
    if !doc.root_element().has_tag_name("svg") {
        return Err("Expected an SVG image".into());
    }
    let nodes = doc.descendants().filter(|n| n.is_element());
    for (i, n) in nodes.enumerate() {
        if i >= 12_000 {
            return Err("SVG element limit exceeded".into());
        }
        let tag = n.tag_name().name().to_ascii_lowercase();
        if matches!(
            tag.as_str(),
            "script" | "foreignobject" | "animate" | "animatetransform" | "set" | "image"
        ) || (tag == "style" && !flatten_styles)
        {
            return Err("SVG contains an active or unsupported element".into());
        }
        for a in n.attributes() {
            let v = a.value().to_ascii_lowercase();
            if a.name().starts_with("on")
                || (a.name() == "href" && !v.starts_with('#'))
                || v.split("url(")
                    .skip(1)
                    .any(|v| !v.trim_start_matches(['\'', '"', ' ']).starts_with('#'))
            {
                return Err("SVG external references are not supported".into());
            }
        }
    }
    Ok(doc)
}

// Skip only XML preamble material, not arbitrary prose containing an SVG.
fn svg_root(mut s: &str) -> Option<&str> {
    s = s.trim_start_matches(['\u{feff}', ' ', '\r', '\n', '\t']);
    loop {
        let end = if s.starts_with("<?") {
            "?>"
        } else if s.starts_with("<!--") {
            "-->"
        } else if s.starts_with("<!DOCTYPE svg") {
            ">"
        } else {
            break;
        };
        s = s.split_once(end)?.1.trim_start();
    }
    let tail = s.strip_prefix("<svg")?;
    tail.starts_with([' ', '\t', '\r', '\n', '>', '/'])
        .then_some(s)
}

pub(crate) fn svg_markup(s: &str) -> bool {
    svg_root(s).is_some()
        || s.starts_with("data:image/svg+xml,")
        || s.starts_with("data:image/svg+xml;")
}

pub(crate) fn clipboard_svg(bytes: &[u8]) -> Result<Vec<u8>> {
    use base64::Engine;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("SVG is too large".into());
    }
    let mut text = std::str::from_utf8(bytes)
        .map_err(err)?
        .trim_matches('\0')
        .trim();
    let decoded;
    if let Some(uri) = text.strip_prefix("data:image/svg+xml") {
        let (parameters, payload) = uri.split_once(',').ok_or("Invalid SVG data URL")?;
        let data = percent_encoding::percent_decode_str(payload).collect::<Vec<_>>();
        decoded = if parameters.ends_with(";base64") {
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(err)?
        } else {
            data
        };
        text = std::str::from_utf8(&decoded).map_err(err)?;
    }
    let source = svg_root(text).ok_or("Expected an SVG image")?;
    let doc = check_svg_source(source.as_bytes(), true)?;
    let namespaced;
    let source = if doc.root_element().tag_name().namespace().is_none() {
        namespaced = source.replacen("<svg", r#"<svg xmlns="http://www.w3.org/2000/svg""#, 1);
        &namespaced
    } else {
        source
    };
    // Freeze CSS and glyphs as portable vectors before storing the image.
    Ok(crate::drawing::static_svg(source)?.svg.as_bytes().to_vec())
}

#[test]
fn svg_labels_survive_paste_and_preview_without_system_fonts() {
    let xml = r#"<?xml version="1.0"?>
        <!-- diagram -->
        <!DOCTYPE svg>
        <svg viewBox="0 0 160 40"><style>.label {fill: red; font-family: Arial, sans-serif}</style>
        <text class="label" x="5" y="25">Token <tspan>A</tspan></text></svg>"#;
    assert!(svg_markup(xml));
    assert!(!svg_markup("Example: <svg></svg>"));
    let bytes = clipboard_svg(xml.as_bytes()).unwrap();
    svg_check(&bytes).unwrap();
    let tree = resvg::usvg::Tree::from_data(&bytes, &Default::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(160, 40).unwrap();
    resvg::render(&tree, Default::default(), &mut pixmap.as_mut());
    assert!(
        pixmap
            .pixels()
            .iter()
            .filter(|p| p.red() > 0 && p.green() == 0)
            .count()
            > 50
    );
    let old = r#"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="40"><text y="25">Hello</text></svg>"#;
    let tree = resvg::usvg::Tree::from_str(old, &crate::drawing::svg_options()).unwrap();
    assert!(!tree.root().children().is_empty());
    assert!(clipboard_svg(b"<svg><script/></svg>").is_err());
    assert!(clipboard_svg(b"<svg><use href='file:///outside'/></svg>").is_err());
}

pub fn svg_texture(
    ctx: &egui::Context,
    name: &str,
    bytes: &[u8],
    limit: u32,
) -> Result<TextureHandle> {
    svg_check(bytes)?;
    let tree = resvg::usvg::Tree::from_data(bytes, &crate::drawing::svg_options()).map_err(err)?;
    let size = tree.size();
    let scale = limit as f32 / size.width().max(size.height());
    let w = (size.width() * scale).ceil().clamp(1., limit as f32) as u32;
    let h = (size.height() * scale).ceil().clamp(1., limit as f32) as u32;
    let mut pm = resvg::tiny_skia::Pixmap::new(w, h).ok_or("Invalid SVG size")?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pm.as_mut(),
    );
    Ok(ctx.load_texture(
        name,
        ColorImage::from_rgba_premultiplied([w as usize, h as usize], pm.data()),
        egui::TextureOptions::LINEAR,
    ))
}
pub fn import_svg(path: &Path) -> Result<PathBuf> {
    let b = read_file(path, 4 * 1024 * 1024)?;
    svg_check(&b)?;
    let dir = cache_dir().join("vectors");
    fs::create_dir_all(&dir).map_err(err)?;
    let hash = digest(&b);
    if let Some(existing) = vectors().into_iter().find(|x| {
        x.0.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .starts_with(&hash[..16])
    }) {
        return Ok(existing.0);
    }
    let name = path
        .file_stem()
        .and_then(|x| x.to_str())
        .unwrap_or("graphic");
    let dest = dir.join(format!("{}-{}.svg", &hash[..16], safe_name(name)));
    write_asset(&dest, &b)?;
    Ok(dest)
}
pub fn vectors() -> Vec<(PathBuf, String)> {
    let mut out = fs::read_dir(cache_dir().join("vectors"))
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let p = e.ok()?.path();
            if p.extension()?.to_str()? != "svg" {
                return None;
            }
            let name = p.file_stem()?.to_str()?.split_once('-')?.1.to_owned();
            Some((p, name))
        })
        .collect::<Vec<_>>();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}
pub struct Icons {
    data: Value,
    cache: HashMap<(String, egui::Color32), TextureHandle>,
}
impl Icons {
    pub fn new() -> Self {
        Self {
            data: serde_json::from_str(include_str!("../assets/lucide.json")).unwrap(),
            cache: HashMap::new(),
        }
    }
    pub fn texture(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        color: egui::Color32,
    ) -> Option<TextureHandle> {
        let key = (name.to_owned(), color);
        if let Some(t) = self.cache.get(&key) {
            return Some(t.clone());
        }
        let mut svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"#{:02x}{:02x}{:02x}\" stroke-width=\"1.75\" stroke-linecap=\"round\" stroke-linejoin=\"round\">",
            color.r(),
            color.g(),
            color.b()
        );
        for row in self.data.get(name)?.as_array()? {
            svg.push('<');
            svg.push_str(row[0].as_str()?);
            for (k, v) in row[1].as_object()? {
                svg.push_str(&format!(" {k}=\"{}\"", v.as_str()?));
            }
            svg.push_str("/>");
        }
        svg.push_str("</svg>");
        let tex = svg_texture(ctx, name, svg.as_bytes(), 64).ok()?;
        if self.cache.len() >= 768 {
            self.cache.clear();
        }
        self.cache.insert(key, tex.clone());
        Some(tex)
    }
}
pub struct Frame {
    pub tex: TextureHandle,
    pub delay: Duration,
}
pub struct Graphic {
    pub frames: Vec<Frame>,
    pub loops: Option<u32>,
}
pub fn decode(ctx: &egui::Context, name: &str, bytes: &[u8], edge: u32) -> Result<Graphic> {
    let texture = |image: image::RgbaImage| {
        let im = if image.width().max(image.height()) > edge {
            image::DynamicImage::ImageRgba8(image)
                .thumbnail(edge, edge)
                .into_rgba8()
        } else {
            image
        };
        png_texture(ctx, name, im.as_raw(), im.width(), im.height())
    };
    if name.to_ascii_lowercase().ends_with(".svg") {
        return Ok(Graphic {
            frames: vec![Frame {
                tex: svg_texture(ctx, name, bytes, edge)?,
                delay: Duration::ZERO,
            }],
            loops: Some(1),
        });
    }
    let fmt = image::guess_format(bytes).map_err(err)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(32 * 1024 * 1024);
    if fmt == image::ImageFormat::Gif {
        let mut d =
            image::codecs::gif::GifDecoder::new(BufReader::new(Cursor::new(bytes))).map_err(err)?;
        d.set_limits(limits).map_err(err)?;
        let (w, h) = d.dimensions();
        if (w as u64) * (h as u64) > 3_000_000 {
            return Err("GIF canvas exceeds pixel limit".into());
        }
        let loops = match d.loop_count() {
            image::metadata::LoopCount::Infinite => None,
            image::metadata::LoopCount::Finite(n) => Some(n.get()),
        };
        let mut frames = Vec::new();
        let max = (32_000_000 / ((w as u64) * (h as u64) * 4).max(1)).clamp(1, 180);
        for (i, frame) in d.into_frames().enumerate() {
            if i as u64 >= max {
                frames.truncate(1);
                return Ok(Graphic {
                    frames,
                    loops: Some(1),
                });
            }
            let frame = frame.map_err(err)?;
            let (a, b) = frame.delay().numer_denom_ms();
            let delay =
                Duration::from_secs_f64((a as f64 / b.max(1) as f64 / 1000.).clamp(0.02, 60.));
            let buf = frame.into_buffer();
            frames.push(Frame {
                tex: texture(buf),
                delay,
            });
        }
        if frames.is_empty() {
            return Err("GIF contains no frames".into());
        }
        Ok(Graphic { frames, loops })
    } else {
        let mut r = image::ImageReader::with_format(Cursor::new(bytes), fmt);
        r.limits(limits);
        let im = r.decode().map_err(err)?.into_rgba8();
        let tex = texture(im);
        Ok(Graphic {
            frames: vec![Frame {
                tex,
                delay: Duration::ZERO,
            }],
            loops: Some(1),
        })
    }
}
