use crate::{document, media, workspace::Workspace};
use eframe::egui::{FontData, FontDefinitions, FontFamily};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use ttf_parser::{Face, Permissions, name_id};

pub const KEY: &str = "font";
pub const ASSET_DIR: &str = "_map-fonts";
pub const MAX_FILE: u64 = 16 * 1024 * 1024;
pub const DEFAULT: &str = "App default";
const FAMILY: &str = "BigThoughts map font";

pub struct Preset {
    pub name: &'static str,
    slug: &'static str,
    bytes: &'static [u8],
    license: &'static str,
}
macro_rules! preset {
    ($name:literal, $slug:literal) => {
        Preset {
            name: $name,
            slug: $slug,
            bytes: include_bytes!(concat!("../assets/fonts/", $slug, ".woff2")),
            license: include_str!(concat!("../assets/fonts/", $slug, ".txt")),
        }
    };
}
pub static PRESETS: &[Preset] = &[
    preset!("Noto Sans", "noto-sans"),
    preset!("Noto Serif", "noto-serif"),
    preset!("JetBrains Mono", "jetbrains-mono"),
    preset!("Ubuntu", "ubuntu"),
    preset!("Roboto", "roboto"),
    preset!("Inter", "inter"),
    preset!("Roboto Mono", "roboto-mono"),
    preset!("Anton", "anton"),
    preset!("Comic Shanns", "comic-shanns"),
];

pub struct Typeface {
    pub data: Arc<FontData>,
    pub bold_weight: Option<f32>,
}

pub fn base_definitions() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    for (name, bytes, fallback) in [
        (
            "BigThoughts Bold",
            include_bytes!("../assets/fonts/ubuntu-bold.ttf").as_slice(),
            FontFamily::Proportional,
        ),
        (
            "BigThoughts Mono Bold",
            include_bytes!("../assets/fonts/jetbrains-mono-bold.ttf").as_slice(),
            FontFamily::Monospace,
        ),
    ] {
        defs.font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
        let mut fonts = defs.families[&fallback].clone();
        fonts.insert(0, name.into());
        defs.families.insert(FontFamily::Name(name.into()), fonts);
    }
    defs
}

pub fn bold_family(mono: bool) -> FontFamily {
    FontFamily::Name(
        if mono {
            "BigThoughts Mono Bold"
        } else {
            "BigThoughts Bold"
        }
        .into(),
    )
}
impl Typeface {
    pub fn egui_family() -> FontFamily {
        FontFamily::Name(FAMILY.into())
    }
    pub fn definitions(&self) -> FontDefinitions {
        let mut defs = base_definitions();
        defs.font_data.insert(FAMILY.into(), self.data.clone());
        let mut fallback = defs.families[&FontFamily::Proportional].clone();
        fallback.insert(0, FAMILY.into());
        defs.families.insert(Self::egui_family(), fallback);
        defs
    }
    pub fn can_subset(&self) -> bool {
        Face::parse(self.data.bytes(), 0).is_ok_and(|face| face.is_subsetting_allowed())
    }
    pub fn metrics(&self) -> Option<Metrics<'_>> {
        Face::parse(self.data.bytes(), 0).ok().map(Metrics)
    }
}

pub struct Metrics<'a>(Face<'a>);
impl Metrics<'_> {
    pub fn advance(&self, c: char) -> f32 {
        self.0
            .glyph_index(c)
            .and_then(|id| self.0.glyph_hor_advance(id))
            .map(|n| f32::from(n) / f32::from(self.0.units_per_em()))
            .unwrap_or_else(|| approx_advance(c))
    }
    pub fn width(&self, text: &str) -> f32 {
        text.chars().map(|c| self.advance(c)).sum()
    }
    pub fn line_height(&self) -> f32 {
        ((f32::from(self.0.ascender()) - f32::from(self.0.descender())
            + f32::from(self.0.line_gap()))
            / f32::from(self.0.units_per_em()))
        .clamp(1., 3.)
    }
}
pub fn approx_advance(c: char) -> f32 {
    if c.is_whitespace() {
        0.32
    } else if c.is_ascii() {
        0.56
    } else {
        0.96
    }
}

pub struct Embedded {
    pub woff2: Vec<u8>,
    pub face: Typeface,
}
fn valid_face(sfnt: &[u8]) -> document::Result<Face<'_>> {
    if sfnt.len() as u64 > MAX_FILE || !matches!(sfnt.get(..4), Some(b"\x00\x01\x00\x00" | b"OTTO"))
    {
        return Err("Expected a single TrueType or OpenType font".into());
    }
    let face = Face::parse(sfnt, 0).map_err(|e| e.to_string())?;
    let tables = face.tables();
    if tables.cmap.is_none()
        || (tables.glyf.is_none() && tables.cff.is_none() && tables.cff2.is_none())
    {
        return Err("Font is missing a character map or outlines".into());
    }
    if matches!(
        face.permissions(),
        Some(Permissions::Restricted | Permissions::PreviewAndPrint)
    ) || (tables.os2.is_some() && !face.is_outline_embedding_allowed())
    {
        return Err("This font does not permit embedding in editable documents".into());
    }
    Ok(face)
}
fn decode(data: &[u8]) -> document::Result<Typeface> {
    if data.len() as u64 > MAX_FILE || !data.starts_with(b"wOF2") {
        return Err("Expected a WOFF2 font".into());
    }
    let size = u32::from_be_bytes(
        data.get(16..20)
            .ok_or("Truncated WOFF2 font")?
            .try_into()
            .unwrap(),
    );
    if u64::from(size) > MAX_FILE {
        return Err("Font exceeds size limit".into());
    }
    let sfnt = std::panic::catch_unwind(|| wuff::decompress_woff2(data))
        .map_err(|_| "Invalid WOFF2 font")?
        .map_err(|e| e.to_string())?;
    let bold_weight = valid_face(&sfnt)?
        .variation_axes()
        .into_iter()
        .find(|axis| axis.tag == ttf_parser::Tag::from_bytes(b"wght") && axis.max_value >= 600.)
        .map(|axis| 700f32.clamp(axis.min_value, axis.max_value));
    Ok(Typeface {
        data: Arc::new(FontData::from_owned(sfnt)),
        bold_weight,
    })
}
impl Embedded {
    pub fn load(doc: &Path, file: &str) -> document::Result<Self> {
        let path = document::resolve_media(doc, file)?;
        let woff2 = media::read_file(&path, MAX_FILE)?;
        let face = decode(&woff2)?;
        Ok(Self { woff2, face })
    }
    pub fn for_map(w: &Workspace) -> Option<Self> {
        Self::load(&w.path, reference(w)?).ok()
    }
}

pub struct Import {
    pub name: String,
    slug: &'static str,
    license: Option<&'static str>,
    pub embedded: Embedded,
}
impl Import {
    pub fn preset(preset: &Preset) -> document::Result<Self> {
        Ok(Self {
            name: preset.name.into(),
            slug: preset.slug,
            license: Some(preset.license),
            embedded: Embedded {
                face: decode(preset.bytes)?,
                woff2: preset.bytes.to_vec(),
            },
        })
    }
    pub fn file(path: &Path) -> document::Result<Self> {
        let data = media::read_file(path, MAX_FILE)?;
        let woff2 = match data.get(..4) {
            Some(b"wOF2") => data,
            Some(b"\x00\x01\x00\x00" | b"OTTO") => {
                valid_face(&data)?;
                ttf2woff2::encode_no_transform(&data, 5.into()).map_err(|e| e.to_string())?
            }
            _ => return Err("Choose a TTF, OTF, or WOFF2 font".into()),
        };
        let face = decode(&woff2)?;
        let names = valid_face(face.data.bytes())?.names();
        let name = [name_id::TYPOGRAPHIC_FAMILY, name_id::FAMILY]
            .into_iter()
            .find_map(|id| {
                names
                    .into_iter()
                    .filter(|n| n.name_id == id)
                    .find_map(|n| n.to_string())
            })
            .or_else(|| path.file_stem()?.to_str().map(str::to_owned))
            .unwrap_or_else(|| "Custom font".into());
        let name = name.chars().filter(|c| !c.is_control()).take(96).collect();
        Ok(Self {
            name,
            slug: "custom",
            license: None,
            embedded: Embedded { woff2, face },
        })
    }
    pub fn store(&self, doc: &Path) -> document::Result<Value> {
        let file = media::copy_into_folder(
            doc,
            Some(ASSET_DIR),
            &format!("{}.woff2", self.slug),
            &self.embedded.woff2,
        )?;
        let mut entry = json!({"name": self.name, "file": file});
        if let Some(text) = self.license {
            entry["license"] = json!(media::copy_into_folder(
                doc,
                Some(ASSET_DIR),
                &format!("{}-license.txt", self.slug),
                text.as_bytes()
            )?);
        }
        Ok(entry)
    }
}
pub fn reference(w: &Workspace) -> Option<&str> {
    w.doc
        .style
        .get(KEY)?
        .get("file")?
        .as_str()
        .filter(|f| f.ends_with(".woff2"))
}
pub fn name(w: &Workspace) -> &str {
    w.doc
        .style
        .get(KEY)
        .and_then(|v| v["name"].as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

    #[test]
    fn presets_load_and_have_distinct_metrics() {
        for preset in PRESETS {
            let font = Import::preset(preset).unwrap();
            assert_eq!(font.name, preset.name);
            assert!(font.embedded.face.metrics().unwrap().width("BigThoughts") > 0.);
            assert!(font.license.is_some());
        }
        let mono = Import::preset(&PRESETS[2]).unwrap();
        let metrics = mono.embedded.face.metrics().unwrap();
        assert_eq!(metrics.advance('i'), metrics.advance('W'));
    }

    #[test]
    fn imported_fonts_survive_save_as_without_original() {
        let dir = tempfile::tempdir().unwrap();
        let bundled = Import::preset(&PRESETS[7]).unwrap();
        let native = bundled.embedded.face.data.bytes();
        for (ext, bytes) in [
            ("ttf", native),
            (
                "otf",
                include_bytes!("../assets/fonts/test/comic-shanns.otf").as_slice(),
            ),
            ("woff2", bundled.embedded.woff2.as_slice()),
        ] {
            let mut w = Workspace::fresh(Document::new()).unwrap();
            let original = dir.path().join(format!("font.{ext}"));
            std::fs::write(&original, bytes).unwrap();
            let imported = Import::file(&original).unwrap();
            std::fs::remove_file(original).unwrap();
            assert_eq!(&imported.embedded.woff2[..4], b"wOF2");
            w.doc
                .style
                .insert(KEY.into(), imported.store(&w.path).unwrap());
            for suffix in ["bigthoughts", "bts"] {
                let file = dir.path().join(format!("{ext}.{suffix}"));
                w.save_as(&file).unwrap();
                let reopened = Workspace::open(&file).unwrap();
                assert_eq!(name(&reopened), imported.name);
                assert_eq!(
                    Embedded::for_map(&reopened).unwrap().woff2,
                    imported.embedded.woff2
                );
            }
        }
    }

    #[test]
    fn archive_includes_only_the_active_font_and_its_license() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("map.bts");
        let mut w = Workspace::fresh(Document::new()).unwrap();
        let first = Import::preset(&PRESETS[7]).unwrap().store(&w.path).unwrap();
        let second = Import::preset(&PRESETS[8]).unwrap().store(&w.path).unwrap();
        w.doc.style.insert(KEY.into(), second.clone());
        w.save_as(&dest).unwrap();
        let names = zip::ZipArchive::new(std::fs::File::open(&dest).unwrap()).unwrap();
        let names: Vec<_> = names.file_names().collect();
        assert!(names.contains(&second["file"].as_str().unwrap()));
        assert!(names.contains(&second["license"].as_str().unwrap()));
        assert!(!names.contains(&first["file"].as_str().unwrap()));
        assert!(!names.contains(&first["license"].as_str().unwrap()));
        w.doc.style.insert(KEY.into(), first);
        assert!(Embedded::for_map(&w).is_some());
    }

    #[test]
    fn invalid_and_oversized_fonts_do_not_load() {
        assert!(decode(b"wOF2").is_err());
        let mut data = PRESETS[0].bytes.to_vec();
        data[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(decode(&data).is_err());
        assert!(valid_face(b"not a font").is_err());
    }
}
