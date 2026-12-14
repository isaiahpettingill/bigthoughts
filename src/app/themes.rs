use super::*;
const STYLE_KEYS: [&str; 5] = ["palette", "canvas", "levels", "connectors", "rules"];
impl BigThoughts {
    pub(super) fn gallery(&mut self, ui: &mut Ui) {
        ui.strong("Themes");
        ui.horizontal_wrapped(|ui| {
            for (name, bg, colors, pattern) in [
                ("Estuary", "#F4F2E9", canvas::PALETTE, "none"),
                (
                    "Grove",
                    "#F4F8F1",
                    [
                        "#427666", "#678346", "#978055", "#567676", "#936358", "#759475",
                    ],
                    "linen",
                ),
                (
                    "Atlas",
                    "#F4F7FA",
                    [
                        "#4479B3", "#487794", "#4F8098", "#66558D", "#43756D", "#946E52",
                    ],
                    "grid",
                ),
                ("Ink", "#FFFFFF", ["#474747"; 6], "none"),
                (
                    "Spectrum",
                    "#FFFCF7",
                    [
                        "#D65252", "#CE7839", "#AA9027", "#4D9160", "#477AD1", "#9963B4",
                    ],
                    "dots",
                ),
            ] {
                ui.vertical(|ui| {
                    let (r, response) = ui.allocate_exact_size(vec2(75., 42.), Sense::click());
                    let p = ui.painter();
                    p.rect_filled(r, 5., canvas::parse_color(bg).unwrap());
                    for (i, c) in colors.iter().enumerate() {
                        let end = r.center()
                            + vec2(if i < 3 { -23. } else { 23. }, (i % 3) as f32 * 12. - 12.);
                        let c = canvas::parse_color(c).unwrap();
                        p.line_segment([r.center(), end], Stroke::new(1.5, c));
                        p.rect_filled(Rect::from_center_size(end, vec2(16., 6.)), 2., c);
                    }
                    p.circle_filled(r.center(), 6., Color32::from_rgb(62, 109, 97));
                    ui.small(name);
                    if response.clicked() {
                        self.snapshot();
                        self.work.doc.style.insert("palette".into(), json!(colors));
                        self.work.doc.style.insert(
                            "canvas".into(),
                            json!({"fill":bg,"pattern":pattern,"wireframe":name=="Ink"}),
                        );
                    }
                });
            }
        });
        let library = media::cache_dir().join("map-style.json");
        ui.horizontal(|ui| {
            if ui.button("Save style").clicked() {
                let style: serde_json::Map<_, _> = self
                    .work
                    .doc
                    .style
                    .iter()
                    .filter(|(k, _)| STYLE_KEYS.contains(&k.as_str()))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if let Err(e) = std::fs::create_dir_all(library.parent().unwrap())
                    .and_then(|_| document::save(&library, &Value::Object(style).to_string()))
                {
                    self.notice = Some(e.to_string());
                }
            }
            if ui.button("Apply saved style").clicked() {
                match media::read_file(&library, 1024 * 1024).and_then(|s| {
                    serde_json::from_slice::<serde_json::Map<String, Value>>(&s)
                        .map_err(|e| e.to_string())
                }) {
                    Ok(style) => {
                        self.snapshot();
                        for key in STYLE_KEYS {
                            self.work.doc.style.remove(key);
                            if let Some(v) = style.get(key) {
                                self.work.doc.style.insert(key.into(), v.clone());
                            }
                        }
                    }
                    Err(e) => self.notice = Some(e),
                }
            }
        });
        let settings = self
            .work
            .doc
            .style
            .get("canvas")
            .cloned()
            .unwrap_or_default();
        if let Some(k) = levels::choose(
            ui,
            "Texture",
            &[
                ("none", "Plain"),
                ("dots", "Dots"),
                ("grid", "Grid"),
                ("linen", "Linen"),
                ("ruled", "Ruled"),
            ],
            settings["pattern"].as_str().unwrap_or("none"),
        ) {
            self.set_map_style("canvas", "pattern", json!(k));
        }
        let mut wire = settings["wireframe"] == true;
        if ui.checkbox(&mut wire, "Wireframe").changed() {
            self.set_map_style("canvas", "wireframe", json!(wire));
        }
    }
}
pub(super) fn paint_image(
    p: &egui::Painter,
    id: egui::TextureId,
    area: Rect,
    size: Vec2,
    crop: Option<&str>,
) {
    let elliptical = matches!(crop, Some("oval" | "circle"));
    let square = matches!(crop, Some("circle" | "square"));
    if !elliptical && !square {
        let scale = (area.width() / size.x).min(area.height() / size.y);
        p.image(
            id,
            Rect::from_center_size(area.center(), size * scale),
            UV,
            Color32::WHITE,
        );
        return;
    }
    let r = if square {
        Rect::from_center_size(area.center(), Vec2::splat(area.size().min_elem()))
    } else {
        area
    };
    let scale = (r.width() / size.x).max(r.height() / size.y);
    let uv = Rect::from_center_size(pos2(0.5, 0.5), r.size() / (size * scale));
    if square && !elliptical {
        p.image(id, r, uv, Color32::WHITE);
        return;
    }
    let mut mesh = egui::Mesh::with_texture(id);
    mesh.vertices.push(egui::epaint::Vertex {
        pos: r.center(),
        uv: uv.center(),
        color: Color32::WHITE,
    });
    for i in 0..=48 {
        let off = Vec2::angled(std::f32::consts::TAU * i as f32 / 48.) * 0.5;
        mesh.vertices.push(egui::epaint::Vertex {
            pos: r.center() + off * r.size(),
            uv: uv.center() + off * uv.size(),
            color: Color32::WHITE,
        });
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}
