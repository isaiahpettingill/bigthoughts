use crate::{
    canvas::{self, Layout},
    document::{self, Document, Result},
    media,
    workspace::Workspace,
};
use base64::Engine;
use serde_json::{Value, json};
use std::{collections::HashMap, fmt::Write as _, io::Write, path::Path};
mod latex;
mod portable;
mod typst;
pub const FORMATS: [(&str, &str); 11] = [
    ("Typst", "typ"),
    ("LaTeX", "tex"),
    ("BigThoughts map", "bts"),
    ("iThoughts (partial)", "itmz"),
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
fn diagram_image(out: &mut String, drawing: &crate::drawing::Drawing, bounds: eframe::egui::Rect) {
    let size = crate::drawing::fit(drawing.size.into(), bounds.size());
    let (w, h) = (size.x, size.y);
    let (x, y) = (bounds.center().x - w / 2., bounds.center().y - h / 2.);
    let image = base64::engine::general_purpose::STANDARD.encode(drawing.svg.as_bytes());
    let _ = write!(
        out,
        r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="white"/><image x="{x}" y="{y}" width="{w}" height="{h}" xlink:href="data:image/svg+xml;base64,{image}"/>"#
    );
}
fn html_note(source: &str) -> String {
    let mut out = String::new();
    let mut cursor = 0;
    for (range, kind, code) in crate::drawing::fenced(source).into_iter().take(32) {
        if let Ok(drawing) = crate::drawing::render_cached(kind, &code) {
            if range.start > cursor {
                let _ = write!(out, "<pre>{}</pre>", esc(&source[cursor..range.start]));
            }
            let b64 = base64::engine::general_purpose::STANDARD.encode(drawing.svg.as_bytes());
            let width = drawing.size[0].min(640.);
            let _ = write!(
                out,
                r#"<img alt="Drawing" width="{width}" style="max-width:100%;height:auto;background:white" src="data:image/svg+xml;base64,{b64}">"#
            );
            cursor = range.end;
        }
    }
    if cursor < source.len() {
        let _ = write!(out, "<pre>{}</pre>", esc(&source[cursor..]));
    }
    out
}
fn svg(
    w: &Workspace,
    embedded: Option<&crate::map_font::Embedded>,
    topic_family: &str,
    web: bool,
) -> Result<String> {
    // Static exports have no scroll viewport. Include every cell using the
    // collection's map projection rather than exporting only the title.
    let mut projected;
    let d = if w.doc.topics.iter().any(|t| t.embedded()) {
        projected = w.doc.clone();
        for topic in &mut projected.topics {
            if topic.embedded() {
                topic.fields.remove("collection");
            }
        }
        &projected
    } else {
        &w.doc
    };
    let face = embedded.map(|f| &f.face);
    let metrics = face.and_then(|f| f.metrics());
    let drawings = std::cell::RefCell::new(HashMap::new());
    let resolve = |kind: crate::drawing::Kind, source: &str| -> Option<crate::drawing::Drawing> {
        let key = (kind, media::digest(source.as_bytes()));
        let mut cache = drawings.borrow_mut();
        if !cache.contains_key(&key) && cache.len() >= 128 {
            return None;
        }
        cache
            .entry(key)
            .or_insert_with(|| crate::drawing::render_cached(kind, source).ok())
            .clone()
    };
    let measure = |kind, source: &str| resolve(kind, source).map(|drawing| drawing.size.into());
    let l = Layout::with_measurements(d, 0, None, None, face, None, Some(&measure));
    let topic_family = esc(topic_family);
    let dark = canvas::dark_appearance(d, false);
    let bg = canvas::hex(canvas::background(d, dark));
    let ink = canvas::themed_color(d, "ink").unwrap_or(eframe::egui::Color32::from_rgb(38, 59, 51));
    let label_ink = canvas::hex(ink);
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
        bg
    );
    if web && let Some(font) = embedded {
        let data = base64::engine::general_purpose::STANDARD.encode(&font.woff2);
        let _ = write!(
            s,
            "<style>@font-face{{font-family:BigThoughtsMap;src:url(data:font/woff2;base64,{data}) format('woff2')}}</style>"
        );
        if let Some(text) = d
            .style
            .get(crate::map_font::KEY)
            .and_then(|v| v["license"].as_str())
            .and_then(|p| document::resolve_media(&w.path, p).ok())
            .and_then(|p| media::read_file(&p, 64 * 1024).ok())
            .and_then(|text| String::from_utf8(text).ok())
        {
            let _ = write!(s, "<desc>{}</desc>", esc(&text));
        }
    }
    for n in &l.nodes {
        let t = &d.topics[n.i];
        if t.graph_open() {
            let (path, _) = canvas::outline("rounded", n.rect, false);
            let color = canvas::hex(n.color);
            let _ = write!(
                s,
                r#"<path d="{}" stroke="{color}" stroke-width="1.6" stroke-dasharray="7 5" fill="{color}" fill-opacity="0.085"/><text x="{}" y="{}" font-family="sans-serif" font-size="16" fill="{label_ink}">{}</text>"#,
                path.to_svg(),
                n.rect.left() + 16.,
                n.rect.top() + 29.,
                esc(&t.title)
            );
        }
    }
    for a in &l.decorations {
        let _ = write!(
            s,
            r#"<path d="{}" stroke="{}" stroke-dasharray="{}" fill="none" stroke-width="1.8"/>"#,
            a.path.to_svg(),
            canvas::hex(a.color),
            if a.dashed { "6 4" } else { "none" }
        );
    }
    for n in &l.nodes {
        if let Some(edge) = canvas::connector(d, &l, n) {
            let color = canvas::hex(if edge.tail {
                canvas::node_fill(d, n, dark)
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
                    r#"<text x="{}" y="{}" text-anchor="middle" font-family="sans-serif" font-size="12" fill="{label_ink}" stroke="{bg}" stroke-width="4" paint-order="stroke">{}</text>"#,
                    edge.label.x,
                    edge.label.y + 4.,
                    esc(label)
                );
            }
        }
    }
    for link in &l.relations {
        let color = canvas::hex(link.color);
        let _ = write!(
            s,
            r#"<path d="{}" fill="none" stroke="{color}" stroke-width="{}" stroke-dasharray="{}"/>"#,
            link.path.to_svg(),
            link.width,
            if link.dashed { "5 4" } else { "none" }
        );
        if !link.markers.elements().is_empty() {
            let _ = write!(s, r#"<path d="{}" fill="{color}"/>"#, link.markers.to_svg());
        }
        let _ = write!(
            s,
            r#"<text x="{}" y="{}" font-family="sans-serif" font-size="12" text-anchor="middle" fill="{label_ink}">{}</text>"#,
            link.mid.x,
            link.mid.y - 3.,
            esc(d.links[link.index]["label"].as_str().unwrap_or_default())
        );
    }
    for n in &l.nodes {
        let t = &d.topics[n.i];
        if t.graph_open() {
            continue;
        }
        let r = n.rect;
        let k = canvas::shape(d, t);
        let mut body = canvas::content(r, k, 1.);
        let stroke = canvas::hex(n.color);
        let fill = canvas::node_fill(d, n, dark);
        if k != "none" {
            let (path, filled) = canvas::outline(k, r, n.parent.is_none());
            let filled = filled
                && (!d
                    .style
                    .get("canvas")
                    .is_some_and(|v| v["wireframe"] == true)
                    || t.string("kind") == Some("callout"));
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
            let crop = t.string("crop");
            let mut mask = String::new();
            if matches!(crop, Some("oval" | "circle")) {
                let _ = write!(
                    s,
                    r#"<defs><clipPath id="crop{}"><ellipse cx="{}" cy="{}" rx="{}" ry="{}"/></clipPath></defs>"#,
                    n.i,
                    image.center().x,
                    image.center().y,
                    image.width() / 2.,
                    image.height() / 2.
                );
                mask = format!("clip-path=\"url(#crop{})\" ", n.i);
            }
            let aspect = if matches!(crop, Some("oval" | "circle" | "square")) {
                "slice"
            } else {
                "meet"
            };
            let _ = write!(
                s,
                r#"<image {mask}preserveAspectRatio="xMidYMid {aspect}" x="{}" y="{}" width="{}" height="{}" xlink:href="data:image/{mime};base64,{data}"/>"#,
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
                .unwrap_or(ink),
        );
        let mono = canvas::style(d, t, "family").is_some_and(|v| v == "mono");
        let family = if mono {
            "monospace"
        } else {
            topic_family.as_str()
        };
        let paint_runs = |s: &mut String,
                          lines: &crate::formula::LineBox,
                          center: eframe::egui::Pos2,
                          font: f32,
                          bold: bool| {
            for run in &lines.runs {
                let pos = center + run.offset;
                let color = run
                    .style
                    .color
                    .map(canvas::hex)
                    .unwrap_or_else(|| text_color.clone());
                if let Some(inline) = run.math
                    && let Some(drawing) = crate::formula::formula(&run.raw, inline)
                {
                    let tinted = drawing
                        .svg
                        .replace("#ffffff", &color)
                        .replace("#FFFFFF", &color);
                    let image = base64::engine::general_purpose::STANDARD.encode(tinted.as_bytes());
                    let _ = write!(
                        s,
                        r#"<image x="{}" y="{}" width="{}" height="{}" xlink:href="data:image/svg+xml;base64,{image}"/>"#,
                        pos.x - run.size.x / 2.,
                        pos.y - run.size.y / 2.,
                        run.size.x,
                        run.size.y
                    );
                } else {
                    let _ = write!(
                        s,
                        r#"<text xml:space="preserve" x="{}" y="{}" text-anchor="start" font-family="{family}" font-size="{font}" fill="{color}" font-weight="{}" font-style="{}">{}</text>"#,
                        pos.x - run.size.x / 2.,
                        pos.y + font * 0.33,
                        if bold || run.style.bold {
                            "bold"
                        } else {
                            "normal"
                        },
                        if run.style.italic { "italic" } else { "normal" },
                        esc(&run.raw)
                    );
                }
            }
        };
        if n.rich_title
            && let Some(rich) = crate::topic_markdown::parse(&t.title)
            && (rich.has_math() || rich.has_drawing() || crate::markup::has(&t.title))
        {
            use crate::topic_markdown::{Block, Rich};
            let body = n.drawing_width.map_or(body, |width| {
                eframe::egui::Rect::from_center_size(
                    body.center(),
                    eframe::egui::vec2(width.min(body.width()), body.height()),
                )
            });
            let mut top = (body.center().y
                - rich.height(body.width(), font, metrics.as_ref(), Some(&measure)) / 2.)
                .max(body.top());
            for part in rich.0 {
                match part {
                    Block::Drawing(kind, source) => {
                        let drawing = resolve(kind, &source);
                        let size = Rich::drawing_size(
                            body.width(),
                            font,
                            1.,
                            drawing.as_ref().map(|d| d.size.into()),
                        );
                        let rect = eframe::egui::Rect::from_min_size(
                            eframe::egui::pos2(body.center().x - size.x / 2., top),
                            size,
                        );
                        if let Some(drawing) = drawing {
                            diagram_image(&mut s, &drawing, rect);
                        } else {
                            let _ = write!(
                                s,
                                r#"<text x="{}" y="{}" font-size="{font}" fill="{text_color}">{}</text>"#,
                                body.left(),
                                top + font,
                                esc(source.lines().next().unwrap_or(""))
                            );
                        }
                        top += size.y + font * 0.25;
                    }
                    Block::Line(line) => {
                        let size = font * line.scale();
                        let x = body.left() + line.inset(font);
                        use crate::topic_markdown::Marker;
                        let cx = x - 0.7 * font;
                        let cy = top + 0.62 * size;
                        match line.marker {
                            Some(Marker::Bullet) => {
                                let _ = write!(
                                    s,
                                    r#"<circle cx="{cx}" cy="{cy}" r="{}" fill="{text_color}"/>"#,
                                    size * 0.14
                                );
                            }
                            Some(Marker::Quote) => {
                                let _ = write!(
                                    s,
                                    r#"<path d="M{cx} {top}v{size}" stroke="{text_color}"/>"#
                                );
                            }
                            Some(Marker::Number(n)) => {
                                let _ = write!(
                                    s,
                                    r#"<text x="{}" y="{}" text-anchor="end" font-family="{family}" font-size="{size}" fill="{text_color}">{n}.</text>"#,
                                    x - 0.35 * font,
                                    top + size
                                );
                            }
                            Some(Marker::Task { checked, .. }) => {
                                let tick = if checked { "M-3 0 L-1 2 L3 -2" } else { "" };
                                let _ = write!(
                                    s,
                                    r#"<path transform="translate({cx} {cy}) scale({})" d="M-5 -5h10v10h-10z {tick}" stroke="{text_color}" fill="none"/>"#,
                                    size * 0.082
                                );
                            }
                            None => {}
                        }
                        if line.spans.iter().any(|span| span.math.is_some())
                            && let Some(lines) = crate::formula::typeset_shaped(
                                line.spans.iter().cloned(),
                                size,
                                (body.right() - x).max(20.),
                                metrics.as_ref(),
                                None,
                                eframe::egui::Align::LEFT,
                            )
                        {
                            paint_runs(
                                &mut s,
                                &lines,
                                eframe::egui::pos2(x + lines.size.x / 2., top + lines.size.y / 2.),
                                size,
                                line.heading != 0,
                            );
                            top += lines.size.y + font * 0.25;
                            continue;
                        }
                        let _ = write!(
                            s,
                            r#"<text xml:space="preserve" x="{x}" y="{}" font-family="{family}" font-size="{size}" fill="{text_color}">"#,
                            top + size
                        );
                        let mut height = size;
                        for span in line.spans {
                            let color = span
                                .style
                                .color
                                .map(canvas::hex)
                                .unwrap_or_else(|| text_color.clone());
                            let size = span.style.size.map(f32::from).unwrap_or(size);
                            height = height.max(size);
                            let (size, shift) = match span.style.script {
                                -1 => (size * 0.72, "sub"),
                                1 => (size * 0.72, "super"),
                                _ => (size, "baseline"),
                            };
                            let weight = if span.style.bold || line.heading != 0 {
                                "bold"
                            } else {
                                "normal"
                            };
                            let font_style = if span.style.italic {
                                "italic"
                            } else {
                                "normal"
                            };
                            let _ = write!(
                                s,
                                r#"<tspan fill="{color}" font-size="{size}" baseline-shift="{shift}" font-weight="{weight}" font-style="{font_style}">{}</tspan>"#,
                                esc(&span.text)
                            );
                        }
                        s.push_str("</text>");
                        top += height * 1.35 + font * 0.25;
                    }
                    Block::Table(table) => {
                        use pulldown_cmark::Alignment;
                        let column = body.width() / table.align.len().max(1) as f32;
                        let pad = (font * 0.35).min(column * 0.12);
                        let width = (column - 2. * pad).max(1.);
                        for (index, row) in table.rows.into_iter().enumerate() {
                            let cells: Vec<_> = row
                                .into_iter()
                                .zip(&table.align)
                                .map(|(cell, align)| {
                                    use eframe::egui::Align;
                                    crate::formula::typeset_shaped(
                                        cell,
                                        font,
                                        width,
                                        metrics.as_ref(),
                                        None,
                                        match align {
                                            Alignment::Right => Align::RIGHT,
                                            Alignment::Center => Align::Center,
                                            _ => Align::LEFT,
                                        },
                                    )
                                })
                                .collect();
                            let height = cells
                                .iter()
                                .flatten()
                                .map(|cell| cell.size.y)
                                .fold(1.15 * font, f32::max)
                                + 2. * pad;
                            for (i, (align, cell)) in table.align.iter().zip(cells).enumerate() {
                                let left = body.left() + i as f32 * column;
                                let _ = write!(
                                    s,
                                    r#"<rect x="{left}" y="{top}" width="{column}" height="{height}" stroke="{text_color}" stroke-opacity="0.4" fill="none"/>"#
                                );
                                if let Some(lines) = cell {
                                    let extra = width - lines.size.x;
                                    let offset = match align {
                                        Alignment::Right => extra,
                                        Alignment::Center => extra / 2.,
                                        _ => 0.,
                                    };
                                    paint_runs(
                                        &mut s,
                                        &lines,
                                        eframe::egui::pos2(
                                            left + pad + offset + lines.size.x / 2.,
                                            top + pad + lines.size.y / 2.,
                                        ),
                                        font,
                                        index == 0,
                                    );
                                }
                            }
                            top += height;
                        }
                        top += font * 0.25;
                    }
                }
            }
            continue;
        }
        if let Some(lines) = &n.formula {
            paint_runs(&mut s, lines, body.center(), font, false);
            continue;
        }
        let (anchor, x) = match canvas::style(d, t, "align").and_then(Value::as_str) {
            Some("left") => ("start", body.left()),
            Some("right") => ("end", body.right()),
            _ => ("middle", x),
        };
        let enabled = |k| canvas::style(d, t, k).is_some_and(|v| v == true);
        let weight = if enabled("bold") { "bold" } else { "normal" };
        let italic = if enabled("italic") {
            "italic"
        } else {
            "normal"
        };
        let metrics = metrics.as_ref().filter(|_| !mono);
        let mut lines = Vec::new();
        for line in label.split('\n') {
            let mut start = 0;
            let mut width = 0.;
            for (i, ch) in line.char_indices() {
                let advance = font * metrics.map_or(0.56, |m| m.advance(ch));
                if i > start && width + advance > body.width() {
                    lines.push(&line[start..i]);
                    start = i;
                    width = 0.;
                }
                width += advance;
            }
            lines.push(&line[start..]);
        }
        let line_height = font * metrics.map_or(1.2, |m| m.line_height());
        let mut baseline = y + font * 0.35 - (lines.len() as f32 - 1.) * line_height / 2.;
        for line in lines {
            let _ = write!(
                s,
                r##"<text x="{x}" y="{baseline}" text-anchor="{anchor}" font-family="{family}" font-weight="{weight}" font-style="{italic}" font-size="{font}" fill="{text_color}">{}</text>"##,
                esc(line)
            );
            baseline += line_height;
        }
    }
    s.push_str("</svg>");
    Ok(s)
}
fn bytes(w: &Workspace, ext: &str) -> Result<Vec<u8>> {
    let _scope = crate::preamble::enter(crate::preamble::settings(w));
    if ext == "typ" {
        return Ok(typst::document(&w.doc).into_bytes());
    }
    if ext == "tex" {
        return Ok(latex::document(&w.doc).into_bytes());
    }
    if ext == "itmz" {
        return portable::itmz(w);
    }
    if ext == "bts" {
        let dir = crate::project::scratch().map_err(err)?;
        let out = dir.path().join("map.bts");
        w.copy_as(&out)?;
        return std::fs::read(out).map_err(err);
    }
    if matches!(ext, "md" | "opml" | "json") {
        return Ok(outline(&w.doc, ext)?.into_bytes());
    }
    let font = crate::map_font::Embedded::for_map(w);
    if matches!(ext, "svg" | "html") {
        let family = if font.is_some() {
            "BigThoughtsMap, sans-serif"
        } else {
            "sans-serif"
        };
        let svg = svg(w, font.as_ref(), family, true)?;
        if ext == "svg" {
            return Ok(svg.into_bytes());
        }
        let title = esc(&w.doc.topics[0].title);
        let notes = w
            .doc
            .notes
            .iter()
            .map(|n| {
                format!(
                    "<details><summary>{}</summary>{}</details>",
                    esc(&n.title),
                    html_note(&n.body)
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
    let mut family = "sans-serif".to_owned();
    if let Some(font) = &font {
        let db = opts.fontdb_mut();
        let ids = db.load_font_source(resvg::usvg::fontdb::Source::Binary(font.face.data.clone()));
        if let Some(name) = ids
            .first()
            .and_then(|id| db.face(*id))
            .and_then(|f| f.families.first())
        {
            family = format!("{}, sans-serif", name.0);
        }
    }
    let svg = svg(w, font.as_ref(), &family, false)?;
    let tree = resvg::usvg::Tree::from_str(&svg, &opts).map_err(err)?;
    if ext == "pdf" {
        let options = svg2pdf::ConversionOptions {
            embed_text: font.as_ref().is_none_or(|f| f.face.can_subset()),
            ..Default::default()
        };
        return svg2pdf::to_pdf(&tree, options, Default::default()).map_err(err);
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
#[cfg(not(target_os = "android"))]
pub(crate) fn print_image(w: &Workspace) -> Result<Vec<u8>> {
    // Print the active page, even when the workbook holds additional maps.
    bytes(w, "png")
}

pub fn save(w: &Workspace, path: &Path, ext: &str, root: Option<&[usize]>) -> Result<()> {
    if path == w.path
        || path == w.destination()
        || path
            .canonicalize()
            .is_ok_and(|p| w.destination().canonicalize().is_ok_and(|d| d == p))
    {
        return Err("Export must not replace the open project".into());
    }
    let data = match root {
        Some(topic) => bytes(&portable::branch(w, topic, ext)?, ext)?,
        None => bytes(w, ext)?,
    };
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
    fn multiple_export_roots_include_only_their_descendants_and_shared_links() {
        let mut doc = Document::new();
        for (depth, name) in [
            (1, "A"),
            (2, "Child"),
            (1, "Outside"),
            (2, "B"),
            (2, "Excluded"),
        ] {
            doc.insert(doc.topics.len(), depth, name);
        }
        for to in [3, 4] {
            doc.links.push(
                json!({"id":format!("r{to}"),"from":doc.topics[1].id(),"to":doc.topics[to].id()}),
            );
        }
        let w = Workspace::fresh(doc).unwrap();
        let selection = portable::branch(&w, &[1, 4], "bts").unwrap();
        assert_eq!(
            selection.doc.topics[1..]
                .iter()
                .map(|t| (t.title.as_str(), t.depth))
                .collect::<Vec<_>>(),
            [("A", 1), ("Child", 2), ("B", 1)]
        );
        assert_eq!(selection.doc.links, [w.doc.links[1].clone()]);
    }

    #[test]
    fn drawing_and_markup_exports_preserve_visual_content() {
        let mut work = Workspace::fresh(Document::new()).unwrap();
        let root = work.doc.topics[0].id().to_owned();
        work.doc.insert(
            1,
            1,
            "```pikchr\nbox \"Map drawing\"; arrow; box \"Done\"\n```",
        );
        work.doc.insert(
            2,
            1,
            r#"<color "red"><size 48>H<sub>2</sub>O</size></color>"#,
        );
        work.doc.notes.push(document::Note {
            id: root,
            title: String::new(),
            body: "Before\n\n```mermaid\nflowchart LR\n A --> B\n```\n\nAfter".into(),
        });
        let svg = String::from_utf8(bytes(&work, "svg").unwrap()).unwrap();
        assert!(svg.contains("data:image/svg+xml;base64,"));
        assert!(
            svg.contains("fill=\"#FF0000\"")
                && svg.contains("font-size=\"48\"")
                && svg.contains("baseline-shift=\"sub\"")
        );
        let html = String::from_utf8(bytes(&work, "html").unwrap()).unwrap();
        assert!(
            html.contains("<img alt=\"Drawing\"")
                && html.contains("Before")
                && html.contains("After")
        );
    }
    #[test]
    fn math_exports_cover_both_languages_and_render_display_equations() {
        let mut w = Workspace::fresh(Document::new()).unwrap();
        w.doc.topics[0].title = "%% alpha^2 %%".into();
        w.doc.insert(
            1,
            1,
            r"\begin{align*} x &= \frac{1}{2} \\ y &= \sqrt{3} \end{align*}",
        );
        let svg = String::from_utf8(bytes(&w, "svg").unwrap()).unwrap();
        assert_eq!(svg.matches("data:image/svg+xml;base64,").count(), 2);
        assert!(!svg.contains(r"\begin{align*}"));
        let tex = String::from_utf8(bytes(&w, "tex").unwrap()).unwrap();
        assert!(
            tex.contains(r"\(\alpha^2\)") && tex.contains(r"\notag"),
            "{tex}"
        );
        let typ = String::from_utf8(bytes(&w, "typ").unwrap()).unwrap();
        assert!(
            typ.contains("$alpha^2$")
                && typ.contains("sqrt(3)")
                && !typ.contains(r"\begin{align*}"),
            "{typ}"
        );
    }
    #[test]
    fn exports_use_the_embedded_map_font() {
        let mut w = Workspace::fresh(Document::new()).unwrap();
        w.doc.insert(1, 1, "Embedded Font");
        let plain = bytes(&w, "png").unwrap();
        let font = crate::map_font::Import::preset(&crate::map_font::PRESETS[7]).unwrap();
        w.doc
            .style
            .insert(crate::map_font::KEY.into(), font.store(&w.path).unwrap());
        for ext in ["svg", "html"] {
            let text = String::from_utf8(bytes(&w, ext).unwrap()).unwrap();
            assert!(text.contains("data:font/woff2;base64,d09GMg"));
            assert!(text.contains("font-family=\"BigThoughtsMap, sans-serif\""));
        }
        assert_ne!(bytes(&w, "png").unwrap(), plain);
        assert!(bytes(&w, "pdf").unwrap().starts_with(b"%PDF"));
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("branch.bts");
        save(&w, &dest, "bts", Some(&[1])).unwrap();
        let branch = Workspace::open(&dest).unwrap();
        assert_eq!(
            crate::map_font::Embedded::for_map(&branch).unwrap().woff2,
            font.embedded.woff2
        );
    }

    #[test]
    fn branch_is_independent_and_private() {
        let mut d = Document::new();
        for (depth, title) in [(1, "Fish\n& chips"), (2, "Lake"), (1, "Private")] {
            d.insert(d.topics.len(), depth, title);
        }
        for (i, file) in [(1, "a"), (3, "secret")] {
            d.attach(i, format!("map.media/{file}.txt"));
            d.notes.push(crate::document::Note {
                id: d.topics[i].id().into(),
                title: d.topics[i].title.clone(),
                body: format!("note {file}"),
            });
        }
        d.topics[1].fields.insert("folded".into(), true.into());
        for i in [2, 3] {
            d.links
                .push(json!({"id":format!("r{i}"),"from":d.topics[1].id(),"to":d.topics[i].id()}));
        }
        let w = Workspace::fresh(d).unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(w.path.parent().unwrap().join("map.media")).unwrap();
        for file in ["a", "secret"] {
            media::write_asset(
                &w.path
                    .parent()
                    .unwrap()
                    .join(format!("map.media/{file}.txt")),
                file.as_bytes(),
            )
            .unwrap();
        }
        for (_, ext) in FORMATS {
            let out = dir.path().join(format!("test.{ext}"));
            save(&w, &out, ext, Some(&[1])).unwrap();
            if matches!(ext, "bts" | "itmz") {
                let b = Workspace::open(&out).unwrap();
                assert_eq!(b.doc.topics.len(), 2);
                assert_eq!(b.doc.topics[0].title, "Fish\n& chips");
                assert_eq!(b.doc.links.len(), 1);
                assert_eq!(b.doc.notes.len(), 1);
                assert_eq!(
                    std::fs::read_dir(b.path.parent().unwrap().join("map.media"))
                        .unwrap()
                        .count(),
                    1
                );
            } else if !matches!(ext, "png" | "pdf") {
                let text = std::fs::read_to_string(out).unwrap();
                assert!(!text.contains("Private") && !text.contains("secret"));
                assert!(text.contains("Lake"), "{ext}");
            }
        }
        assert!(w.doc.topics[1].folded());
        assert_eq!(w.doc.topics.len(), 4);
    }
    #[test]
    fn exporting_root_as_topic_includes_folded_children() {
        let mut d = Document::new();
        d.insert(1, 1, "Folded parent");
        d.insert(2, 2, "Nested child");
        d.topics[1].fields.insert("folded".into(), true.into());
        let w = Workspace::fresh(d).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("topic.svg");
        assert!(
            !svg(&w, None, "sans-serif", false)
                .unwrap()
                .contains("Nested child")
        );
        save(&w, &out, "svg", Some(&[0])).unwrap();
        assert!(
            std::fs::read_to_string(out)
                .unwrap()
                .contains("Nested child")
        );
        assert!(w.doc.topics[1].folded());
    }

    #[test]
    fn formats() {
        let w = Workspace::open(Path::new("docs/examples/estuary.md")).unwrap();
        for (_, ext) in FORMATS {
            let data = bytes(&w, ext).unwrap();
            match ext {
                "bts" | "itmz" => assert!(data.starts_with(b"PK")),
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
