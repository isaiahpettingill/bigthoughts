use super::*;
const STYLE_KEYS: [&str; 5] = ["palette", "canvas", "levels", "connectors", "rules"];

struct Palette {
    bg: &'static str,
    surface: &'static str,
    ink: &'static str,
    colors: [&'static str; 6],
}
const fn palette(
    bg: &'static str,
    surface: &'static str,
    ink: &'static str,
    colors: [&'static str; 6],
) -> Palette {
    Palette {
        bg,
        surface,
        ink,
        colors,
    }
}
// Variant pairs: Solarized, Catppuccin Latte/Mocha, Tokyo Night Day/Night,
// Monokai Pro Light Sun/Pro, Nord Snow Storm/Polar Night, Gruvbox, and
// Material Theme Lighter/Default, plus the colorblind and grayscale palettes.
const THEMES: [(&str, [&str; 2], [Palette; 2]); 9] = [
    (
        "Colorblind",
        ["colorblind-light", "colorblind-dark"],
        [
            palette(
                "#FAFAFA",
                "#EEEEEE",
                "#202124",
                [
                    "#0072B2", "#A74700", "#00795A", "#9D4F84", "#806000", "#465268",
                ],
            ),
            palette(
                "#181A1C",
                "#25282B",
                "#F3F5F6",
                [
                    "#56B4E9", "#E69F00", "#35C69C", "#E18CBC", "#F0E442", "#A7AEC2",
                ],
            ),
        ],
    ),
    (
        "Grayscale",
        ["grayscale-light", "grayscale-dark"],
        [
            palette(
                "#FAFAFA",
                "#EEEEEE",
                "#202020",
                [
                    "#252525", "#686868", "#454545", "#818181", "#545454", "#727272",
                ],
            ),
            palette(
                "#161616",
                "#262626",
                "#F2F2F2",
                [
                    "#E9E9E9", "#969696", "#C5C5C5", "#747474", "#AFAFAF", "#838383",
                ],
            ),
        ],
    ),
    (
        "Solarized",
        ["solarized-light", "solarized-dark"],
        [
            palette(
                "#FDF6E3",
                "#EEE8D5",
                "#586E75",
                [
                    "#268BD2", "#2AA198", "#859900", "#B58900", "#CB4B16", "#D33682",
                ],
            ),
            palette(
                "#002B36",
                "#073642",
                "#93A1A1",
                [
                    "#268BD2", "#2AA198", "#859900", "#B58900", "#CB4B16", "#D33682",
                ],
            ),
        ],
    ),
    (
        "Catppuccin",
        ["catppuccin-latte", "catppuccin-mocha"],
        [
            palette(
                "#EFF1F5",
                "#E6E9EF",
                "#4C4F69",
                [
                    "#1E66F5", "#179299", "#40A02B", "#DF8E1D", "#D20F39", "#8839EF",
                ],
            ),
            palette(
                "#1E1E2E",
                "#313244",
                "#CDD6F4",
                [
                    "#89B4FA", "#94E2D5", "#A6E3A1", "#F9E2AF", "#F38BA8", "#CBA6F7",
                ],
            ),
        ],
    ),
    (
        "Tokyo Night",
        ["tokyo-night-day", "tokyo-night-night"],
        [
            palette(
                "#E1E2E7",
                "#D0D5E3",
                "#343B58",
                [
                    "#2E7DE9", "#007197", "#587539", "#8C6C3E", "#F52A65", "#9854F1",
                ],
            ),
            palette(
                "#1A1B26",
                "#24283B",
                "#C0CAF5",
                [
                    "#7AA2F7", "#7DCFFF", "#9ECE6A", "#E0AF68", "#F7768E", "#BB9AF7",
                ],
            ),
        ],
    ),
    (
        "Monokai",
        ["monokai-sun", "monokai-pro"],
        [
            palette(
                "#F8EFE7",
                "#EEE5DE",
                "#2C232E",
                [
                    "#2473B6", "#218871", "#B16803", "#D4572B", "#CE4770", "#6851A2",
                ],
            ),
            palette(
                "#2D2A2E",
                "#403E41",
                "#FCFCFA",
                [
                    "#78DCE8", "#A9DC76", "#FFD866", "#FC9867", "#FF6188", "#AB9DF2",
                ],
            ),
        ],
    ),
    (
        "Nord",
        ["nord-light", "nord-dark"],
        [
            palette(
                "#ECEFF4",
                "#E5E9F0",
                "#2E3440",
                [
                    "#5E81AC", "#4C566A", "#A3BE8C", "#EBCB8B", "#BF616A", "#B48EAD",
                ],
            ),
            palette(
                "#2E3440",
                "#3B4252",
                "#ECEFF4",
                [
                    "#88C0D0", "#8FBCBB", "#A3BE8C", "#EBCB8B", "#BF616A", "#B48EAD",
                ],
            ),
        ],
    ),
    (
        "Gruvbox",
        ["gruvbox-light", "gruvbox-dark"],
        [
            palette(
                "#FBF1C7",
                "#EBDBB2",
                "#3C3836",
                [
                    "#076678", "#427B58", "#79740E", "#B57614", "#9D0006", "#8F3F71",
                ],
            ),
            palette(
                "#282828",
                "#3C3836",
                "#EBDBB2",
                [
                    "#83A598", "#8EC07C", "#B8BB26", "#FABD2F", "#FB4934", "#D3869B",
                ],
            ),
        ],
    ),
    (
        "Material",
        ["material-light", "material-dark"],
        [
            palette(
                "#FAFAFA",
                "#FFFFFF",
                "#546E7A",
                [
                    "#6182B8", "#39ADB5", "#91B859", "#F6A434", "#E53935", "#7C4DFF",
                ],
            ),
            palette(
                "#263238",
                "#37474F",
                "#EEFFFF",
                [
                    "#82AAFF", "#89DDFF", "#C3E88D", "#FFCB6B", "#F07178", "#C792EA",
                ],
            ),
        ],
    ),
];

pub(super) fn new_map() -> Document {
    let mut doc = Document::new();
    let family = THEMES
        .iter()
        .position(|(_, ids, _)| ids[0] == "catppuccin-latte")
        .expect("Catppuccin Latte theme");
    install_theme(&mut doc, family, 0);
    doc
}

fn install_theme(doc: &mut Document, family: usize, mode: usize) {
    let (_, ids, palettes) = &THEMES[family];
    let p = &palettes[mode];
    doc.style.insert("palette".into(), json!(p.colors));
    let mut canvas = doc
        .style
        .get("canvas")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (key, value) in [
        ("theme", json!(ids[mode])),
        ("dark", json!(mode == 1)),
        ("fill", json!(p.bg)),
        ("surface", json!(p.surface)),
        ("ink", json!(p.ink)),
        ("accent", json!(p.colors[0])),
    ] {
        canvas.insert(key.into(), value);
    }
    doc.style.insert("canvas".into(), Value::Object(canvas));
}
impl BigThoughts {
    fn apply_theme(&mut self, ctx: &egui::Context, family: usize, mode: usize) {
        self.snapshot();
        install_theme(&mut self.work.doc, family, mode);
        self.theme(ctx);
    }

    pub(super) fn switch_theme_mode(&mut self, ctx: &egui::Context, dark: bool) -> bool {
        let id = self
            .work
            .doc
            .style
            .get("canvas")
            .and_then(|v| v["theme"].as_str());
        if let Some(family) =
            id.and_then(|id| THEMES.iter().position(|(_, ids, _)| ids.contains(&id)))
        {
            self.apply_theme(ctx, family, usize::from(dark));
            return true;
        }
        false
    }

    pub(super) fn gallery(&mut self, ui: &mut Ui) {
        ui.strong("Themes");
        egui::Grid::new("map themes").show(ui, |ui| {
            for (family, (name, ids, palettes)) in THEMES.iter().enumerate() {
                ui.label(*name);
                for (mode, label) in ["Light", "Dark"].into_iter().enumerate() {
                    let p = &palettes[mode];
                    let active = self
                        .work
                        .doc
                        .style
                        .get("canvas")
                        .and_then(|v| v["theme"].as_str())
                        == Some(ids[mode]);
                    let button = egui::Button::new(
                        egui::RichText::new(label).color(canvas::parse_color(p.ink).unwrap()),
                    )
                    .fill(canvas::parse_color(p.bg).unwrap())
                    .stroke(Stroke::new(
                        if active { 2. } else { 1. },
                        canvas::parse_color(if active { p.ink } else { p.colors[0] }).unwrap(),
                    ));
                    if ui.add_sized([52., 24.], button).clicked() {
                        self.apply_theme(ui.ctx(), family, mode);
                    }
                }
                ui.end_row();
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
                self.theme(ui.ctx());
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
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accessibility_presets_have_contrast_and_grayscale_has_no_color_cast() {
        let mut doc = Document::new();
        for i in 1..=12 {
            doc.insert(i, 1, "Branch");
        }
        let luminance = |c: Color32| {
            let lin = |x: u8| {
                let v = f32::from(x) / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
        };
        let contrast = |a, b| {
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        let gray = |c: Color32| c.r() == c.g() && c.r() == c.b();
        for name in ["Colorblind", "Grayscale"] {
            let family = THEMES.iter().position(|(n, ..)| *n == name).unwrap();
            for mode in 0..=1 {
                install_theme(&mut doc, family, mode);
                let bg = canvas::background(&doc, mode == 1);
                let ink = canvas::themed_color(&doc, "ink").unwrap();
                let surface = canvas::themed_color(&doc, "surface").unwrap();
                assert!(contrast(ink, bg) >= 4.5 && contrast(ink, surface) >= 4.5);
                for n in Layout::build(&doc, 0).nodes {
                    assert!(
                        contrast(n.color, bg) >= 3.,
                        "{name} mode {mode}, {:?}",
                        n.color
                    );
                    if name == "Grayscale" {
                        assert!(gray(bg) && gray(ink) && gray(surface));
                        assert!(gray(n.color) && gray(canvas::node_fill(&doc, &n, mode == 1)));
                    }
                }
            }
        }
    }

    #[test]
    fn theme_variants_set_real_colors_without_overwriting_map_settings() {
        let mut d = new_map();
        assert_eq!(d.style["canvas"]["theme"], "catppuccin-latte");
        assert!(!canvas::dark_appearance(&d, true));
        d.style
            .insert("canvas".into(), json!({"pattern":"dots","wireframe":true}));
        d.style
            .insert("levels".into(), json!({"2":{"shape":"pill"}}));
        let mut ids = std::collections::HashSet::new();
        for (family, (_, names, palettes)) in THEMES.iter().enumerate() {
            for (mode, (id, p)) in names.iter().zip(palettes).enumerate() {
                assert!(ids.insert(id));
                install_theme(&mut d, family, mode);
                let dark = canvas::dark_appearance(&d, mode == 0);
                assert_eq!(dark, mode == 1);
                assert_eq!(
                    canvas::background(&d, dark),
                    canvas::parse_color(p.bg).unwrap()
                );
                assert_eq!(d.style["canvas"]["theme"], *id);
                assert_eq!(d.style["palette"], json!(p.colors));
                assert_eq!(d.style["canvas"]["pattern"], "dots");
                assert_eq!(d.style["canvas"]["wireframe"], true);
                assert_eq!(d.style["levels"]["2"]["shape"], "pill");
            }
        }
        assert_eq!(ids.len(), 18);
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
