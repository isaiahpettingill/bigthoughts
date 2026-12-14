use crate::{
    canvas::{self, Layout},
    document::{self, Document, Result},
    media,
    workspace::Workspace,
};
use base64::Engine;
use serde_json::{Value, json};
use std::{collections::HashMap, fmt::Write as _, io::Write, path::Path};
pub const FORMATS: [(&str, &str); 7] = [
    ("Markdown outline", "md"),
    ("OPML", "opml"),
    ("JSON tree", "json"),
    ("SVG", "svg"),
    ("PNG", "png"),
    ("PDF", "pdf"),
    ("Standalone HTML", "html"),
];
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\n', "&#10;")
}
fn outline(d: &Document, ext: &str) -> Result<String> {
    let notes: HashMap<_, _> = d
        .notes
        .iter()
        .map(|n| (n.id.as_str(), n.body.as_str()))
        .collect();
    let mut s = String::new();
    let mut stack: Vec<Value> = vec![];
    let mut depth = 0;
    if ext == "opml" {
        s.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\"><body>\n");
    }
    for t in &d.topics {
        let note = notes.get(t.id()).copied();
        let indent = "  ".repeat(t.depth.saturating_sub(1));
        let check = match t.checked {
            Some(true) => "[x] ",
            Some(false) => "[ ] ",
            None => "",
        };
        match ext {
            "json" => {
                while stack.len() > t.depth {
                    let item = stack.pop().unwrap();
                    stack.last_mut().unwrap()["children"]
                        .as_array_mut()
                        .unwrap()
                        .push(item);
                }
                stack.push(json!({"id":t.id(),"text":t.title,"notes":note,"checked":t.checked,"fields":t.fields,"children":[]}));
            }
            "opml" => {
                while depth > t.depth {
                    s.push_str("</outline>\n");
                    depth -= 1;
                }
                let _ = write!(s, "<outline text=\"{check}{}\"", esc(&t.title));
                if let Some(n) = note {
                    let _ = write!(s, " _note=\"{}\"", esc(n));
                }
                s.push_str(">\n");
                depth += 1;
            }
            _ => {
                let _ = writeln!(
                    s,
                    "{indent}{} {check}{}",
                    if t.depth == 0 { "#" } else { "-" },
                    t.title
                );
                if let Some(n) = note {
                    for line in n.trim().lines() {
                        let _ = writeln!(s, "{indent}  > {line}");
                    }
                }
            }
        }
    }
    if ext == "json" {
        while stack.len() > 1 {
            let item = stack.pop().unwrap();
            stack.last_mut().unwrap()["children"]
                .as_array_mut()
                .unwrap()
                .push(item);
        }
        let mut tree = stack.pop().unwrap();
        tree["relations"] = json!(d.links);
        return serde_json::to_string_pretty(&tree).map_err(err);
    }
    if ext == "opml" {
        s.push_str(&"</outline>\n".repeat(depth));
        s.push_str("</body></opml>\n");
    }
    Ok(s)
}
fn svg(w: &Workspace) -> Result<String> {
    let d = &w.doc;
    let l = Layout::build(d, 0);
    let bounds = l.bounds.expand(40.);
    let (width, height) = (bounds.width().ceil(), bounds.height().ceil());
    if !width.is_finite() || !height.is_finite() {
        return Err("Invalid map bounds".into());
    }
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{width}" height="{height}" viewBox="{} {} {width} {height}"><rect x="{}" y="{}" width="{width}" height="{height}" fill="{}"/>"#,
        bounds.left(),
        bounds.top(),
        bounds.left(),
        bounds.top(),
        canvas::hex(canvas::background(d, false))
    );
    let mut ids = HashMap::new();
    for n in &l.nodes {
        ids.insert(d.topics[n.i].id(), n.rect);
        if let Some(edge) = canvas::connector(d, &l, n) {
            let color = canvas::hex(if edge.tail {
                canvas::node_fill(d, n, false)
            } else {
                n.color
            });
            let (stroke, fill) = if edge.filled {
                ("none", color.as_str())
            } else {
                (color.as_str(), "none")
            };
            let dash = if edge.dashed { "5 4" } else { "none" };
            let _ = write!(
                s,
                r#"<path d="{}" stroke="{stroke}" stroke-width="{}" fill="{fill}" stroke-dasharray="{dash}"/>"#,
                edge.path.to_svg(),
                edge.width
            );
            if let Some(label) = d.topics[n.i]
                .string("connectorNote")
                .filter(|s| !s.is_empty())
            {
                let _ = write!(
                    s,
                    r##"<text x="{}" y="{}" text-anchor="middle" font-family="sans-serif" font-size="12" fill="#263b33" stroke="{}" stroke-width="4" paint-order="stroke">{}</text>"##,
                    edge.label.x,
                    edge.label.y + 4.,
                    canvas::hex(canvas::background(d, false)),
                    esc(label)
                );
            }
        }
    }
    for r in &d.links {
        if let (Some(a), Some(b)) = (
            r["from"].as_str().and_then(|k| ids.get(k)),
            r["to"].as_str().and_then(|k| ids.get(k)),
        ) {
            let (a, b) = (a.center_bottom(), b.center_top());
            let m = a.lerp(b, 0.5);
            let _ = write!(
                s,
                r##"<path d="M{} {} L{} {}" stroke="#678498" stroke-dasharray="5 4"/><text x="{}" y="{}" font-family="sans-serif" font-size="12">{}</text>"##,
                a.x,
                a.y,
                b.x,
                b.y,
                m.x,
                m.y,
                esc(r["label"].as_str().unwrap_or(""))
            );
        }
    }
    for n in &l.nodes {
        let t = &d.topics[n.i];
        let r = n.rect;
        let k = canvas::shape(d, t, n.parent.is_none());
        let mut body = canvas::content(r, k, 1.);
        let stroke = canvas::hex(n.color);
        let fill = canvas::node_fill(d, n, false);
        if k != "none" {
            let (path, filled) = canvas::outline(k, r, n.parent.is_none());
            let fill = if filled {
                canvas::hex(fill)
            } else {
                "none".into()
            };
            let stroke = if filled && n.parent.is_some() {
                "none"
            } else {
                &stroke
            };
            let _ = write!(
                s,
                r#"<path d="{}" stroke="{stroke}" fill="{fill}"/>"#,
                path.to_svg()
            );
        }
        if let Some(file) = t.string("graphic") {
            let p = document::resolve_media(&w.path, file)?;
            let bytes = media::read_file(&p, 16 * 1024 * 1024)?;
            let mime = match file
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_lowercase()
                .as_str()
            {
                "svg" => {
                    media::svg_check(&bytes)?;
                    "svg+xml"
                }
                "jpg" | "jpeg" => "jpeg",
                "gif" => "gif",
                "webp" => "webp",
                _ => "png",
            };
            if s.len() + bytes.len() * 2 > 64 * 1024 * 1024 {
                return Err("Embedded graphics exceed export limit".into());
            }
            let data = base64::engine::general_purpose::STANDARD.encode(bytes);
            let image = canvas::image_rect(t, &mut body, 1.);
            let _ = write!(
                s,
                r#"<image x="{}" y="{}" width="{}" height="{}" xlink:href="data:image/{mime};base64,{data}"/>"#,
                image.left(),
                image.top(),
                image.width(),
                image.height()
            );
        }
        let (x, y) = (body.center().x, body.center().y);
        let font = canvas::text_size(d, t);
        let label = format!(
            "{}{}",
            match t.checked {
                Some(true) => "[x] ",
                Some(false) => "[ ] ",
                None => "",
            },
            n.preview.as_deref().unwrap_or(&t.title)
        );
        let text_color = canvas::hex(
            canvas::style(d, t, "textColor")
                .and_then(|v| v.as_str())
                .and_then(canvas::parse_color)
                .unwrap_or(eframe::egui::Color32::from_rgb(38, 59, 51)),
        );
        let capacity = (body.width() / (font * 0.56)).max(1.) as usize;
        let lines = label.split('\n').map(|s| s.chars().collect::<Vec<_>>());
        let rows: usize = lines
            .clone()
            .map(|line| line.len().div_ceil(capacity).max(1))
            .sum();
        let mut baseline = y + font * 0.35 - (rows as f32 - 1.) * font * 0.6;
        for line in lines {
            if line.is_empty() {
                baseline += font * 1.2;
            }
            for chunk in line.chunks(capacity) {
                let _ = write!(
                    s,
                    r##"<text x="{x}" y="{baseline}" text-anchor="middle" font-family="sans-serif" font-size="{font}" fill="{text_color}">{}</text>"##,
                    esc(&chunk.iter().collect::<String>())
                );
                baseline += font * 1.2;
            }
        }
    }
    s.push_str("</svg>");
    Ok(s)
}
fn bytes(w: &Workspace, ext: &str) -> Result<Vec<u8>> {
    if matches!(ext, "md" | "opml" | "json") {
        return Ok(outline(&w.doc, ext)?.into_bytes());
    }
    let svg = svg(w)?;
    if ext == "svg" {
        return Ok(svg.into_bytes());
    }
    if ext == "html" {
        let title = esc(&w.doc.topics[0].title);
        let notes = w
            .doc
            .notes
            .iter()
            .map(|n| {
                format!(
                    "<details><summary>{}</summary><pre>{}</pre></details>",
                    esc(&n.title),
                    esc(&n.body)
                )
            })
            .collect::<String>();
        return Ok(format!("<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'><title>{title}</title><style>body{{margin:0;font:16px system-ui}}svg{{width:100%;height:auto}}details{{padding:1rem}}pre{{white-space:pre-wrap}}</style>{svg}{notes}").into_bytes());
    }
    let mut opts = resvg::usvg::Options::default();
    opts.fontdb_mut().load_system_fonts();
    let first = opts
        .fontdb
        .faces()
        .next()
        .and_then(|f| f.families.first())
        .map(|f| f.0.clone());
    if let Some(name) = first {
        let family = ["DejaVu Sans", "Arial", "Liberation Sans"]
            .into_iter()
            .find(|n| {
                opts.fontdb
                    .faces()
                    .any(|f| f.families.iter().any(|p| p.0 == *n))
            })
            .unwrap_or(&name);
        opts.fontdb_mut().set_sans_serif_family(family);
    }
    let tree = resvg::usvg::Tree::from_str(&svg, &opts).map_err(err)?;
    if ext == "pdf" {
        return svg2pdf::to_pdf(&tree, Default::default(), Default::default()).map_err(err);
    }
    let size = tree.size().to_int_size();
    if size.width() as u64 * size.height() as u64 > 32_000_000 {
        return Err("Map is too large for PNG".into());
    }
    let mut pix =
        resvg::tiny_skia::Pixmap::new(size.width(), size.height()).ok_or("Invalid export size")?;
    resvg::render(&tree, Default::default(), &mut pix.as_mut());
    pix.encode_png().map_err(err)
}
pub fn save(w: &Workspace, path: &Path, ext: &str) -> Result<()> {
    if path == w.path {
        return Err("Export must not replace the open project".into());
    }
    let data = bytes(w, ext)?;
    let mut f =
        tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new("."))).map_err(err)?;
    f.write_all(&data).map_err(err)?;
    f.persist(path).map_err(err)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats() {
        let w = Workspace::open(Path::new("docs/examples/estuary.md")).unwrap();
        for (_, ext) in FORMATS {
            let data = bytes(&w, ext).unwrap();
            match ext {
                "svg" | "opml" => {
                    roxmltree::Document::parse(std::str::from_utf8(&data).unwrap()).unwrap();
                }
                "png" => assert!(image::load_from_memory(&data).unwrap().width() > 500),
                "pdf" => assert!(data.starts_with(b"%PDF")),
                "html" => assert!(data.starts_with(b"<!doctype html>")),
                _ => assert!(std::str::from_utf8(&data).unwrap().contains("Estuary")),
            }
        }
    }
}
