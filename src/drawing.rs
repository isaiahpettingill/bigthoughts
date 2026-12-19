//! Local, bounded diagram rendering. Typst can see only its source and installed packages.
pub(crate) mod packages;
use std::{
    collections::{HashMap, VecDeque},
    io::Read,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex},
};
use typst::{
    Library, LibraryExt, World,
    diag::{FileError, FileResult},
    foundations::{Binding, Bytes, Datetime, Module, Scope},
    layout::{Abs, PagedDocument},
    syntax::{FileId, Source, VirtualPath},
    text::{Font, FontBook},
    utils::LazyHash,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Mermaid,
    Pikchr,
    CeTz,
    Typst,
    InteractiveTypst,
}
impl Kind {
    pub fn from_info(info: &str) -> Option<Self> {
        match info.split_whitespace().next()? {
            "mermaid" => Some(Self::Mermaid),
            "pikchr" => Some(Self::Pikchr),
            "cetz" => Some(Self::CeTz),
            "typst" => Some(Self::Typst),
            "interactive-typst" => Some(Self::InteractiveTypst),
            _ => None,
        }
    }
}

pub(crate) fn fenced(source: &str) -> Vec<(std::ops::Range<usize>, Kind, String)> {
    use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
    if !source.contains("```") && !source.contains("~~~") {
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut block = None;
    for (event, range) in Parser::new_ext(source, Options::ENABLE_MATH).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                block = Kind::from_info(&info).map(|kind| (range, kind, String::new()));
            }
            Event::Text(text) => {
                if let Some((_, _, body)) = &mut block {
                    body.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((mut span, kind, source)) = block.take() {
                    span.end = span.end.max(range.end);
                    result.push((span, kind, source));
                }
            }
            _ => (),
        }
    }
    result
}

const PACKAGES: &[(&str, &str, &[u8])] = &[
    (
        "cetz",
        "0.3.2",
        include_bytes!("../assets/typst/cetz-0.3.2.tar.gz"),
    ),
    (
        "cetz-plot",
        "0.1.1",
        include_bytes!("../assets/typst/cetz-plot-0.1.1.tar.gz"),
    ),
    (
        "oxifmt",
        "0.2.1",
        include_bytes!("../assets/typst/oxifmt-0.2.1.tar.gz"),
    ),
];
type Files = HashMap<PathBuf, Bytes>;
static FILES: LazyLock<Vec<Files>> = LazyLock::new(|| {
    PACKAGES
        .iter()
        .map(|(_, _, blob)| {
            let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(*blob));
            archive
                .entries()
                .expect("embedded archive")
                .map(|entry| entry.expect("embedded file"))
                .filter(|entry| entry.header().entry_type().is_file())
                .map(|mut entry| {
                    let path = entry.path().expect("embedded path");
                    let path: PathBuf = path.components().collect();
                    let path = path.strip_prefix(".").unwrap_or(&path).to_owned();
                    let mut data = Vec::new();
                    entry
                        .read_to_end(&mut data)
                        .expect("embedded package bytes");
                    (path, Bytes::new(data))
                })
                .collect()
        })
        .collect()
});
// Only package code can load a WASM file from its own installed archive.
// Do not expose the unrestricted plugin loader, which accepts arbitrary bytes.
static PACKAGE_PLUGIN: LazyLock<typst::foundations::NativeFuncData> = LazyLock::new(|| {
    use typst::{
        foundations::{IntoValue, NativeFunc, NativeFuncData, NativeFuncPtr, plugin},
        loading::DataSource,
        syntax::Spanned,
    };
    NativeFuncData {
        name: "plugin",
        title: "Installed package plugin",
        docs: "",
        keywords: &[],
        contextual: false,
        scope: LazyLock::new(&Scope::new),
        params: LazyLock::new(&|| plugin::data().params.clone()),
        returns: LazyLock::new(&|| plugin::data().returns.clone()),
        function: NativeFuncPtr(&|engine, _, args| {
            let source: Spanned<DataSource> = args.expect("source")?;
            args.take().finish()?;
            if let DataSource::Path(path) = &source.v
                && let Ok(id) = source.span.resolve_path(path)
                && id.package().is_some_and(|pkg| pkg.namespace == "preview")
                && id
                    .vpath()
                    .as_rootless_path()
                    .extension()
                    .is_some_and(|ext| ext == "wasm")
            {
                return plugin(engine, source).map(IntoValue::into_value);
            }
            Err(std::iter::once(typst::diag::SourceDiagnostic::error(
                source.span,
                "Only installed package plugins are available",
            ))
            .collect())
        }),
    }
});
static LIBRARY: LazyLock<LazyHash<Library>> = LazyLock::new(|| {
    let mut library = Library::default();
    let mut safe = Scope::new();
    for (name, binding) in library.global.scope().iter() {
        if !matches!(name.as_str(), "plugin" | "eval") {
            safe.bind(name.clone(), binding.clone());
        }
    }
    safe.define("plugin", &*PACKAGE_PLUGIN);
    library.global = Module::new("std", safe);
    library.std = Binding::detached(library.global.clone());
    LazyHash::new(library)
});
static FONT_BYTES: LazyLock<Vec<Arc<Vec<u8>>>> = LazyLock::new(|| {
    let mut data: Vec<_> = eframe::egui::FontDefinitions::default()
        .font_data
        .values()
        .map(|font| Arc::new(font.bytes().to_vec()))
        .collect();
    data.push(Arc::new(latex_rust::STIX_TWO_MATH_OTF.to_vec()));
    data
});
static FONTS: LazyLock<Vec<Font>> = LazyLock::new(|| {
    FONT_BYTES
        .iter()
        .flat_map(|f| Font::iter(Bytes::new(f.as_slice())))
        .collect()
});
static BOOK: LazyLock<LazyHash<FontBook>> =
    LazyLock::new(|| LazyHash::new(FontBook::from_fonts(&*FONTS)));
struct DrawWorld {
    main: Source,
}
impl World for DrawWorld {
    fn library(&self) -> &LazyHash<Library> {
        &LIBRARY
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &BOOK
    }
    fn main(&self) -> FileId {
        self.main.id()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() {
            return Ok(self.main.clone());
        }
        let bytes = self.file(id)?;
        let text = std::str::from_utf8(bytes.as_slice()).map_err(|_| FileError::InvalidUtf8)?;
        Ok(Source::new(id, text.into()))
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        let path = id.vpath().as_rootless_path();
        if id == self.main.id() {
            return Ok(Bytes::new(self.main.text().as_bytes().to_vec()));
        }
        let pkg = id
            .package()
            .ok_or_else(|| FileError::NotFound(path.into()))?;
        if let Some(bytes) = packages::file(pkg, path) {
            return Ok(bytes);
        }
        let files = (pkg.namespace == "preview")
            .then(|| {
                PACKAGES.iter().position(|(name, version, _)| {
                    pkg.name == *name && pkg.version.to_string() == *version
                })
            })
            .flatten()
            .and_then(|i| FILES.get(i))
            .ok_or_else(|| FileError::NotFound(path.into()))?;
        files
            .get(path)
            .cloned()
            .ok_or_else(|| FileError::NotFound(path.into()))
    }
    fn font(&self, index: usize) -> Option<Font> {
        FONTS.get(index).cloned()
    }
    fn today(&self, _: Option<i64>) -> Option<Datetime> {
        None
    }
}
fn typst(kind: Kind, source: &str) -> Result<String, String> {
    let mut input = String::from(
        "#set page(width: auto, height: auto, margin: 8pt, fill: white)\n#set text(font: \"Ubuntu\", size: 12pt)\n",
    );
    input.push_str("#show math.equation: set text(font: \"STIX Two Math\")\n");
    input.push_str(&crate::preamble::current().typst);
    input.push('\n');
    if kind == Kind::CeTz {
        input.push_str("#import \"@preview/cetz:0.3.2\": canvas, draw\n#import \"@preview/cetz-plot:0.1.1\": plot, chart\n#canvas({\nimport draw: *\n");
    }
    input.push_str(source);
    if kind == Kind::CeTz {
        input.push_str("\n})");
    }
    let result = compile(input)?;
    Ok(typst_svg::svg_merged(&result, Abs::pt(6.)))
}

fn compile(input: String) -> Result<PagedDocument, String> {
    let world = DrawWorld {
        main: Source::new(FileId::new(None, VirtualPath::new("main.typ")), input),
    };
    let result = typst::compile::<PagedDocument>(&world);
    // Keep rendered output, not the compiler's entire incremental history.
    comemo::evict(1);
    let result = result.output.map_err(|errors| {
        errors
            .first()
            .map(|e| e.message.to_string())
            .unwrap_or_else(|| "Typst could not render the drawing".into())
    })?;
    if result.pages.is_empty()
        || result.pages.len() > 8
        || result
            .pages
            .iter()
            .any(|p| p.frame.width().to_pt() > 8192. || p.frame.height().to_pt() > 8192.)
    {
        return Err("Drawing page limit exceeded".into());
    }
    Ok(result)
}

// Inline equations carry their baseline on the equation start tag. A page's
// own baseline would be its bottom edge, including subscripts and vector rows.
fn equation_baseline(frame: &typst::layout::Frame) -> Option<Abs> {
    use typst::{introspection::Tag, layout::FrameItem, math::EquationElem};
    frame.items().find_map(|(pos, item)| match item {
        FrameItem::Tag(Tag::Start(element, _)) if element.is::<EquationElem>() => Some(pos.y),
        FrameItem::Group(group) => equation_baseline(&group.frame).map(|y| pos.y + y),
        _ => None,
    })
}

pub(crate) fn typst_math(source: &str, inline: bool) -> Option<crate::formula::Drawing> {
    if !crate::math_source::valid_typst_math(source) {
        return None;
    }
    let settings = crate::preamble::current();
    let preamble = &settings.typst;
    let gap = if inline { "" } else { " " };
    let pt = if inline { 13 } else { 17 };
    // Zero leading prevents Typst from letting tall inline glyphs protrude
    // into interline space that doesn't exist in a standalone SVG.
    let input = format!(
        r#"#set page(width: auto, height: auto, margin: 1pt, fill: none)
#set text(font: "STIX Two Math", size: {pt}pt, fill: white)
#show math.equation: set text(font: "STIX Two Math")
{preamble}
#set par(leading: 0pt)
${gap}{source}{gap}$"#
    );
    let doc = compile(input).ok()?;
    let [page] = doc.pages.as_slice() else {
        return None;
    };
    let frame = &page.frame;
    let svg = typst_svg::svg_frame(frame);
    crate::media::svg_check(svg.as_bytes()).ok()?;
    let px = |v: Abs| v.to_pt() as f32 * (96. / 72.);
    let size = eframe::egui::vec2(px(frame.width()), px(frame.height()));
    let ascent = if inline {
        px(equation_baseline(frame)?).clamp(0., size.y)
    } else {
        size.y / 2.
    };
    Some(crate::formula::Drawing {
        svg: Arc::from(svg),
        size,
        ascent,
    })
}

#[derive(Clone)]
pub(crate) struct Drawing {
    pub svg: Arc<str>,
    pub size: [f32; 2],
}
fn escape(out: &mut String, label: &str) {
    for c in label.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}
// Some Mermaid variants use HTML labels. Keep their plain text and use SVG
// text instead, since our SVG renderer intentionally has no browser.
fn svg_labels(source: &str) -> Result<String, String> {
    use std::fmt::Write as _;
    if !source.contains("foreignObject") {
        return Ok(source.to_owned());
    }
    let xml = roxmltree::Document::parse(source).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let mut start = 0;
    for node in xml
        .descendants()
        .filter(|n| n.is_element() && n.has_tag_name("foreignObject"))
    {
        let range = node.range();
        if range.start < start {
            continue;
        }
        out.push_str(&source[start..range.start]);
        let dimension = |name| {
            node.attribute(name)
                .and_then(|s| s.trim_end_matches("px").parse::<f32>().ok())
                .filter(|f| f.is_finite())
                .unwrap_or(0.)
        };
        let (x, y) = (
            dimension("x") + dimension("width") / 2.,
            dimension("y") + dimension("height") / 2.,
        );
        let _ = write!(
            out,
            r##"<text x="{x}" y="{y}" text-anchor="middle" dominant-baseline="central" fill="#263238">"##
        );
        for text in node
            .descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
        {
            escape(&mut out, text);
        }
        out.push_str("</text>");
        start = range.end;
    }
    out.push_str(&source[start..]);
    Ok(out)
}
static SVG_FONTS: LazyLock<Arc<resvg::usvg::fontdb::Database>> = LazyLock::new(|| {
    let mut db = resvg::usvg::fontdb::Database::new();
    for data in &*FONT_BYTES {
        db.load_font_source(resvg::usvg::fontdb::Source::Binary(data.clone()));
    }
    db.set_sans_serif_family("Ubuntu");
    db.set_serif_family("STIX Two Math");
    db.set_monospace_family("Hack");
    Arc::new(db)
});
// Cache source-addressed SVG separately from GPU textures so changing pages or
// evicting a texture doesn't force the renderer to compile a drawing again.
// Keep map content in memory only, including drawings from locked documents.
pub(crate) type Key = (Kind, String, u64);
pub(crate) fn key(kind: Kind, source: &str) -> Key {
    let scope = if matches!(kind, Kind::Typst | Kind::CeTz | Kind::InteractiveTypst) {
        crate::preamble::key()
    } else {
        0
    };
    (kind, crate::media::digest(source.as_bytes()), scope)
}
struct RenderedCache {
    items: VecDeque<(Key, Drawing)>,
    bytes: usize,
}
static RENDERED: LazyLock<Mutex<RenderedCache>> = LazyLock::new(|| {
    Mutex::new(RenderedCache {
        items: VecDeque::new(),
        bytes: 0,
    })
});
fn cached(kind: Kind, source: &str) -> Option<Drawing> {
    if source.len() > 12 * 1024 {
        return None;
    }
    let key = key(kind, source);
    let mut cache = RENDERED.lock().unwrap();
    let index = cache.items.iter().position(|(k, _)| *k == key)?;
    let item = cache.items.remove(index)?;
    let drawing = item.1.clone();
    cache.items.push_back(item);
    Some(drawing)
}
pub(crate) fn render_cached(kind: Kind, source: &str) -> Result<Drawing, String> {
    if let Some(drawing) = cached(kind, source) {
        return Ok(drawing);
    }
    let drawing = render(kind, source)?;
    let key = key(kind, source);
    let mut cache = RENDERED.lock().unwrap();
    if cache.items.iter().any(|(k, _)| *k == key) {
        return Ok(drawing);
    }
    while cache.items.len() >= 128 || cache.bytes + drawing.svg.len() > 24 * 1024 * 1024 {
        let Some((_, old)) = cache.items.pop_front() else {
            break;
        };
        cache.bytes -= old.svg.len();
    }
    cache.bytes += drawing.svg.len();
    cache.items.push_back((key, drawing.clone()));
    Ok(drawing)
}

pub(crate) fn fit(natural: eframe::egui::Vec2, bounds: eframe::egui::Vec2) -> eframe::egui::Vec2 {
    natural
        * (bounds.x / natural.x)
            .min(bounds.y / natural.y)
            .clamp(0., 1.)
}

fn render(kind: Kind, source: &str) -> Result<Drawing, String> {
    if source.trim().is_empty() || source.len() > 12 * 1024 || source.lines().count() > 512 {
        return Err("Drawing source limit exceeded".into());
    }
    let rendered = match kind {
        Kind::Mermaid => oxmaid::render_with(
            source,
            &oxmaid::RenderOptions {
                font_family: "Ubuntu, sans-serif".into(),
                max_text_size: 12288,
                max_edges: 200,
                ..Default::default()
            },
        )
        .map_err(|e| e.to_string())
        .and_then(|s| svg_labels(&s))?,
        Kind::Pikchr => pikchr::Pikchr::render(
            source,
            None,
            *pikchr::PikchrFlags::default().generate_plain_errors(),
        )?
        .rendered()
        .to_owned(),
        Kind::Typst | Kind::CeTz => typst(kind, source)?,
        Kind::InteractiveTypst => {
            let block = crate::interactive::Block::parse(source)?;
            typst(Kind::Typst, &block.typst_source(&block.defaults())?)?
        }
    };
    if rendered.len() > 4 * 1024 * 1024 {
        return Err("Drawing is too large".into());
    }
    static_svg(&rendered)
}

pub(crate) fn svg_options() -> resvg::usvg::Options<'static> {
    use resvg::usvg;
    usvg::Options {
        font_family: "Ubuntu".into(),
        fontdb: SVG_FONTS.clone(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    }
}

pub(crate) fn static_svg(rendered: &str) -> Result<Drawing, String> {
    use resvg::usvg;
    // Re-serialize static paths only. No script, HTML, external files or links
    // survive into image previews or standalone exports.
    let tree = usvg::Tree::from_str(rendered, &svg_options()).map_err(|e| e.to_string())?;
    let svg = tree.to_string(&usvg::WriteOptions::default());
    crate::media::svg_check(svg.as_bytes())?;
    let size = [tree.size().width(), tree.size().height()];
    if size.into_iter().any(|n| n > 12_000.) || tree.root().children().is_empty() {
        return Err("Drawing is empty or too large".into());
    }
    Ok(Drawing {
        svg: Arc::from(svg),
        size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_same_source_reuses_the_rendered_svg() {
        let one = render_cached(Kind::Pikchr, "box \"Shared\"; arrow; box").unwrap();
        let two = render_cached(Kind::Pikchr, "box \"Shared\"; arrow; box").unwrap();
        assert!(Arc::ptr_eq(&one.svg, &two.svg));
        assert_eq!(one.size, two.size);
    }
    #[test]
    fn four_drawing_kinds_produce_safe_local_svg() {
        for (kind, src) in [
            (Kind::Mermaid, "flowchart LR\n A[Start] --> B[Done]"),
            (Kind::Pikchr, "box \"Start\"; arrow; box \"Done\""),
            (
                Kind::CeTz,
                "line((0,0), (1,1), stroke: red)\ncontent((0,0), [Start])",
            ),
            (
                Kind::Typst,
                "#import \"@preview/cetz:0.3.2\": canvas, draw\n#canvas({draw.line((0,0),(1,1))})",
            ),
        ] {
            let image = render(kind, src).unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            assert!(image.svg.contains("<path"));
            assert!(image.size[0] > 20.);
        }
    }
    #[test]
    fn interactive_typst_has_a_static_default_and_reactive_output() {
        let source = "// slider a 1 4 2 1\n#rect(width: a * 10pt, height: 10pt)";
        let default = render(Kind::InteractiveTypst, source).unwrap();
        let block = crate::interactive::Block::parse(source).unwrap();
        let changed = render(Kind::Typst, &block.typst_source(&[4.]).unwrap()).unwrap();
        assert!(changed.size[0] > default.size[0]);
        let fenced = fenced(&format!("```interactive-typst\n{source}\n```"));
        assert_eq!(fenced.len(), 1);
        assert_eq!(fenced[0].1, Kind::InteractiveTypst);
    }

    #[test]
    fn cetz_chart_package_works_offline() {
        let chart = render(Kind::CeTz, "chart.piechart((3, 2, 1))").unwrap();
        assert!(chart.svg.matches("<path").count() >= 3);
    }
    #[test]
    fn typst_world_cannot_open_local_files_or_fetch_other_packages() {
        for src in [
            "#plugin(bytes((0, 1)))",
            "#std.plugin(\"/cetz-core/cetz_core.wasm\")",
        ] {
            assert!(
                typst(Kind::Typst, src)
                    .unwrap_err()
                    .contains("Only installed package")
            );
        }
        assert!(render(Kind::Typst, "#read(\"/etc/passwd\")").is_err());
        assert!(render(Kind::Typst, "#import \"@preview/unknown:1.0.0\": *").is_err());
        assert!(render(Kind::Typst, "#std.eval(\"1+1\")").is_err());
    }
}
