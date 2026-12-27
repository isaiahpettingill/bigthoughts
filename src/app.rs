use crate::{
    canvas::{self, GpuCanvas, Layout, View},
    document::{self, Document, Note},
    media::{self, Icons},
    workspace::Workspace,
};
use eframe::egui::{self, Color32, FontId, Key, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};

// Declare the primary button first: it sits at the right edge of the form.
fn modal_actions<R>(ui: &mut Ui, buttons: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        vec2(
            ui.min_rect().width().max(240.).min(ui.available_width()),
            ui.spacing().interact_size.y,
        ),
        egui::Layout::right_to_left(egui::Align::Center),
        buttons,
    )
    .inner
}

fn modal_field(ui: &mut Ui, field: egui::TextEdit<'_>) -> egui::Response {
    let mut out = field.show(ui);
    if !ui.memory(|m| m.areas().visible_last_frame(&ui.layer_id())) {
        out.response.request_focus();
        out.state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::select_all(&out.galley)));
        out.state.store(ui.ctx(), out.response.id);
    }
    out.response.response
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dock {
    Style,
    Clipart,
    Outline,
    Notes,
    Tasks,
    Files,
    Source,
}
#[derive(Clone)]
enum Action {
    New,
    Open(PathBuf),
    CloseTab,
    CloseAllTabs,
    #[cfg(target_os = "android")]
    Browse,
    #[cfg(not(target_os = "android"))]
    ApplyUpdate,
    Quit,
}
struct Draft {
    table: Option<table::Sheet>,
    index: usize,
    text: String,
    begin: bool,
    created: bool,
}
struct Play {
    start: f64,
    manual: bool,
}
struct Drag {
    index: usize,
    start: Pos2,
    current: Pos2,
}
const UV: Rect = Rect {
    min: Pos2::ZERO,
    max: pos2(1., 1.),
};
fn tone(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(215, 228, 219)
    } else {
        Color32::from_rgb(46, 61, 53)
    }
}
fn chrome(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(34, 44, 42)
    } else {
        Color32::from_rgb(248, 247, 241)
    }
}
fn accent(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(154, 209, 190)
    } else {
        Color32::from_rgb(44, 98, 80)
    }
}
fn paint_icon(icons: &mut Icons, p: &egui::Painter, name: &str, rect: Rect, c: Color32) {
    if let Some(tex) = icons.texture(p.ctx(), name, c) {
        p.image(tex.id(), rect, UV, Color32::WHITE);
    }
}
fn icon_button(
    ui: &Ui,
    icons: &mut Icons,
    name: &str,
    label: &str,
    fallback: &str,
) -> egui::Button<'static> {
    let Some(tex) = icons.texture(ui.ctx(), name, ui.visuals().text_color()) else {
        return egui::Button::new(fallback);
    };
    let image = egui::Image::from_texture((tex.id(), Vec2::splat(16.)));
    if label.is_empty() {
        egui::Button::image(image)
    } else {
        egui::Button::image_and_text(image, label)
    }
}
fn tool(ui: &mut Ui, icons: &mut Icons, name: &str, title: &str, active: bool, sz: f32) -> bool {
    let c = ui.visuals().text_color();
    let Some(t) = icons.texture(ui.ctx(), name, c) else {
        return ui.button(title).clicked();
    };
    let img = egui::Image::from_texture((
        t.id(),
        Vec2::splat(if sz >= 48. {
            24.
        } else if sz >= 40. {
            21.
        } else {
            18.
        }),
    ));
    ui.add_sized(
        [sz, sz],
        egui::Button::image(img)
            .frame_when_inactive(active)
            .selected(active),
    )
    .on_hover_text(title)
    .clicked()
}
fn tex_index(g: &media::Graphic, elapsed: f64) -> (usize, Option<Duration>) {
    if g.frames.len() <= 1 {
        return (0, None);
    }
    let total: f64 = g.frames.iter().map(|f| f.delay.as_secs_f64()).sum();
    if total <= 0. || g.loops.is_some_and(|n| elapsed >= total * n as f64) {
        return (g.frames.len() - 1, None);
    }
    let mut left = elapsed.rem_euclid(total);
    for (i, f) in g.frames.iter().enumerate() {
        let wait = f.delay.as_secs_f64();
        if left < wait {
            return (i, Some(Duration::from_secs_f64(wait - left)));
        }
        left -= wait;
    }
    (0, Some(g.frames[0].delay))
}
fn committed_text(event: &egui::Event) -> Option<&str> {
    match event {
        egui::Event::Text(text) | egui::Event::Ime(egui::ImeEvent::Commit(text)) => Some(text),
        _ => None,
    }
}

fn prefer_unicode_input(events: &mut Vec<egui::Event>) {
    // A remapped/compose key can send a physical key fallback as well as the
    // actual character. Don't let that fallback run a map or editor command.
    let mut i = 1;
    while i < events.len() {
        let text = match &events[i] {
            egui::Event::Text(text) => !text.is_ascii() && !text.trim().is_empty(),
            egui::Event::Ime(egui::ImeEvent::Commit(text)) => !text.trim().is_empty(),
            _ => false,
        };
        if text
            && matches!(&events[i - 1], egui::Event::Key { pressed: true, modifiers, .. }
            if !(modifiers.command || modifiers.ctrl || modifiers.mac_cmd))
        {
            events.remove(i - 1);
        } else {
            i += 1;
        }
    }
}

fn take_initial_text(events: &mut Vec<egui::Event>) -> Option<String> {
    let text: String = events.iter().filter_map(committed_text).collect();
    if text.trim().is_empty() {
        return None;
    }
    events.retain(|e| committed_text(e).is_none());
    Some(text)
}

#[test]
fn typing_starts_with_the_entire_input_batch() {
    let mut events = vec![
        egui::Event::Text("A".into()),
        egui::Event::Text("lph".into()),
        egui::Event::Text("aβ".into()),
        egui::Event::Copy,
    ];
    assert_eq!(take_initial_text(&mut events).as_deref(), Some("Alphaβ"));
    assert!(matches!(events.as_slice(), [egui::Event::Copy]));
}

#[test]
fn remapped_character_or_ime_commit_wins_over_the_physical_key() {
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    let mut events = vec![
        key(Key::Backspace, egui::Modifiers::NONE),
        egui::Event::Text("™".into()),
        key(Key::Enter, egui::Modifiers::NONE),
        egui::Event::Ime(egui::ImeEvent::Commit("©".into())),
        key(Key::B, egui::Modifiers::COMMAND),
    ];
    prefer_unicode_input(&mut events);
    assert_eq!(take_initial_text(&mut events).as_deref(), Some("™©"));
    assert_eq!(events, [key(Key::B, egui::Modifiers::COMMAND)]);
}

fn topic_font(
    doc: &Document,
    t: &document::Topic,
    map_family: &egui::FontFamily,
) -> egui::FontFamily {
    if canvas::style(doc, t, "family").is_some_and(|v| v == "mono") {
        egui::FontFamily::Monospace
    } else {
        map_family.clone()
    }
}
struct TitleLink {
    chars: std::ops::Range<usize>,
    url: std::sync::Arc<str>,
}

fn title_link_at<'a>(
    galley: &egui::Galley,
    links: &'a [TitleLink],
    point: Pos2,
) -> Option<&'a str> {
    let mut offset = 0;
    for row in &galley.rows {
        if row.rect().contains(point) {
            let point = point - row.pos.to_vec2();
            if let Some(glyph) = row
                .glyphs
                .iter()
                .position(|g| g.advance_width > 0. && g.logical_rect().contains(point))
            {
                let index = offset + glyph;
                let next = links.partition_point(|span| span.chars.end <= index);
                return links
                    .get(next)
                    .filter(|span| span.chars.contains(&index))
                    .map(|span| span.url.as_ref());
            }
        }
        offset += row.char_count_including_newline().0;
    }
    None
}

fn title_format(
    doc: &Document,
    t: &document::Topic,
    family: &egui::FontFamily,
    sz: f32,
    c: Color32,
    style: crate::inline::Style,
    link: bool,
    math: bool,
    bold_weight: Option<f32>,
) -> egui::TextFormat {
    let on = |key| canvas::style(doc, t, key).is_some_and(|v| v == true);
    let bold = style.bold || on("bold");
    let mono = style.code || *family == egui::FontFamily::Monospace;
    let weight = bold_weight.filter(|_| bold && !mono);
    let family = if bold && weight.is_none() {
        crate::map_font::bold_family(mono)
    } else if mono {
        egui::FontFamily::Monospace
    } else {
        family.clone()
    };
    let mut format = egui::TextFormat {
        font_id: FontId::new(if mono { sz * 0.95 } else { sz }, family),
        color: c,
        italics: style.italic || math || on("italic"),
        ..Default::default()
    };
    if let Some(weight) = weight {
        format.coords.push(b"wght", weight);
    }
    if style.strike || on("strike") {
        format.strikethrough = Stroke::new(1., c);
    }
    if link || style.underline || on("underline") {
        format.underline = Stroke::new(1., c);
    }
    if style.code {
        format.background = Color32::from_black_alpha(16);
    } else if on("highlight") {
        format.background = Color32::from_rgb(255, 231, 134);
    }
    crate::markup::apply(style, &mut format, sz / canvas::text_size(doc, t));
    format
}

fn math_text_job(text: &str, format: egui::TextFormat) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::single_section(text.to_owned(), format);
    job.keep_trailing_whitespace = true;
    job
}

fn title_galley(
    p: &egui::Painter,
    text: &str,
    sz: f32,
    c: Color32,
    width: f32,
    doc: &Document,
    t: &document::Topic,
    family: &egui::FontFamily,
    bold_weight: Option<f32>,
) -> (std::sync::Arc<egui::Galley>, Vec<TitleLink>) {
    let align = match canvas::style(doc, t, "align").and_then(Value::as_str) {
        Some("left") => egui::Align::LEFT,
        Some("right") => egui::Align::RIGHT,
        _ => egui::Align::Center,
    };
    let style = markdown::TopicStyle {
        doc,
        topic: t,
        family,
        bold_weight,
        color: c,
    };
    title_spans(
        p,
        crate::inline::spans(text),
        text,
        sz,
        width,
        align,
        &style,
        false,
    )
}

fn title_spans<'a>(
    p: &egui::Painter,
    spans: impl IntoIterator<Item = crate::inline::Span<'a>>,
    fallback: &str,
    sz: f32,
    width: f32,
    align: egui::Align,
    style: &markdown::TopicStyle<'_>,
    strong: bool,
) -> (std::sync::Arc<egui::Galley>, Vec<TitleLink>) {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    job.halign = align;
    let mut links: Vec<TitleLink> = Vec::new();
    let mut chars = 0;
    for mut span in spans {
        span.style.bold |= strong;
        let end = chars + span.text.chars().count();
        let format = title_format(
            style.doc,
            style.topic,
            style.family,
            sz,
            style.color,
            span.style,
            span.link.is_some(),
            span.math.is_some(),
            style.bold_weight,
        );
        if let Some(url) = span.link
            && chars < end
        {
            if let Some(previous) = links.last_mut()
                && previous.chars.end == chars
                && previous.url == url
            {
                previous.chars.end = end;
            } else {
                links.push(TitleLink {
                    chars: chars..end,
                    url,
                });
            }
        }
        job.append(&span.text, 0., format);
        chars = end;
    }
    if job.text.is_empty() {
        job.append(
            fallback,
            0.,
            egui::TextFormat::simple(FontId::new(sz, style.family.clone()), style.color),
        );
    }
    (p.layout_job(job), links)
}
#[cfg(test)]
#[test]
fn inline_title_links_hit_wrapped_unicode_text_and_keep_formatting() {
    let ctx = egui::Context::default();
    let doc = Document::new();
    ctx.set_fonts(crate::map_font::base_definitions());
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let (gal, links) = title_galley(
            ui.painter(),
            "[**α long linked word ω**](#first) T\n[*β*](#second) S",
            16.,
            Color32::BLACK,
            82.,
            &doc,
            &doc.topics[0],
            &egui::FontFamily::Proportional,
            None,
        );
        let point = |ch| {
            gal.rows
                .iter()
                .find_map(|row| {
                    row.glyphs
                        .iter()
                        .find(|g| g.chr == ch)
                        .map(|glyph| glyph.logical_rect().center() + row.pos.to_vec2())
                })
                .unwrap()
        };
        assert_ne!(point('α').y, point('ω').y);
        assert_eq!(title_link_at(&gal, &links, point('α')), Some("#first"));
        assert_eq!(title_link_at(&gal, &links, point('ω')), Some("#first"));
        assert_eq!(title_link_at(&gal, &links, point('β')), Some("#second"));
        assert_eq!(title_link_at(&gal, &links, point('T')), None);
        assert_eq!(title_link_at(&gal, &links, point('S')), None);
        assert_eq!(title_link_at(&gal, &links, pos2(-200., 4.)), None);
        let format = |ch| {
            &gal.job
                .sections
                .iter()
                .find(|section| {
                    gal.job.text[section.byte_range.start.0..section.byte_range.end.0].contains(ch)
                })
                .unwrap()
                .format
        };
        assert_eq!(
            format('α').font_id.family,
            crate::map_font::bold_family(false)
        );
        assert_eq!(format('T').font_id.family, egui::FontFamily::Proportional);
        assert!(format('β').italics);
        assert_ne!(format('β').underline, Stroke::NONE);
        assert_eq!(format('T').underline, Stroke::NONE);
    });
    output.textures_delta.clear();
}

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_os = "android"))]
mod api;
#[cfg(not(target_os = "android"))]
mod api_http;
mod arrangement;
#[cfg(not(target_os = "android"))]
mod autosave;
mod book;
mod branches;
mod clip_packet;
#[cfg(not(target_os = "android"))]
mod clipboard;
mod collection;
mod commands;
use commands::Panel;
#[cfg(not(target_os = "android"))]
mod desktop;
mod drawings;
#[cfg(target_os = "linux")]
mod filetypes;
mod fonts;
mod images;
mod markdown;
mod markdown_keys;
mod math_edit;
mod placement;
mod playback;
mod preferences;
#[cfg(not(target_os = "android"))]
mod print;
use placement::{DropZone, Placement};
#[cfg(target_os = "linux")]
mod wayland;
#[derive(PartialEq)]
struct SceneKey {
    rect: Rect,
    pan: Vec2,
    zoom: f32,
    ppp: f32,
    dark: bool,
}
mod google;
mod graph;
mod keys;
mod levels;
mod outline;
mod recent;
mod settings;
mod structure;
mod table;
mod tabs;
mod tasks;
mod themes;
mod tools;
mod touch;
#[cfg(not(target_os = "android"))]
mod update;
#[cfg(target_os = "linux")]
pub(crate) use update::restart_appimage;
mod writer;
use images::Asset;
pub struct BigThoughts {
    #[cfg(not(target_os = "android"))]
    api: preferences::LocalApi,
    preferences: preferences::Preferences,
    #[cfg(target_os = "linux")]
    wayland: Option<wayland::Receiver>,
    scene_cache: Option<(SceneKey, egui::TextureId)>,
    keys: keys::Keys,
    writer: Option<writer::Writer>,
    math: writer::MathCache,
    drawings: drawings::Cache,
    markup_help: bool,
    #[cfg(not(target_os = "android"))]
    updater: update::Updater,
    #[cfg(not(target_os = "android"))]
    autosave: autosave::Autosave,
    recent: recent::Recent,
    tools: tools::Tools,
    touch_menu: Option<touch::Menu>,
    taps: Option<touch::Taps>,
    touch_ime: Option<egui::output::IMEOutput>,
    graph_motion: Option<graph::Motion>,
    packages: tools::Packages,
    overlay: Option<commands::Overlay>,
    show: Option<commands::Show>,
    extra: HashSet<String>,
    clip: Option<branches::Clip>,
    connector_focus: bool,
    drop_pos: Option<Pos2>,
    paste_placement: Option<(Placement, std::time::Instant)>,
    resize: Option<(usize, f32)>,
    layout_cache: Option<(usize, std::sync::Arc<Layout>)>,
    #[cfg(not(target_os = "android"))]
    sync: desktop::SyncUi,
    #[cfg(target_os = "android")]
    saf: android::Saf,
    #[cfg(target_os = "android")]
    share: android::Share,
    #[cfg(target_os = "android")]
    pub(crate) activity: Option<android_activity::AndroidApp>,
    work: Workspace,
    tabs: tabs::Tabs,
    drive: google::Drive,
    page_history: HashMap<String, book::History>,
    page_rename: Option<(usize, String)>,
    page_delete: Option<String>,
    page_tab_focus: Option<(egui::Id, String)>,
    jump_source: Option<book::LinkSource>,
    summary: Option<(std::time::Instant, book::Stats)>,
    #[cfg(not(target_os = "android"))]
    print_job: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    #[cfg(not(target_os = "android"))]
    picker: crate::picker::Picker,
    caption: String,
    selected: usize,
    focus: usize,
    view: View,
    dock: Option<Dock>,
    outline_active: bool,
    dark: bool,
    gpu: Option<GpuCanvas>,
    gpu_failed: bool,
    icons: Icons,
    graphics: images::Cache,
    player: playback::Player,
    viewer: Option<images::Viewer>,
    fonts: fonts::Fonts,
    playing: HashMap<String, Play>,
    draft: Option<Draft>,
    collection: collection::State,
    undo: Vec<book::Edit>,
    redo: Vec<book::Edit>,
    notice: Option<String>,
    pending: Option<Action>,
    closing: bool,
    query: String,
    source: String,
    files: Vec<(PathBuf, String)>,
    vectors: HashMap<PathBuf, egui::TextureHandle>,
    vector_collection: images::Collection,
    clipart_category: crate::clipart::Category,
    drag: Option<Drag>,
    pinching: bool,
    last_touch: f64,
    link_from: Option<usize>,
    reduced: bool,
    style_tab: usize,
    level: usize,
    reveal: bool,
}
impl BigThoughts {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        #[cfg(target_os = "windows")]
        let mut notice = update::startup_update_status();
        #[cfg(not(target_os = "windows"))]
        let mut notice = None;
        let startup = std::env::args_os().nth(1).map(PathBuf::from);
        let new_map_window = startup.as_deref() == Some(Path::new("--new-map-window"));
        let new_window = new_map_window || startup.as_deref() == Some(Path::new("--new-window"));
        let recent = recent::Recent::load();
        let work = Workspace::fresh(Document::new()).expect("working folder");
        #[cfg(not(target_os = "android"))]
        let api = {
            let (api, error) = preferences::LocalApi::load(&cc.egui_ctx, !new_window);
            if let Some(error) = error {
                notice = Some(format!("Local API: {error}"));
            }
            api
        };
        let mut app = Self {
            #[cfg(not(target_os = "android"))]
            api,
            preferences: Default::default(),
            tabs: tabs::Tabs::new(work.clone(), !new_window),
            drive: Default::default(),
            work,
            page_history: Default::default(),
            page_rename: None,
            page_delete: None,
            page_tab_focus: None,
            jump_source: None,
            summary: None,
            #[cfg(not(target_os = "android"))]
            print_job: None,
            #[cfg(not(target_os = "android"))]
            picker: crate::picker::Picker::new(cc),
            caption: String::new(),
            #[cfg(not(target_os = "android"))]
            sync: Default::default(),
            #[cfg(target_os = "android")]
            saf: Default::default(),
            #[cfg(target_os = "android")]
            share: Default::default(),
            #[cfg(target_os = "android")]
            activity: None,
            selected: 0,
            focus: 0,
            view: View::default(),
            dock: None,
            outline_active: false,
            dark: false,
            gpu: None,
            gpu_failed: false,
            icons: Icons::new(),
            graphics: Default::default(),
            player: Default::default(),
            viewer: None,
            fonts: Default::default(),
            #[cfg(target_os = "linux")]
            wayland: wayland::Receiver::new(cc),
            scene_cache: None,
            keys: keys::Keys::load(),
            writer: None,
            math: Default::default(),
            drawings: Default::default(),
            markup_help: false,
            #[cfg(not(target_os = "android"))]
            updater: Default::default(),
            #[cfg(not(target_os = "android"))]
            autosave: autosave::Autosave::load(),
            recent,
            tools: Default::default(),
            touch_menu: None,
            taps: None,
            touch_ime: None,
            graph_motion: None,
            packages: tools::Packages::load(cc.egui_ctx.clone()),
            overlay: None,
            show: None,
            extra: HashSet::new(),
            clip: None,
            connector_focus: false,
            drop_pos: None,
            paste_placement: None,
            resize: None,
            layout_cache: None,
            playing: HashMap::new(),
            draft: None,
            collection: Default::default(),
            undo: vec![],
            redo: vec![],
            notice,
            pending: None,
            closing: false,
            query: String::new(),
            source: String::new(),
            files: media::vectors(),
            vectors: HashMap::new(),
            vector_collection: Default::default(),
            clipart_category: Default::default(),
            drag: None,
            pinching: false,
            last_touch: -5.,
            link_from: None,
            reduced: false,
            style_tab: 0,
            level: 1,
            reveal: false,
        };
        if let Some(n) = app.work.notice.take().filter(|s| !s.is_empty()) {
            app.notice = Some(n);
        }
        cc.egui_ctx.set_fonts(crate::map_font::base_definitions());
        cc.egui_ctx.options_mut(|o| {
            o.zoom_with_keyboard = false;
            if cfg!(target_os = "android") {
                o.input_options.max_click_duration = 0.5;
                o.input_options.max_click_dist = 10.;
            }
        });
        app.restore_view(&cc.egui_ctx);
        if new_map_window {
            app.new_map(&cc.egui_ctx);
        } else if let Some(path) = startup.filter(|_| !new_window) {
            app.open_map_tab(path, &cc.egui_ctx);
        }
        #[cfg(not(target_os = "android"))]
        app.updater.check(&cc.egui_ctx, true);
        #[cfg(target_os = "linux")]
        std::thread::spawn(filetypes::register_bundled);
        app
    }
    fn dark_appearance(&self) -> bool {
        canvas::dark_appearance(&self.work.doc, self.dark)
    }
    fn appearance_color(&self, key: &str, fallback: fn(bool) -> Color32) -> Color32 {
        canvas::themed_color(&self.work.doc, key)
            .unwrap_or_else(|| fallback(self.dark_appearance()))
    }
    fn theme(&self, ctx: &egui::Context) {
        let dark = self.dark_appearance();
        let ink = self.appearance_color("ink", tone);
        let surface = self.appearance_color("surface", chrome);
        let highlight = self.appearance_color("accent", accent);
        let mut v = if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        v.override_text_color = Some(ink);
        v.panel_fill = surface;
        v.window_fill = surface;
        v.selection.bg_fill = if canvas::themed_color(&self.work.doc, "surface").is_some() {
            v.extreme_bg_color = canvas::background(&self.work.doc, dark);
            v.faint_bg_color = canvas::mix(surface, ink, 0.95);
            canvas::mix(surface, highlight, 0.74)
        } else if dark {
            Color32::from_rgb(54, 83, 73)
        } else {
            Color32::from_rgb(189, 216, 204)
        };
        v.selection.stroke = Stroke::new(1., highlight);
        v.widgets.inactive.weak_bg_fill = canvas::mix(surface, ink, 0.93);
        v.widgets.hovered.weak_bg_fill = canvas::mix(surface, highlight, 0.86);
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1., canvas::mix(surface, ink, 0.82));
        ctx.set_visuals(v);
        ctx.global_style_mut(|s| {
            for style in [egui::TextStyle::Body, egui::TextStyle::Button] {
                s.text_styles.insert(style, FontId::proportional(14.));
            }
            s.text_styles
                .insert(egui::TextStyle::Heading, FontId::proportional(17.));
            s.spacing.button_padding = vec2(7., 4.);
            if cfg!(target_os = "android") {
                s.spacing.interact_size.y = 40.;
                s.spacing.button_padding = vec2(8., 6.);
            }
            s.spacing.item_spacing = vec2(7., 5.);
        });
    }
    fn mark_dirty(&mut self) {
        self.work.dirty = true;
        if self.drive.open {
            self.drive.edited_during_save = true;
        }
        if let Some(d) = &mut self.work.drive {
            d.edited();
        }
        self.summary = None;
        #[cfg(not(target_os = "android"))]
        self.autosave.edited();
    }
    fn autosave_busy(&self) -> bool {
        if self.work.drive.as_ref().is_some_and(|d| d.uploading) {
            return true;
        }
        #[cfg(not(target_os = "android"))]
        {
            self.autosave.busy()
        }
        #[cfg(target_os = "android")]
        {
            false
        }
    }
    fn push_undo(&mut self, entry: book::Edit) {
        // Bound history even when every edit changes the entire page.
        let max_steps = (120_000 / self.work.doc.topics.len().max(1)).clamp(4, 60);
        while self.undo.len() >= max_steps {
            self.undo.remove(0);
        }
        self.undo.push(entry);
    }
    fn snapshot(&mut self) {
        self.work.doc.pin_branch_colors();
        self.extra.clear();
        self.layout_cache = None;
        let previous = self.undo.iter().rev().find_map(|edit| match edit {
            book::Edit::Topic(snapshot, ..) => Some(snapshot),
            _ => None,
        });
        self.push_undo(book::Edit::Topic(
            book::Snapshot::capture(&self.work.doc, previous),
            self.selected,
            self.focus,
        ));
        self.redo.clear();
        self.mark_dirty();
        #[cfg(not(target_os = "android"))]
        self.sync.status.clear();
    }
    fn history(&mut self, ctx: &egui::Context, redo: bool) {
        self.extra.clear();
        // Store the actual title, not the empty placeholder created by add().
        self.commit();
        self.layout_cache = None;
        let entry = if redo {
            self.redo.pop()
        } else {
            self.undo.pop()
        };
        match entry {
            Some(book::Edit::Topic(snapshot, i, focus)) => {
                let before = book::Edit::Topic(
                    book::Snapshot::capture(&self.work.doc, Some(&snapshot)),
                    self.selected,
                    self.focus,
                );
                self.work.doc = snapshot.restore();
                self.work.pages.prune_missing_jumps(&mut self.work.doc);
                if redo {
                    self.undo.push(before);
                } else {
                    self.redo.push(before);
                }
                self.selected = i.min(self.work.doc.topics.len() - 1);
                self.focus = focus.min(self.work.doc.topics.len() - 1);
                self.reveal = true;
                self.drag = None;
                self.resize = None;
                self.link_from = None;
                self.mark_dirty();
                self.theme(ctx);
            }
            Some(book::Edit::CreatedPage { id, previous }) => {
                self.undo_page_creation(&id, &previous, ctx)
            }
            Some(book::Edit::RestorePage(page)) => self.restore_removed_page(page, true, ctx),
            Some(book::Edit::DeletedPage(page)) => self.restore_removed_page(page, false, ctx),
            Some(book::Edit::DeletePageAgain(id)) => self.delete_page(&id, true, ctx),
            None => {}
        }
    }
    fn action(&mut self, a: Action, ctx: &egui::Context) {
        let leaving = !matches!(&a, Action::New | Action::Open(_));
        #[cfg(target_os = "android")]
        let leaving = leaving && !matches!(&a, Action::Browse);
        if leaving {
            self.finish_writer();
            self.commit();
            let wait = if matches!(&a, Action::CloseTab) {
                self.work.dirty || self.autosave_busy()
            } else {
                self.select_tab_needing_save(ctx)
            };
            if wait {
                self.pending = Some(a);
                return;
            }
        }
        self.execute(a, ctx);
    }
    fn execute(&mut self, a: Action, ctx: &egui::Context) {
        match a {
            Action::New => self.new_map(ctx),
            Action::Open(path) => self.open_map_tab(path, ctx),
            Action::CloseTab => self.close_map_tab(ctx),
            Action::CloseAllTabs => self.clear_map_tabs(),
            #[cfg(target_os = "android")]
            Action::Browse => {
                self.request_document(1);
                return;
            }
            #[cfg(not(target_os = "android"))]
            Action::ApplyUpdate => {
                self.persist_tabs();
                let map = (self.tabs.editing() && !self.work.unsaved && self.work.drive.is_none())
                    .then(|| self.work.destination().to_owned());
                if let Err(e) = self.updater.apply(map) {
                    self.notice = Some(format!("Update: {e}"));
                } else {
                    self.closing = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                return;
            }
            Action::Quit => {
                self.persist_tabs();
                self.closing = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
    fn load_result(&mut self, res: Result<Workspace, String>, ctx: &egui::Context) {
        match res {
            Ok(mut work) => {
                if !self.mark_tab_active(ctx) {
                    return;
                }
                if let Some(binding) = &work.drive {
                    self.recent.drive(binding);
                }
                self.notice = work.notice.take().filter(|s| !s.is_empty());
                self.work = work;
                self.collection = Default::default();
                self.refresh_tab_path();
                self.summary = None;
                self.page_history.clear();
                self.jump_source = None;
                #[cfg(not(target_os = "android"))]
                self.autosave.rearm();
                self.outline_active = false;
                self.extra.clear();
                self.overlay = None;
                self.tools = Default::default();
                self.show = None;
                self.layout_cache = None;
                #[cfg(not(target_os = "android"))]
                self.sync.status.clear();
                self.restore_view(ctx);
                self.dock = None;
                self.undo.clear();
                self.redo.clear();
                self.draft = None;
                self.graphics.clear();
                self.playing.clear();
                self.drag = None;
                self.link_from = None;
            }
            Err(e) => self.notice = Some(e),
        }
    }
    fn commit(&mut self) {
        if self.draft.is_some() {
            self.layout_cache = None;
        }
        if let Some(d) = self.draft.take()
            && d.index < self.work.doc.topics.len()
        {
            if !d.created && self.work.doc.topics[d.index].title != d.text {
                self.snapshot();
            }
            self.work.doc.topics[d.index].title = d.text;
        }
    }
    fn edit(&mut self) {
        self.commit();
        self.reveal = true;
        self.draft = Some(Draft {
            index: self.selected,
            table: table::Sheet::parse(&self.work.doc.topics[self.selected].title),
            text: self.work.doc.topics[self.selected].title.clone(),
            begin: true,
            created: false,
        });
    }
    fn add(&mut self, child: bool, before: bool) {
        if let Some(root) = self.graph_root(self.selected)
            && (root != self.selected || child)
        {
            self.graph_node(
                root,
                None,
                (child && self.selected != root).then_some(self.selected),
            );
            return;
        }
        self.commit();
        self.reveal = true;
        self.snapshot();
        let i = self.selected;
        let t = &mut self.work.doc.topics[i];
        let child = child || t.depth == 0 || self.focus == i;
        let depth = t.depth + usize::from(child);
        if child {
            t.fields.remove("folded");
        }
        let at = if before && !child {
            i
        } else {
            self.work.doc.branch_end(i)
        };
        self.selected = self.work.doc.insert(at, depth, "");
        self.new_branch_side(i, at);
        self.draft = Some(Draft {
            table: None,
            index: at,
            text: String::new(),
            begin: true,
            created: true,
        });
        self.link_from = None;
    }
    fn delete(&mut self) {
        self.commit();
        self.remove_selected();
        self.link_from = None;
    }
    fn fold(&mut self, i: usize) {
        if !self.is_selected(i) {
            self.select(i);
        }
        let d = &self.work.doc;
        let branches: Vec<_> = self
            .selected_indices()
            .into_iter()
            .filter(|&j| d.branch_end(j) > j + 1 || d.topics[j].collection() || d.topics[j].graph())
            .collect();
        if branches.is_empty() {
            return;
        }
        let folded = !d.topics[i].folded();
        self.snapshot_selection();
        for j in branches {
            self.work.doc.topics[j]
                .fields
                .insert("folded".into(), json!(folded));
        }
    }
    fn select(&mut self, i: usize) {
        self.select_more(i, false);
    }
    fn select_more(&mut self, i: usize, extend: bool) {
        if self.selected != i {
            self.connector_focus = false;
            self.commit();
        }
        if let Some(start) = self.link_from.take()
            && start != i
            && start < self.work.doc.topics.len()
        {
            let sources = if start == self.selected {
                self.selected_indices()
            } else {
                vec![start]
            };
            self.snapshot();
            let graph = self.work.doc.graph_owner(i);
            for source in sources.into_iter().filter(|&j| j != i) {
                if let Some(root) = graph
                    && self.work.doc.graph_owner(source) == graph
                {
                    self.graph_edge(root, source, i);
                    continue;
                }
                let t = &self.work.doc.topics;
                self.work.doc.links.push(json!({"id":format!("r{:016x}",getrandom::u64().unwrap_or(self.work.doc.links.len() as u64)),"from":t[source].id(),"to":t[i].id(),"end":"arrow"}));
            }
        } else if extend && i != self.selected {
            self.extra.remove(self.work.doc.topics[i].id());
            self.extra
                .insert(self.work.doc.topics[self.selected].id().to_owned());
        } else {
            self.extra.clear();
        }
        self.selected = i;
    }
    fn dock(&mut self, d: Dock) {
        self.commit();
        self.dock = if self.dock == Some(d) { None } else { Some(d) };
        self.outline_active = self.dock == Some(Dock::Outline);
        if d == Dock::Source {
            self.reload_source();
        }
    }
    fn reload_source(&mut self) {
        self.store_view();
        match crate::records::encode_project(&self.work.doc, self.work.manifest.as_ref()) {
            Ok(s) => self.source = s,
            Err(e) => self.notice = Some(e),
        }
    }
    fn save(&mut self, as_new: bool) {
        #[cfg(not(target_os = "android"))]
        if self.autosave.busy() {
            self.autosave.queued_save = Some(as_new || self.autosave.queued_save == Some(true));
            return;
        }
        if !self.tabs.editing() {
            return;
        }
        self.commit();
        self.store_view();
        if !as_new && let Some(d) = &mut self.work.drive {
            if d.conflict {
                self.notice = Some(crate::drive::CONFLICT.into());
                self.pending = None;
            } else {
                d.next = std::time::Instant::now();
                d.error = None;
            }
            return;
        }
        let res = if cfg!(target_os = "android") || as_new || self.work.unsaved {
            #[cfg(not(target_os = "android"))]
            {
                match self.picker.destination(&self.work) {
                    Ok(Some(dest)) => self.work.save_as(&dest),
                    Ok(None) => return,
                    Err(e) => Err(e),
                }
            }
            #[cfg(target_os = "android")]
            {
                self.request_document(2);
                return;
            }
        } else {
            self.work.save()
        };
        if let Err(e) = res {
            self.notice = Some(e);
        } else {
            #[cfg(not(target_os = "android"))]
            {
                self.autosave.rearm();
                self.recent.remember(self.work.reopen_path());
            }
            self.summary = None;
            self.refresh_tab_path();
            self.graphics.clear();
        }
    }
    fn pick(&mut self, ctx: &egui::Context, folder: bool) {
        #[cfg(not(target_os = "android"))]
        {
            let path = self.picker.open(&self.work, folder);
            if let Some(p) = path {
                self.action(Action::Open(p), ctx);
            }
        }
        #[cfg(target_os = "android")]
        {
            let _ = folder;
            self.action(Action::Browse, ctx);
        }
    }
    fn attach(&mut self, path: &Path, graphic: bool) -> Result<(), String> {
        let b = media::read_file(path, media::MAX_FILE)?;
        let name = path
            .file_name()
            .and_then(|x| x.to_str())
            .unwrap_or("attachment.bin");
        let rel = media::copy_into(&self.work.path, name, &b)?;
        self.snapshot_selection();
        for i in self.selected_indices() {
            if graphic {
                self.work.doc.topics[i]
                    .fields
                    .insert("graphic".into(), json!(rel));
            } else {
                self.work.doc.attach(i, rel.clone());
            }
        }
        Ok(())
    }
    fn pick_attach(&mut self, graphic: bool) {
        #[cfg(not(target_os = "android"))]
        {
            let picker = self.picker.dialog(if graphic {
                "Insert image"
            } else {
                "Attach files"
            });
            let picker = if graphic {
                picker.add_filter("Graphics", &["png", "jpg", "jpeg", "gif", "svg", "webp"])
            } else {
                picker
            };
            let files = if graphic {
                picker.pick_file().map(|p| vec![p])
            } else {
                picker.pick_files()
            };
            for path in files.unwrap_or_default() {
                if let Err(e) = self.attach(&path, graphic) {
                    self.notice = Some(e);
                    break;
                }
            }
        }
        #[cfg(target_os = "android")]
        {
            self.request_document(if graphic { 4 } else { 3 });
        }
    }
    fn open_attachment(&mut self, relative: &str) {
        let r: Result<(), String> =
            document::resolve_media(&self.work.path, relative).and_then(|p| {
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if !matches!(
                    ext.as_str(),
                    "csv"
                        | "txt"
                        | "pdf"
                        | "doc"
                        | "docx"
                        | "odt"
                        | "xls"
                        | "xlsx"
                        | "ods"
                        | "ppt"
                        | "pptx"
                        | "png"
                        | "jpg"
                        | "gif"
                        | "jpeg"
                        | "webp"
                        | "mp3"
                        | "flac"
                        | "oga"
                        | "ogg"
                        | "opus"
                        | "webm"
                        | "wav"
                        | "mp4"
                        | "md"
                        | "rtf"
                        | "epub"
                        | "zip"
                ) {
                    return Err("No safe direct opener for this file type".into());
                }
                #[cfg(not(target_os = "android"))]
                {
                    open::that_detached(p).map_err(|e| e.to_string())
                }
                #[cfg(target_os = "android")]
                {
                    Err("Android external open is not yet available".into())
                }
            });
        if let Err(e) = r {
            self.notice = Some(e);
        }
    }
    fn queue_paste(&mut self, ctx: &egui::Context, placement: Placement) {
        self.paste_placement = placement
            .sibling()
            .then(|| (placement, std::time::Instant::now()));
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }
    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.pending.is_some()
            || self.notice.is_some()
            || self.page_rename.is_some()
            || self.collection.modal()
            || self.page_delete.is_some()
            || self.preferences.open
            || self.drive.open
            || self.touch_menu.is_some()
            || self.markup_help
        {
            return;
        }
        if self.writer.is_some() {
            if let Some(
                command @ ("New"
                | "Open"
                | "New tab"
                | "Close tab"
                | "Close all tabs"
                | "New window"
                | "New window with map"
                | "New page"
                | "Print"),
            ) = self.keys.command(ctx)
            {
                self.finish_writer();
                self.run_command(ctx, command);
            }
            return;
        }
        if self.keys.open
            || self.overlay.is_some()
            || self.show.is_some()
            || self.tools.open.is_some()
        {
            return;
        }
        if !self.tabs.editing() {
            if let Some(
                name @ ("New"
                | "Open"
                | "New tab"
                | "Close tab"
                | "Close all tabs"
                | "New window"
                | "New window with map"
                | "Shortcuts"),
            ) = self.keys.command(ctx)
            {
                self.run_command(ctx, name);
            }
            return;
        }
        if self.jump_source.is_some()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.jump_source = None;
            return;
        }
        if self.draft.is_some() && self.paste_editor_image(ctx) {
            return;
        }
        if self.draft.is_none() && !ctx.text_edit_focused() {
            if self.page_tab_delete(ctx) {
                return;
            }
            let event = ctx.input(|i| {
                i.events
                    .iter()
                    .find(|e| {
                        matches!(
                            e,
                            egui::Event::Cut
                                | egui::Event::Copy
                                | egui::Event::Paste(_)
                                | egui::Event::PasteImage(_)
                        )
                    })
                    .cloned()
            });
            // The platform sends clipboard data in a later pass; keep the placement
            // until the event arrives, not just until the next UI pass.
            let paste = if matches!(
                &event,
                Some(egui::Event::Paste(_) | egui::Event::PasteImage(_))
            ) {
                self.paste_placement
                    .take()
                    .filter(|(_, at)| at.elapsed() < Duration::from_secs(2))
                    .map(|(placement, _)| placement)
                    .unwrap_or_default()
            } else {
                Placement::Child
            };
            match event {
                Some(egui::Event::Copy) => return self.copy_branches(ctx, "Copy"),
                Some(egui::Event::Cut) => return self.copy_branches(ctx, "Cut"),
                Some(egui::Event::Paste(s)) if media::svg_markup(&s) => {
                    return self.paste_image_data(ctx, s.as_bytes(), "svg", Some(paste));
                }
                Some(egui::Event::Paste(s)) if !paste.sibling() && self.selected_cell() => {
                    return self.paste_cell(&s);
                }
                Some(egui::Event::Paste(s)) => return self.paste_branches(&s, paste),
                Some(egui::Event::PasteImage(image)) => {
                    return self.paste_image(ctx, &image, Some(paste));
                }
                _ => {}
            }
        }
        if self.collection_keys(ctx, self.keys.command(ctx)) {
            return;
        }
        if self.draft.is_none() && ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.link_from.take().is_none() && self.jump_source.take().is_none() {
                self.extra.clear();
                self.dock = None;
                if self.focus != 0 {
                    self.view.fit = true;
                }
                self.focus = 0;
            }
            return;
        }
        let command = self.keys.command(ctx);
        if self.outline_command(ctx, command) {
            return;
        }
        let Some(command) = command else {
            if self.draft.is_none()
                && !ctx.text_edit_focused()
                && let Some(text) = ctx.input_mut(|i| take_initial_text(&mut i.events))
            {
                self.edit();
                if let Some(d) = &mut self.draft {
                    d.table = table::Sheet::parse(&text);
                    d.text = text;
                    self.layout_cache = None;
                }
            }
            return;
        };
        if command == "Edit document" {
            self.open_writer(ctx);
            return;
        }
        if self.draft.is_some()
            && command == "Child"
            && ctx.input(|i| i.key_pressed(Key::Tab) || i.modifiers.command)
        {
            self.add(true, false);
            return;
        }
        if command == "New line" {
            if self.draft.is_none() && !ctx.text_edit_focused() {
                self.edit();
                if let Some(d) = &mut self.draft {
                    d.text.push('\n');
                }
                self.layout_cache = None;
            }
            // An active multiline editor inserts the break at its cursor.
            return;
        }
        if self.draft.is_some()
            && command == "Sibling before"
            && ctx.input(|i| i.key_pressed(Key::Enter) || i.modifiers.command)
        {
            self.add(false, true);
            return;
        }
        // Inline titles are map edits; notes, source and other text fields own
        // their text undo. A focused button or canvas must not block history.
        if matches!(command, "Undo" | "Redo" | "Redo alternate") {
            if self.draft.is_some() || !ctx.text_edit_focused() {
                if let Some(id) = ctx.memory(|m| m.focused()) {
                    ctx.memory_mut(|m| m.surrender_focus(id));
                }
                self.history(ctx, command != "Undo");
            }
            return;
        }
        if matches!(command, "Find" | "Command palette" | "New page") {
            if command == "New page" {
                ctx.input_mut(|i| {
                    i.events
                        .retain(|event| !matches!(event, egui::Event::Text(_)))
                });
            }
            self.run_command(ctx, command);
            return;
        }
        let typing = self.draft.is_some() || ctx.text_edit_focused();
        if typing
            && !(ctx.input(|i| i.modifiers.command)
                && matches!(
                    command,
                    "Save"
                        | "Save as"
                        | "Callout"
                        | "Child table"
                        | "Sibling table"
                        | "Convert to table"
                        | "Outline"
                        | "New"
                        | "New tab"
                        | "Close tab"
                        | "Close all tabs"
                        | "New window"
                        | "New window with map"
                        | "Print"
                ))
        {
            return;
        }
        self.run_command(ctx, command);
    }
    fn run_command(&mut self, ctx: &egui::Context, command: &str) {
        let key = match command {
            "Delete topic" | "Delete topic alternate" => return self.structure("Delete topic"),
            "Insert parent" | "Group" | "Summary" => return self.structure(command),
            "Fit selection" => {
                self.tools.fit = true;
                return;
            }
            "Back" | "Forward" => return self.history_jump(command == "Back", ctx),
            "Hyperlink" => return self.tool_open("Hyperlink", 0),
            "Find and replace" => return self.tool_open("Find and replace", 0),
            "Find" => return self.popup(Panel::Find),
            "Command palette" => return self.popup(Panel::Palette),
            "Export" => return self.popup(Panel::Export),
            "Quick capture" => return self.popup(Panel::Capture),
            "Inspector" => return self.dock(Dock::Style),
            "Bold" | "Italic" | "Underline" | "Strikethrough" | "Strikethrough alternate" => {
                self.commit();
                let key = match command {
                    "Bold" => "bold",
                    "Italic" => "italic",
                    "Underline" => "underline",
                    _ => "strike",
                };
                let topic = &self.work.doc.topics[self.selected];
                let on = canvas::style(&self.work.doc, topic, key).is_some_and(|v| v == true);
                self.edit_selected(|topic| {
                    let value = topic.fields.entry("style").or_insert_with(|| json!({}));
                    if let Some(style) = value.as_object_mut() {
                        style.insert(key.into(), json!(!on));
                    }
                });
                return;
            }
            "Tasks and tags" => return self.dock(Dock::Tasks),
            "Edit document" => return self.open_writer(ctx),
            "Undo" => return self.history(ctx, false),
            "Redo" | "Redo alternate" => return self.history(ctx, true),
            "New line" => {
                self.edit();
                if let Some(d) = &mut self.draft {
                    d.text.push('\n');
                }
                self.layout_cache = None;
                return;
            }
            "Central topic" => {
                self.focus = 0;
                self.select(0);
                self.view.pan = Vec2::ZERO;
                self.reveal = true;
                return;
            }
            "Focus branch" => {
                self.focus = if self.focus == 0 { self.selected } else { 0 };
                self.view.fit = true;
                return;
            }
            "Actual size" | "Zoom in" | "Zoom out" => {
                let old = self.view.zoom;
                self.view.fit = false;
                self.view.zoom = match command {
                    "Actual size" => 1.,
                    "Zoom in" => (old * 1.25).min(4.),
                    _ => (old / 1.25).max(0.05),
                };
                self.view.pan *= self.view.zoom / old;
                return;
            }
            "Present topics" | "Present branches" => {
                return self.present(command == "Present branches");
            }
            "Select all" => {
                self.extra = self
                    .work
                    .doc
                    .topics
                    .iter()
                    .filter(|t| t.id() != self.work.doc.topics[self.selected].id())
                    .map(|t| t.id().to_owned())
                    .collect();
                return;
            }
            "Move up in list" | "Move down in list" | "Indent" | "Outdent" => {
                return self.restructure(command);
            }
            "Copy" | "Cut" | "Duplicate" => return self.copy_branches(ctx, command),
            "Paste" | "Paste as sibling" => {
                let at = if command == "Paste" {
                    Placement::Child
                } else {
                    Placement::After
                };
                #[cfg(not(target_os = "android"))]
                self.request_paste(ctx, at);
                #[cfg(target_os = "android")]
                self.queue_paste(ctx, at);
                return;
            }
            "Save" => return self.save(false),
            "Save as" => return self.save(true),
            "New" => return self.action(Action::New, ctx),
            "New tab" => return self.new_tab(ctx),
            "Close tab" => return self.action(Action::CloseTab, ctx),
            "Close all tabs" => return self.action(Action::CloseAllTabs, ctx),
            "New page" => return self.new_page(ctx),
            #[cfg(not(target_os = "android"))]
            "New window" | "New window with map" => {
                return self.new_window(command == "New window with map");
            }
            #[cfg(not(target_os = "android"))]
            "Print" => return self.print_map(ctx),
            "Open" => return self.pick(ctx, false),
            "Outline" => return self.dock(Dock::Outline),
            "Fit map" => {
                self.view.fit = true;
                return;
            }
            "Callout" => return self.add_callout(),
            "Notes pane" => return self.dock(Dock::Notes),
            "Link topics" => {
                self.link_from = Some(self.selected);
                return;
            }
            "Convert to table" => return self.convert_to_table(),
            "Child table" | "Sibling table" => {
                return self.add_collection(command == "Child table");
            }
            "Child" => return self.add(true, false),
            "Sibling before" => return self.add(false, true),
            "Sibling after" => return self.add(false, false),
            "Edit" => return self.edit(),
            "Delete branch" | "Delete alternate" => return self.delete(),
            "Fold / unfold" => return self.fold(self.selected),
            "Shortcuts" | "Shortcut help" | "Help" => {
                self.keys.open = true;
                return;
            }
            "Move left" | "Extend left" => Key::ArrowLeft,
            "Move right" | "Extend right" => Key::ArrowRight,
            "Move up" | "Extend up" => Key::ArrowUp,
            "Move down" | "Extend down" => Key::ArrowDown,
            _ => return,
        };
        {
            let l = self
                .layout_cache
                .as_ref()
                .filter(|(f, _)| *f == self.focus)
                .map(|(_, l)| l.clone())
                .unwrap_or_else(|| std::sync::Arc::new(self.map_layout(self.focus)));
            if let Some(n) = l.nodes.iter().find(|n| n.i == self.selected) {
                let dir = match key {
                    Key::ArrowLeft => vec2(-1., 0.),
                    Key::ArrowRight => vec2(1., 0.),
                    Key::ArrowUp => vec2(0., -1.),
                    _ => vec2(0., 1.),
                };
                let origin = n.rect.center();
                if let Some((_, i)) = l
                    .nodes
                    .iter()
                    .filter_map(|n| {
                        let d = n.rect.center() - origin;
                        let proj = d.dot(dir);
                        (proj > 1.).then_some((d.length() + 2. * (d - dir * proj).length(), n.i))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                {
                    self.select_more(i, command.starts_with("Extend"));
                    self.reveal = true;
                }
            }
        }
    }
    fn top(&mut self, ui: &mut Ui, compact: bool) {
        if cfg!(target_os = "android") {
            return self.touch_top(ui);
        }
        let ctx = ui.ctx().clone();
        let h = if compact { 50. } else { 76. };
        egui::Panel::top("tools")
            .exact_size(h)
            .resizable(false)
            .show(ui, |ui| {
                if !compact {
                    egui::MenuBar::new().ui(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 3.;
                        ui.menu_button("File", |ui| self.file_menu(ui));
                        ui.menu_button("Edit", |ui| {
                            if ui.button("Undo").clicked() {
                                ui.close();
                                self.history(&ctx, false);
                            }
                            if ui.button("Redo").clicked() {
                                ui.close();
                                self.history(&ctx, true);
                            }
                            ui.separator();
                            ui.menu_button("Clipboard", |ui| {
                                for command in ["Cut", "Copy", "Paste", "Paste as sibling"] {
                                    if ui
                                        .add(
                                            egui::Button::new(command)
                                                .shortcut_text(self.keys.label(command)),
                                        )
                                        .clicked()
                                    {
                                        ui.close();
                                        self.run_command(&ctx, command);
                                    }
                                }
                            });
                            ui.menu_button("Selection", |ui| {
                                for command in ["Select all", "Duplicate"] {
                                    if ui
                                        .add(
                                            egui::Button::new(command)
                                                .shortcut_text(self.keys.label(command)),
                                        )
                                        .clicked()
                                    {
                                        ui.close();
                                        self.run_command(&ctx, command);
                                    }
                                }
                            });
                        });
                        ui.add_enabled_ui(self.tabs.editing(), |ui| {
                            ui.menu_button("Topic", |ui| self.topic_menu(ui, self.selected));
                        });
                        ui.add_enabled_ui(self.tabs.editing(), |ui| {
                            ui.menu_button("Layout", |ui| self.layout_menu(ui));
                            ui.menu_button("View", |ui| self.view_menu(ui));
                            #[cfg(not(target_os = "android"))]
                            ui.menu_button("Git", |ui| self.git_menu(ui));
                        });
                        ui.menu_button("Help", |ui| self.help_menu(ui));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !self.tabs.editing() {
                                return;
                            }
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&self.work.doc.topics[0].title)
                                        .color(self.appearance_color("accent", accent)),
                                )
                                .truncate(),
                            );
                        });
                    });
                    ui.add_space(1.);
                }
                ui.horizontal(|ui| {
                    let sz = if compact {
                        ((ui.available_width() - 72.) / 8.).clamp(30., 43.)
                    } else {
                        33.
                    };
                    ui.spacing_mut().item_spacing.x = if compact { 0. } else { 4. };
                    if compact {
                        let menu = icon_button(ui, &mut self.icons, "menu", "", "Menu");
                        egui::containers::menu::MenuButton::from_button(menu).ui(ui, |ui| {
                            self.file_menu(ui);
                            #[cfg(not(target_os = "android"))]
                            ui.menu_button("Git", |ui| self.git_menu(ui));
                            ui.separator();
                            ui.menu_button("Layout", |ui| self.layout_menu(ui));
                            if self.tabs.editing() {
                                self.topic_menu(ui, self.selected);
                            }
                            ui.separator();
                            self.view_menu(ui);
                            ui.menu_button("Help", |ui| self.help_menu(ui));
                        });
                    }
                    if tool(ui, &mut self.icons, "folder-open", "Open", false, sz) {
                        self.pick(&ctx, false);
                    }
                    if tool(
                        ui,
                        &mut self.icons,
                        "panel-left",
                        "Open maps",
                        self.tabs.drawer,
                        sz,
                    ) {
                        self.tabs.drawer = !self.tabs.drawer;
                    }
                    if !self.tabs.editing() {
                        return;
                    }
                    if !compact {
                        if tool(ui, &mut self.icons, "save", "Save", false, sz) {
                            self.save(false);
                        }
                        ui.separator();
                    }
                    if tool(ui, &mut self.icons, "undo-2", "Undo", false, sz) {
                        self.history(&ctx, false);
                    }
                    if !compact && tool(ui, &mut self.icons, "redo-2", "Redo", false, sz) {
                        self.history(&ctx, true);
                    }
                    ui.separator();
                    if tool(
                        ui,
                        &mut self.icons,
                        "corner-down-right",
                        "New child",
                        false,
                        sz,
                    ) {
                        self.add(true, false);
                    }
                    if tool(ui, &mut self.icons, "list-plus", "New sibling", false, sz) {
                        self.add(false, false);
                    }
                    if !compact {
                        if tool(
                            ui,
                            &mut self.icons,
                            "share-2",
                            "Link topics",
                            self.link_from.is_some(),
                            sz,
                        ) {
                            self.link_from = if self.link_from.is_none() {
                                Some(self.selected)
                            } else {
                                None
                            };
                        }
                        if tool(
                            ui,
                            &mut self.icons,
                            "paperclip",
                            "Attachments",
                            self.dock == Some(Dock::Files),
                            sz,
                        ) {
                            self.dock(Dock::Files);
                        }
                    }
                    if tool(ui, &mut self.icons, "message-square", "Callout", false, sz) {
                        self.add_callout();
                    }
                    ui.separator();
                    if tool(
                        ui,
                        &mut self.icons,
                        "paintbrush",
                        "Style",
                        self.dock == Some(Dock::Style),
                        sz,
                    ) {
                        self.dock(Dock::Style);
                    }
                    if tool(
                        ui,
                        &mut self.icons,
                        "images",
                        "Clipart",
                        self.dock == Some(Dock::Clipart),
                        sz,
                    ) {
                        self.dock(Dock::Clipart);
                    }
                    if !compact && tool(ui, &mut self.icons, "image", "Insert image", false, sz) {
                        self.pick_attach(true);
                    }
                    ui.separator();
                    self.alignment_menu(ui, sz);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if tool(
                            ui,
                            &mut self.icons,
                            "list-tree",
                            "Outline",
                            self.dock == Some(Dock::Outline),
                            sz,
                        ) {
                            self.dock(Dock::Outline);
                        }
                        if !compact {
                            if tool(
                                ui,
                                &mut self.icons,
                                "code-xml",
                                "Source",
                                self.dock == Some(Dock::Source),
                                sz,
                            ) {
                                self.dock(Dock::Source);
                            }
                            if tool(ui, &mut self.icons, "scan", "Fit map", false, sz) {
                                self.view.fit = true;
                            }
                        }
                    });
                });
            });
    }
    fn alignment_menu(&mut self, ui: &mut Ui, size: f32) {
        let button = self
            .icons
            .texture(ui.ctx(), "align-start-vertical", ui.visuals().text_color())
            .map(|tex| egui::Button::image(egui::Image::from_texture((tex.id(), Vec2::splat(18.)))))
            .unwrap_or_else(|| egui::Button::new("Align"));
        let response = ui
            .add_sized([size, size], button.frame_when_inactive(false))
            .on_hover_text("Alignment");
        egui::Popup::menu(&response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.layout_controls(ui, true));
    }
    fn help_menu(&mut self, ui: &mut Ui) {
        self.preferences_entry(ui);
        if ui.button("Markup Reference…").clicked() {
            ui.close();
            self.markup_help = true;
        }
        if ui.button("Check for Updates").clicked() {
            ui.close();
            #[cfg(not(target_os = "android"))]
            self.updater.check(ui.ctx(), false);
            #[cfg(target_os = "android")]
            self.request_document(6);
        }
    }
    fn markup_reference(&mut self, ctx: &egui::Context) {
        let dialog = egui::Modal::new(egui::Id::unique("markup reference")).show(ctx,|ui| {
            ui.set_width((ctx.content_rect().width()-44.).clamp(240.,560.));
            ui.heading("Markup Reference");
            egui::ScrollArea::vertical().max_height((ctx.content_rect().height()-146.).clamp(120.,510.)).show(ui,|ui| {
                ui.strong("Markdown and markup");
                for line in [
                    "# Heading",
                    "**bold**  *italic*  ~~strike~~  <u>underline</u>",
                    "`inline code`  [link](https://example.com)",
                    "- List item\n- [ ] Task\n> Quote",
                    "| Left | Right |\n| --- | --- |\n| A | B |",
                    r#"<color "red">Red text</color>"#,
                    "<color #2474a6>Hex color</color>",
                    "H<sub>2</sub>O   x<super>2</super>",
                    "<size 48>Large text</size>",
                ] { ui.monospace(line); }
                ui.separator();
                ui.strong("Math");
                for line in [r"$\frac{1}{2}$  inline LaTeX", r"$$x^2$$  display LaTeX", r"\begin{align*} x &= y \\ z &= w \end{align*}", "% frac(1, 2) %  inline Typst", "%% frac(1, 2) %%  Typst (multiline becomes a block)"] {ui.monospace(line);}
                ui.separator();
                ui.strong("Drawings");
                for example in [
                    "```mermaid\nflowchart LR\n  A[Start] --> B[Done]\n```",
                    "```pikchr\nbox \"Start\"; arrow; box \"Done\"\n```",
                    "```cetz\nchart.piechart((3, 2, 1))\n```",
                    "```typst\n#import \"@preview/cetz:0.3.2\": canvas, draw\n#canvas({ draw.line((0, 0), (2, 1)) })\n```",
                ] {
                    ui.monospace(example); ui.add_space(5.);
                }
                ui.hyperlink_to("CeTZ gallery", "https://cetz-package.github.io/");
            });
            modal_actions(ui, |ui| ui.button("Close").clicked())
        });
        if dialog.inner || dialog.should_close() {
            self.markup_help = false;
        }
    }
    fn file_menu(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ui
            .add(egui::Button::new("New").shortcut_text(self.keys.label("New")))
            .clicked()
        {
            ui.close();
            self.action(Action::New, &ctx);
        }
        ui.menu_button("Tabs and windows", |ui| {
            for command in ["New tab", "Close tab", "Close all tabs"] {
                if ui
                    .add(egui::Button::new(command).shortcut_text(self.keys.label(command)))
                    .clicked()
                {
                    ui.close();
                    self.run_command(&ctx, command);
                }
            }
            #[cfg(not(target_os = "android"))]
            for command in ["New window", "New window with map"] {
                if ui
                    .add(egui::Button::new(command).shortcut_text(self.keys.label(command)))
                    .clicked()
                {
                    ui.close();
                    self.run_command(&ctx, command);
                }
            }
        });
        if ui
            .add(egui::Button::new("Open…").shortcut_text(self.keys.label("Open")))
            .clicked()
        {
            ui.close();
            self.pick(&ctx, false);
        }
        #[cfg(not(target_os = "android"))]
        if ui.button("Open folder…").clicked() {
            ui.close();
            self.pick(&ctx, true);
        }
        self.recent_menu(ui);
        ui.separator();
        if ui
            .add(egui::Button::new("Save").shortcut_text(self.keys.label("Save")))
            .clicked()
        {
            ui.close();
            self.save(false);
        }
        if ui
            .add(egui::Button::new("Save as…").shortcut_text(self.keys.label("Save as")))
            .clicked()
        {
            ui.close();
            self.save(true);
        }
        for provider in [
            crate::drive::Provider::Google,
            crate::drive::Provider::WebDav,
        ] {
            ui.menu_button(provider.name(), |ui| {
                if ui.button("Open…").clicked() {
                    ui.close();
                    self.browse_cloud(&ctx, provider);
                }
                if ui.button("New map…").clicked() {
                    ui.close();
                    self.create_drive_map(&ctx, true, provider);
                }
                let save = if self.work.unsaved {
                    "Save"
                } else {
                    "Save a copy"
                };
                if self.tabs.editing()
                    && ui
                        .button(format!("{save} to {}…", provider.name()))
                        .clicked()
                {
                    ui.close();
                    self.create_drive_map(&ctx, false, provider);
                }
            });
        }
        #[cfg(not(target_os = "android"))]
        self.autosave_menu(ui);
        ui.separator();
        if self.tabs.editing() && ui.button("Document settings…").clicked() {
            ui.close();
            self.tool_open("Document settings", 0);
        }
        if (self.work.unsaved
            || self.work.drive.is_some()
            || crate::workspace::native(self.work.destination()))
            && ui.button("Set password…").clicked()
        {
            ui.close();
            self.tool_open("Password", 0);
        }
        ui.menu_button("Print and export", |ui| {
            #[cfg(not(target_os = "android"))]
            if ui
                .add_enabled(
                    self.tabs.editing(),
                    egui::Button::new("Print…").shortcut_text(self.keys.label("Print")),
                )
                .clicked()
            {
                ui.close();
                self.print_map(&ctx);
            }
            #[cfg(not(target_os = "android"))]
            if self.tabs.editing() && ui.button("Print preview…").clicked() {
                ui.close();
                self.print_preview();
            }
            if self.selected != 0 && ui.button("Export branch…").clicked() {
                ui.close();
                self.popup(Panel::BranchExport);
            }
            if ui.button("Export…").clicked() {
                ui.close();
                self.popup(Panel::Export);
            }
        });
    }
    fn add_callout(&mut self) {
        self.commit();
        let parent = self.selected;
        let layout = self.map_layout(self.focus);
        let Some(n) = layout.nodes.iter().find(|n| n.i == parent) else {
            return;
        };
        let offset = vec2(
            n.side * (n.rect.width() / 2. + 60.),
            -n.rect.height() / 2. - 54.,
        );
        let mut target = n.rect.center() + offset;
        let mut obstacles: Vec<_> = layout
            .nodes
            .iter()
            .map(|n| n.rect)
            .filter(|r| r.left() <= target.x + 80. && r.right() >= target.x - 80.)
            .collect();
        obstacles.sort_by(|a, b| b.bottom().total_cmp(&a.bottom()));
        for rect in obstacles {
            if rect.bottom() + 32. >= target.y && rect.top() - 32. <= target.y {
                target.y = rect.top() - 40.;
            }
        }
        let pos = target - n.rect.center();
        self.add(true, false);
        let fields = &mut self.work.doc.topics[self.selected].fields;
        fields.insert("kind".into(), json!("callout"));
        fields.insert("pos".into(), json!([pos.x, pos.y]));
        fields.insert(
            "posSide".into(),
            json!(if n.side < 0. { "left" } else { "right" }),
        );
        fields.insert(
            "style".into(),
            json!({"shape":"rounded","fill":"#F6E6AA","textColor":"#423924","fontSize":14}),
        );
    }
    fn connector_editor(&mut self) {
        self.commit();
        self.dock = Some(Dock::Style);
        self.style_tab = 1;
        self.connector_focus = true;
    }
    fn topic_menu(&mut self, ui: &mut Ui, export_topic: usize) {
        self.preview_menu(ui, export_topic);
        if ui.button("Edit").clicked() {
            ui.close();
            self.edit();
        }
        if ui.button("Fold / unfold").clicked() {
            ui.close();
            self.fold(self.selected);
        }
        if ui
            .add(egui::Button::new("Edit document").shortcut_text(self.keys.label("Edit document")))
            .clicked()
        {
            ui.close();
            self.open_writer(ui.ctx());
        }
        self.topic_groups(ui, export_topic);
    }
    fn topic_groups(&mut self, ui: &mut Ui, export_topic: usize) {
        let graph = self.graph_root(export_topic);
        if !self.selected_cell() && !self.work.doc.topics[export_topic].collection() {
            ui.menu_button("Graph space", |ui| self.graph_menu(ui, export_topic));
        }
        if graph.is_none() {
            ui.menu_button("Relational table", |ui| {
                self.collection_menu(ui, export_topic)
            });
        }
        if graph.is_none_or(|g| g == export_topic) {
            self.structure_menu(ui);
        }
        ui.menu_button("Links", |ui| {
            if ui
                .add(egui::Button::new("Link topics").shortcut_text(self.keys.label("Link topics")))
                .clicked()
            {
                self.link_from = Some(self.selected);
                ui.close();
            }
            if ui.button("Jump link to topic…").clicked() {
                self.start_jump_link(false);
                ui.close();
            }
            if self.work.doc.topics[self.selected]
                .fields
                .contains_key("jumpLinks")
                && ui.button("Remove jump links").clicked()
            {
                self.edit_selected(|t| {
                    t.fields.remove("jumpLinks");
                });
                ui.close();
            }
            if ui.button("Copy topic address").clicked() {
                #[cfg(not(target_os = "android"))]
                ui.ctx().copy_text(self.topic_address(export_topic));
                #[cfg(target_os = "android")]
                self.copy_mobile_text(&self.topic_address(export_topic));
                ui.close();
            }
            if ui.button("Hyperlink…").clicked() {
                ui.close();
                self.tool_open("Hyperlink", 0);
            }
            if let Some(url) = self.work.doc.topics[self.selected]
                .string("link")
                .map(str::to_owned)
                && ui.button("Open hyperlink").clicked()
            {
                ui.close();
                self.follow_link(&url, ui.ctx());
            }
        });
        ui.menu_button("Appearance", |ui| {
            self.topic_color_menu(ui, "Node color", "fill");
            self.topic_color_menu(ui, "Branch color", "stroke");
            self.geometry_menu(ui, "Shape", "shape", levels::SHAPES);
            if graph.is_none_or(|g| g == export_topic)
                && self.selected != 0
                && self.work.doc.topics[self.selected].string("kind") != Some("floating")
            {
                self.geometry_menu(ui, "Connector", "connector", levels::CONNECTORS);
                if ui.button("Connector note").clicked() {
                    self.connector_editor();
                    ui.close();
                }
            }
            if self.has_branch() {
                ui.menu_button("Branch side", |ui| self.branch_side(ui));
            }
        });
        ui.menu_button("Insert", |ui| {
            for (label, child, before) in [
                ("Child", true, false),
                ("Sibling after", false, false),
                ("Sibling before", false, true),
            ] {
                if graph.is_some_and(|g| g != export_topic)
                    || (cfg!(target_os = "android") && self.touch_menu.is_some() && !before)
                {
                    continue;
                }
                if ui
                    .add(egui::Button::new(label).shortcut_text(self.keys.label(label)))
                    .clicked()
                {
                    ui.close();
                    self.add(child, before);
                }
            }
            if ui
                .add(egui::Button::new("Callout").shortcut_text(self.keys.label("Callout")))
                .clicked()
            {
                self.add_callout();
                ui.close();
            }
            if ui.button("Attach file…").clicked() {
                ui.close();
                self.pick_attach(false);
            }
            if ui.button("Insert image…").clicked() {
                ui.close();
                self.pick_attach(true);
            }
        });
        ui.menu_button("Tasks and tags", |ui| {
            if ui.button("Task").clicked() {
                ui.close();
                let checked = match self.work.doc.topics[self.selected].checked {
                    None => Some(false),
                    Some(false) => Some(true),
                    Some(true) => None,
                };
                self.edit_selected(|t| {
                    if t.depth > 0 {
                        t.checked = checked;
                    }
                });
            }
            if ui.button("Tasks and tags…").clicked() {
                ui.close();
                self.dock(Dock::Tasks);
            }
        });
        ui.separator();
        if ui.button("Export with children…").clicked() {
            ui.close();
            self.popup_for(Panel::BranchExport, export_topic);
        }
        if cfg!(target_os = "android") {
            return;
        }
        ui.menu_button("Delete", |ui| {
            if ui
                .add_enabled(
                    self.selected != 0 || !self.extra.is_empty(),
                    egui::Button::new("Delete topic only")
                        .shortcut_text(self.keys.label("Delete topic")),
                )
                .clicked()
            {
                ui.close();
                self.structure("Delete topic");
            }
            if ui.button("Delete branch").clicked() {
                ui.close();
                self.delete();
            }
        });
    }
    fn appearance(&mut self, ui: &mut Ui) {
        let mut dark = self.dark_appearance();
        if ui.checkbox(&mut dark, "Dark appearance").changed()
            && !self.switch_theme_mode(ui.ctx(), dark)
        {
            self.dark = dark;
            self.mark_dirty();
            self.theme(ui.ctx());
        }
    }
    fn align_levels(&mut self, ui: &mut Ui) {
        let mut align = self
            .work
            .doc
            .style
            .get("layout")
            .is_some_and(|v| v["alignLevels"] == true);
        if ui.checkbox(&mut align, "Align levels").changed() {
            self.set_map_style("layout", "alignLevels", json!(align));
            self.view.fit = true;
        }
    }
    fn view_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Navigation and filters", |ui| self.extra_view(ui));
        ui.menu_button("Presentation", |ui| {
            for name in ["Present topics", "Present branches"] {
                if ui
                    .add(egui::Button::new(name).shortcut_text(self.keys.label(name)))
                    .clicked()
                {
                    ui.close();
                    self.run_command(ui.ctx(), name);
                }
            }
        });
        for name in ["Command palette", "Find"] {
            if ui
                .add(egui::Button::new(name).shortcut_text(self.keys.label(name)))
                .clicked()
            {
                ui.close();
                self.run_command(ui.ctx(), name);
            }
        }
        ui.separator();
        self.align_levels(ui);
        ui.menu_button("Show levels", |ui| {
            for (label, depth) in [
                ("Central topic", 0),
                ("Main branches", 1),
                ("Through level 2", 2),
                ("Through level 3", 3),
                ("Through level 4", 4),
                ("All levels", usize::MAX),
            ] {
                if ui.button(label).clicked() {
                    ui.close();
                    self.show_depth(depth);
                }
            }
        });
        if ui
            .add(
                egui::Button::new("Keyboard shortcuts…")
                    .shortcut_text(self.keys.label("Shortcuts")),
            )
            .clicked()
        {
            self.keys.open = true;
            ui.close();
        }
        ui.separator();
        for (label, d) in [
            ("Style", Dock::Style),
            ("Outline", Dock::Outline),
            ("Notes pane", Dock::Notes),
            ("Tasks and tags", Dock::Tasks),
            ("Clipart", Dock::Clipart),
            ("Attachments", Dock::Files),
            ("Source", Dock::Source),
        ] {
            if ui.selectable_label(self.dock == Some(d), label).clicked() {
                ui.close();
                self.dock(d);
            }
        }
        self.appearance(ui);
        if ui.checkbox(&mut self.reduced, "Reduce motion").changed() {
            self.mark_dirty();
        }
    }
    fn save_status(&mut self, ui: &mut Ui, prefix: &str, color: Color32) {
        let status = if let Some(d) = &self.work.drive {
            if d.conflict {
                "Conflict"
            } else if d.error.is_some() {
                "Sync error"
            } else if d.uploading {
                "Syncing…"
            } else if self.work.dirty {
                "Pending"
            } else {
                let (name, synced) = match crate::drive::Provider::of(&d.account) {
                    crate::drive::Provider::Google => ("Drive", "Drive synced"),
                    crate::drive::Provider::WebDav => ("WebDAV", "WebDAV synced"),
                };
                if let Some(tex) = self.icons.texture(ui.ctx(), "check", color) {
                    let image = egui::Image::from_texture((tex.id(), Vec2::splat(16.)));
                    let text = egui::RichText::new(format!("{prefix}{name}"))
                        .size(13.)
                        .color(color);
                    ui.add(
                        egui::Button::new((text, image))
                            .sense(Sense::hover())
                            .frame_when_inactive(false),
                    )
                    .on_hover_text(synced);
                    return;
                }
                synced
            }
        } else if self.work.dirty || self.work.unsaved {
            "Unsaved"
        } else {
            "Saved"
        };
        ui.label(
            egui::RichText::new(format!("{prefix}{status}"))
                .size(13.)
                .color(color),
        );
    }
    fn bottom(&mut self, ui: &mut Ui, compact: bool) {
        if cfg!(target_os = "android") {
            return self.touch_bottom(ui);
        }
        if self
            .summary
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() >= Duration::from_secs(1))
        {
            self.summary = Some((std::time::Instant::now(), book::Stats::scan(&self.work)));
        }
        let summary = self.summary.as_ref().unwrap().1.label();
        egui::Panel::bottom("status")
            .exact_size(if compact { 44. } else { 38. })
            .resizable(false)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let size = if compact { 34. } else { 28. };
                    ui.spacing_mut().item_spacing.x = 4.;
                    if tool(ui, &mut self.icons, "minus", "Zoom out", false, size) {
                        self.view.fit = false;
                        self.view.zoom = (self.view.zoom / 1.15).max(0.05);
                    }
                    ui.label(format!("{:.0}%", self.view.zoom * 100.));
                    if tool(ui, &mut self.icons, "plus", "Zoom in", false, size) {
                        self.view.fit = false;
                        self.view.zoom = (self.view.zoom * 1.15).min(4.);
                    }
                    if ui.selectable_label(self.view.fit, "Fit").clicked() {
                        self.view.fit = true;
                    }
                    ui.separator();
                    if ui.selectable_label(self.focus != 0, "Focus").clicked() {
                        self.focus = if self.focus == 0 { self.selected } else { 0 };
                        self.view.fit = true;
                    }
                    ui.add_space(if compact { 5. } else { 18. });
                    if (self.link_from.is_some() || self.jump_source.is_some())
                        && ui.button("Cancel link").clicked()
                    {
                        self.link_from = None;
                        self.jump_source = None;
                    }
                    ui.add_sized(
                        [(ui.available_width() - 95.).max(25.).min(535.), 21.],
                        egui::Label::new(egui::RichText::new(&summary).weak()).truncate(),
                    )
                    .on_hover_text(&summary);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.save_status(ui, "", self.appearance_color("accent", accent));
                        #[cfg(not(target_os = "android"))]
                        if !compact
                            && !self.work.dirty
                            && self.work.destination().ends_with("map.records")
                            && !self.sync.status.is_empty()
                        {
                            ui.weak(&self.sync.status);
                        }
                    });
                });
            });
    }
    fn panel(&mut self, ui: &mut Ui, which: Dock) {
        ui.horizontal(|ui| {
            ui.heading(match which {
                Dock::Style => "Style",
                Dock::Outline => "Outline",
                Dock::Notes => "Notes",
                Dock::Tasks => "Tasks and tags",
                Dock::Clipart => "Clipart",
                Dock::Files => "Attachments",
                Dock::Source => "Source",
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if tool(ui, &mut self.icons, "x", "Close", false, 28.) {
                    self.dock = None;
                }
            });
        });
        ui.separator();
        match which {
            Dock::Outline => self.outline_ui(ui),
            Dock::Style => {
                egui::ScrollArea::vertical().show(ui, |ui| self.style_ui(ui));
            }
            Dock::Tasks => {
                egui::ScrollArea::vertical().show(ui, |ui| self.tasks_ui(ui));
            }
            Dock::Clipart => self.clipart_library(ui),
            Dock::Notes => {
                let topic = &self.work.doc.topics[self.selected];
                let id = topic.id().to_owned();
                let title = topic.title.clone();
                ui.strong(&title);
                let index = self.work.doc.notes.iter().position(|n| n.id == id);
                let mut text = index
                    .map(|i| self.work.doc.notes[i].body.clone())
                    .unwrap_or_default();
                let mut links = vec![];
                for ev in pulldown_cmark::Parser::new(&text) {
                    if let pulldown_cmark::Event::Start(pulldown_cmark::Tag::Link {
                        dest_url,
                        ..
                    }) = ev
                    {
                        links.push(dest_url.to_string());
                    }
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let field = ui.make_persistent_id(("notes", &id));
                    markdown_keys::prepare(ui.ctx(), field, &text);
                    let out = egui::TextEdit::multiline(&mut text)
                        .desired_width(f32::INFINITY)
                        .id(field)
                        .lock_focus(true)
                        .desired_rows(15)
                        .show(ui);
                    touch::selection::update(&out, &text);
                    if out.response.changed() {
                        self.snapshot();
                        if let Some(i) = index {
                            self.work.doc.notes[i].body = text;
                        } else {
                            self.work.doc.notes.push(Note {
                                id,
                                title,
                                body: text,
                            });
                        }
                    }
                    for link in links {
                        if ui.link(&link).clicked() {
                            self.follow_link(&link, ui.ctx());
                        }
                    }
                });
            }
            Dock::Files => {
                if ui.button("Attach file…").clicked() {
                    self.pick_attach(false);
                }
                ui.separator();
                let paths = self.work.doc.topics[self.selected]
                    .attachments()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                for path in paths {
                    let name = path.rsplit('/').next().unwrap_or(&path);
                    if ui.link(name).clicked() {
                        if self.play_selected_file(&path) {
                            self.dock = None;
                        } else {
                            self.open_attachment(&path);
                        }
                    }
                    if ui.small_button("Copy link").clicked() {
                        let link = format!("[{name}]({})", path.replace(' ', "%20"));
                        #[cfg(target_os = "android")]
                        self.copy_mobile_text(&link);
                        #[cfg(not(target_os = "android"))]
                        ui.ctx().copy_text(link);
                    }
                    ui.separator();
                }
            }
            Dock::Source => {
                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() {
                        match crate::records::parse(&self.source) {
                            Ok(doc) => {
                                self.snapshot();
                                self.work.doc = doc;
                                self.restore_view(ui.ctx());
                                self.link_from = None;
                            }
                            Err(e) => self.notice = Some(e),
                        }
                    }
                    if ui.button("Reload").clicked() {
                        self.reload_source();
                    }
                });
                egui::ScrollArea::both().show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut self.source)
                            .code_editor()
                            .desired_width(900.)
                            .desired_rows(40),
                    );
                });
            }
        }
    }
    fn follow_link(&mut self, link: &str, ctx: &egui::Context) {
        if link.starts_with('#') {
            self.go_internal(link, ctx);
        } else if link.starts_with("https://") || link.starts_with("http://") {
            #[cfg(target_os = "android")]
            self.android_url(link);
            #[cfg(not(target_os = "android"))]
            if let Err(e) = open::that_detached(link) {
                self.notice = Some(e.to_string());
            }
        } else {
            self.open_attachment(&link.replace("%20", " "));
        }
    }
    fn set_map_style(&mut self, group: &str, key: &str, value: Value) {
        if self
            .work
            .doc
            .style
            .get(group)
            .is_some_and(|v| !v.is_object())
        {
            self.notice = Some(format!("Expected an object for style.{group}"));
            return;
        }
        self.snapshot();
        self.work
            .doc
            .style
            .entry(group)
            .or_insert_with(|| json!({}))[key] = value;
    }
    fn style_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.style_tab, 0, "Map");
            ui.selectable_value(&mut self.style_tab, 1, "Topic");
            if ui
                .selectable_value(&mut self.style_tab, 2, "Levels")
                .clicked()
            {
                self.level = self.work.doc.topics[self.selected].depth;
            }
        });
        ui.add_space(12.);
        if self.style_tab == 2 {
            return self.levels(ui);
        }
        if self.style_tab == 0 {
            ui.horizontal(|ui| {
                ui.label("Font");
                if ui
                    .button(format!("{}…", crate::map_font::name(&self.work)))
                    .clicked()
                {
                    self.commit();
                    self.fonts.open = true;
                }
            });
            self.layout_controls(ui, false);
            ui.separator();
            ui.strong("Connectors");
            for (key, label) in [
                ("root", "Level 1"),
                ("branch", "Level 2+"),
                ("callout", "Callouts"),
            ] {
                let current = self
                    .work
                    .doc
                    .style
                    .get("connectors")
                    .and_then(|v| v[key].as_str())
                    .unwrap_or_default();
                if let Some(k) = levels::choose(ui, label, levels::CONNECTORS, current) {
                    self.set_map_style(
                        "connectors",
                        key,
                        if k.is_empty() { Value::Null } else { json!(k) },
                    );
                }
            }
            let mut w = self
                .work
                .doc
                .style
                .get("connectors")
                .and_then(|v| v["width"].as_f64())
                .unwrap_or(1.5);
            if ui
                .add(egui::Slider::new(&mut w, 0.5..=6.).text("Width"))
                .changed()
            {
                self.set_map_style("connectors", "width", json!(w));
            }
            ui.separator();
            let cfg = self
                .work
                .doc
                .style
                .get("connectors")
                .cloned()
                .unwrap_or_default();
            let mut opacity = cfg["opacity"].as_f64().unwrap_or(1.);
            if ui
                .add(egui::Slider::new(&mut opacity, 0.0..=1.0).text("Opacity"))
                .changed()
            {
                self.set_map_style("connectors", "opacity", json!(opacity));
            }
            ui.horizontal(|ui| {
                let mut c = canvas::color(&cfg["color"], Color32::GRAY);
                if ui.color_edit_button_srgba(&mut c).changed() {
                    self.set_map_style("connectors", "color", json!(canvas::hex(c)));
                }
                ui.label("Connector color");
                if !cfg["color"].is_null() && ui.button("Auto").clicked() {
                    self.set_map_style("connectors", "color", Value::Null);
                }
            });
            ui.strong("Branch colors");
            let mut palette = self
                .work
                .doc
                .style
                .get("palette")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_else(|| canvas::PALETTE.iter().map(|s| json!(s)).collect());
            ui.horizontal_wrapped(|ui| {
                let mut changed = false;
                for v in palette.iter_mut().take(18) {
                    let mut c = canvas::color(v, Color32::GRAY);
                    if ui.color_edit_button_srgba(&mut c).changed() {
                        *v = json!(canvas::hex(c));
                        changed = true;
                    }
                }
                if changed {
                    self.snapshot();
                    self.work.doc.style.insert("palette".into(), json!(palette));
                }
            });
            ui.add_space(10.);
            ui.separator();
            ui.strong("Canvas");
            let mut bg = canvas::background(&self.work.doc, false);
            ui.horizontal(|ui| {
                if ui.color_edit_button_srgba(&mut bg).changed() {
                    self.set_map_style("canvas", "fill", json!(canvas::hex(bg)));
                }
                ui.monospace(canvas::hex(bg));
            });
            self.gallery(ui);
            self.appearance(ui);
        } else {
            if self.has_branch() {
                ui.strong("Branch side");
                ui.horizontal(|ui| self.branch_side(ui));
                ui.separator();
            }
            if self.work.doc.topics[self.selected]
                .string("graphic")
                .is_some()
            {
                ui.strong("Image");
                self.preview_menu(ui, self.selected);
                if let Some(mode) = levels::choose(
                    ui,
                    "Crop",
                    &[("oval", "Oval"), ("circle", "Circle"), ("square", "Square")],
                    self.work.doc.topics[self.selected]
                        .string("crop")
                        .unwrap_or_default(),
                ) {
                    self.edit_selected(|t| {
                        if t.string("graphic").is_some() {
                            t.fields.insert("crop".into(), json!(mode));
                        }
                    });
                }
                let mut width = canvas::image_size(&self.work.doc.topics[self.selected]).x;
                if ui
                    .add(egui::Slider::new(&mut width, 32.0..=960.).text("Width"))
                    .changed()
                {
                    self.edit_selected(|t| {
                        if t.string("graphic").is_some() {
                            t.fields.insert("imageWidth".into(), json!(width));
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    for key in ["top", "left", "right", "bottom"] {
                        if ui
                            .selectable_label(
                                self.work.doc.topics[self.selected]
                                    .string("imagePosition")
                                    .unwrap_or("top")
                                    == key,
                                key,
                            )
                            .clicked()
                        {
                            self.edit_selected(|t| {
                                if t.string("graphic").is_some() {
                                    t.fields.insert("imagePosition".into(), json!(key));
                                }
                            });
                        }
                    }
                });
                if ui.button("Remove image").clicked() {
                    self.edit_selected(|t| {
                        for k in [
                            "graphic",
                            "imagePosition",
                            "imageWidth",
                            "imageRatio",
                            "crop",
                        ] {
                            t.fields.remove(k);
                        }
                    });
                }
                ui.separator();
            }
            let t = &self.work.doc.topics[self.selected];
            ui.strong(&t.title);
            let mut style = t
                .fields
                .get("style")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let mut changed = false;
            let mut size = canvas::text_size(&self.work.doc, t);
            if ui
                .add(egui::Slider::new(&mut size, 9.0..=44.0).text("Font size"))
                .changed()
            {
                style.insert("fontSize".into(), json!(size));
                changed = true;
            }
            let mut width = style
                .get("textWidth")
                .and_then(Value::as_f64)
                .unwrap_or(220.);
            if ui
                .add(egui::Slider::new(&mut width, 48.0..=900.).text("Text width"))
                .changed()
            {
                style.insert("textWidth".into(), json!(width));
                changed = true;
            }
            changed |= levels::picker(
                ui,
                &mut style,
                "align",
                "Alignment",
                &[("left", "Left"), ("center", "Center"), ("right", "Right")],
            );
            changed |= levels::picker(
                ui,
                &mut style,
                "family",
                "Font",
                &[("sans", "Proportional"), ("mono", "Monospace")],
            );
            ui.horizontal_wrapped(|ui| {
                for (key, label) in [
                    ("bold", "Bold"),
                    ("italic", "Italic"),
                    ("underline", "Underline"),
                    ("highlight", "Highlight"),
                    ("strike", "Strike"),
                ] {
                    let on = style.get(key).is_some_and(|v| v == true);
                    if ui.selectable_label(on, label).clicked() {
                        style.insert(key.into(), json!(!on));
                        changed = true;
                    }
                }
            });
            ui.add_space(6.);
            changed |= levels::picker(ui, &mut style, "shape", "Shape", levels::SHAPES);
            if self.selected != 0 && t.string("kind") != Some("floating") {
                changed |=
                    levels::picker(ui, &mut style, "connector", "Connector", levels::CONNECTORS);
                let mut text = t.string("connectorNote").unwrap_or_default().to_string();
                ui.label("Connector note");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut text)
                        .id_salt(("connector", t.id()))
                        .desired_width(f32::INFINITY),
                );
                if std::mem::take(&mut self.connector_focus) {
                    response.request_focus();
                    response.scroll_to_me(None);
                }
                if response.changed() {
                    self.edit_selected(|t| {
                        if t.depth == 0 {
                            return;
                        }
                        if text.is_empty() {
                            t.fields.remove("connectorNote");
                        } else {
                            t.fields.insert("connectorNote".into(), json!(text));
                        }
                    });
                }
            }
            self.link_notes(ui);
            ui.separator();
            ui.strong("Colors");
            for (key, label) in [
                ("fill", "Fill"),
                ("textColor", "Text"),
                ("stroke", "Branch"),
            ] {
                let mut c = style
                    .get(key)
                    .map(|v| canvas::color(v, Color32::GRAY))
                    .unwrap_or(Color32::GRAY);
                ui.horizontal(|ui| {
                    if ui.color_edit_button_srgba(&mut c).changed() {
                        style.insert(key.into(), json!(canvas::hex(c)));
                        changed = true;
                    }
                    ui.label(label);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if style.contains_key(key) {
                            ui.monospace(canvas::hex(c));
                        } else {
                            ui.weak("Inherited");
                        }
                    });
                });
            }
            ui.add_space(8.);
            if ui.button("Reset overrides").clicked() {
                self.edit_selected(|t| {
                    t.fields.remove("style");
                });
            } else if changed {
                let before = self.work.doc.topics[self.selected]
                    .fields
                    .get("style")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                self.edit_selected(|t| branches::patch_properties(t, "style", &before, &style));
            }
        }
    }
    fn clipart_library(&mut self, ui: &mut Ui) {
        use images::Collection;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(
                &mut self.vector_collection,
                Collection::Clipart,
                "OpenClipArt",
            );
            ui.selectable_value(
                &mut self.vector_collection,
                Collection::Imported,
                "Imported",
            );
        });
        if self.vector_collection == Collection::Clipart {
            ui.horizontal_wrapped(|ui| {
                for (category, label) in crate::clipart::Category::OPTIONS {
                    ui.selectable_value(&mut self.clipart_category, category, label);
                }
            });
        }
        let search = ui.add(
            egui::TextEdit::singleline(&mut self.query)
                .hint_text("Search clipart")
                .desired_width(f32::INFINITY),
        );
        ui.add_space(6.);
        let query = self.query.trim().to_lowercase();
        if self.vector_collection != Collection::Imported {
            self.clipart_ui(ui, &query, search.changed());
            return;
        }
        #[cfg(target_os = "android")]
        if ui.button("Import SVG…").clicked() {
            self.request_document(5);
        }
        #[cfg(not(target_os = "android"))]
        if ui.button("Import SVG…").clicked()
            && let Some(p) = self
                .picker
                .dialog("Import SVG")
                .add_filter("SVG", &["svg"])
                .pick_file()
        {
            match media::import_svg(&p) {
                Ok(_) => self.files = media::vectors(),
                Err(e) => self.notice = Some(e),
            }
        }
        let ctx = ui.ctx().clone();
        let mut chosen = None;
        for (p, name) in self
            .files
            .iter()
            .filter(|(_, n)| n.to_lowercase().contains(&query))
            .take(20)
        {
            if !self.vectors.contains_key(p)
                && let Ok(b) = media::read_file(p, 4 * 1024 * 1024)
                && let Ok(tex) = media::svg_texture(&ctx, name, &b, 72)
            {
                self.vectors.insert(p.clone(), tex);
            }
            ui.horizontal(|ui| {
                if let Some(t) = self.vectors.get(p) {
                    let resp = ui.add(
                        egui::Image::from_texture((t.id(), vec2(30., 30.)))
                            .sense(Sense::click_and_drag()),
                    );
                    if resp.clicked() {
                        chosen = Some(p.clone());
                    }
                    images::tile(ui, resp, Asset::File(p.clone()));
                }
                let resp = ui.add(egui::Button::new(name).sense(Sense::click_and_drag()));
                if resp.clicked() {
                    chosen = Some(p.clone());
                }
                images::tile(ui, resp, Asset::File(p.clone()));
            });
        }
        if let Some(p) = chosen
            && let Err(e) = self.attach(&p, true)
        {
            self.notice = Some(e);
        }
    }
    fn clipart_ui(&mut self, ui: &mut Ui, query: &str, reset_scroll: bool) {
        let ctx = ui.ctx().clone();
        let items = crate::clipart::ITEMS;
        let matches = crate::clipart::matching(self.clipart_category, query);
        let height = 82.;
        let spacing = ui.spacing().item_spacing.x;
        let width = ui.available_width().max(1.);
        let cols = ((width + spacing) / (85. + spacing)).floor().max(1.) as usize;
        let tile_width = ((width + spacing) / cols as f32 - spacing).min(112.);
        let dark = self.dark_appearance();
        let mut chosen = None;
        let mut scroll =
            egui::ScrollArea::vertical().id_salt(("openclipart grid", self.clipart_category));
        if reset_scroll {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show_rows(ui, height, matches.len().div_ceil(cols), |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    for &index in matches.iter().skip(row * cols).take(cols) {
                        let art = &items[index];
                        let (rect, response) = ui
                            .allocate_exact_size(vec2(tile_width, height), Sense::click_and_drag());
                        let response = response.on_hover_text(art.label);
                        let visuals = *ui.style().interact(&response);
                        let p = ui.painter();
                        p.rect(
                            rect,
                            visuals.corner_radius,
                            visuals.weak_bg_fill,
                            visuals.bg_stroke,
                            egui::StrokeKind::Inside,
                        );
                        let icon = Rect::from_center_size(
                            pos2(rect.center().x, rect.top() + 27.),
                            Vec2::splat(50.),
                        );
                        if dark {
                            p.rect_filled(icon, 5., Color32::from_gray(219));
                        }
                        if let Some(Ok(graphic)) = self.graphics.clipart(&ctx, index) {
                            let texture = &graphic.frames[0].tex;
                            let pixels = texture.resolution_vec2();
                            let size = pixels * ((46. / pixels.x).min(46. / pixels.y));
                            p.image(
                                texture.id(),
                                Rect::from_center_size(icon.center(), size),
                                UV,
                                Color32::WHITE,
                            );
                        }
                        let mut job = egui::text::LayoutJob::single_section(
                            art.label.into(),
                            egui::TextFormat::simple(
                                FontId::proportional(12.),
                                ui.visuals().text_color(),
                            ),
                        );
                        job.halign = egui::Align::Center;
                        job.wrap.max_width = (rect.width() - 6.).max(1.);
                        job.wrap.max_rows = 2;
                        let galley = p.layout_job(job);
                        p.galley(
                            pos2(rect.center().x, rect.top() + 54.),
                            galley,
                            ui.visuals().text_color(),
                        );
                        if response.clicked() {
                            chosen = Some(index);
                        }
                        images::tile(ui, response, Asset::Clipart(index));
                    }
                });
            }
        });
        if let Some(index) = chosen {
            let art = &items[index];
            match media::copy_into(&self.work.path, art.file, art.bytes) {
                Ok(path) => {
                    self.commit();
                    self.edit_selected(|t| {
                        t.fields.insert("graphic".into(), json!(path));
                    });
                    self.reveal = true;
                }
                Err(e) => self.notice = Some(e),
            }
        }
    }
    fn graphic(
        &mut self,
        p: &egui::Painter,
        t: &document::Topic,
        area: Rect,
        hover: bool,
        tap: bool,
        now: f64,
    ) -> bool {
        let Some(file) = t.string("graphic") else {
            return false;
        };
        let key = t.id().to_owned();
        let ctx = p.ctx();
        if area.width() < 6. {
            return false;
        }
        let edge = (area.width().max(area.height()) * ctx.pixels_per_point()).ceil() as u32;
        let resolution = edge.clamp(32, 1024).next_power_of_two();
        let Some(entry) = self.graphics.get(ctx, &self.work.path, file, resolution) else {
            return false;
        };
        let Ok(g) = entry else {
            paint_icon(
                &mut self.icons,
                p,
                "image-off",
                Rect::from_center_size(area.center(), vec2(18., 18.)),
                Color32::GRAY,
            );
            return false;
        };
        let animated = g.frames.len() > 1;
        if animated {
            if tap {
                if self.playing.contains_key(&key) {
                    self.playing.remove(&key);
                } else {
                    self.playing.insert(
                        key.clone(),
                        Play {
                            start: now,
                            manual: true,
                        },
                    );
                }
            } else if hover && !self.reduced {
                self.playing.entry(key.clone()).or_insert(Play {
                    start: now,
                    manual: false,
                });
            } else if self.playing.get(&key).is_some_and(|pl| !pl.manual) {
                self.playing.remove(&key);
            }
        }
        let (idx, wait) = self
            .playing
            .get(&key)
            .map(|pl| tex_index(g, now - pl.start))
            .unwrap_or((0, None));
        if let Some(d) = wait {
            ctx.request_repaint_after(d);
        }
        let tex = &g.frames[idx].tex;
        let size = tex.resolution_vec2();
        themes::paint_image(p, tex.id(), area, size, t.string("crop"));
        animated
    }
    fn canvas(&mut self, ui: &mut Ui) {
        let r = ui.available_rect_before_wrap();
        if r.width() < 2. || r.height() < 2. {
            return;
        }
        let presenting = self.show.is_some();
        let response = ui.allocate_rect(
            r,
            if presenting {
                Sense::hover()
            } else {
                Sense::click_and_drag()
            },
        );
        let p = ui.painter_at(r);
        let ctx = ui.ctx().clone();
        let font_family = self.map_font_id(&ctx);
        let bold_weight = self
            .fonts
            .current
            .as_ref()
            .and_then(|face| face.bold_weight);
        if self
            .layout_cache
            .as_ref()
            .is_none_or(|(f, _)| *f != self.focus)
        {
            self.scene_cache = None;
            self.layout_cache = Some((
                self.focus,
                std::sync::Arc::new(Layout::with_measurements(
                    &self.work.doc,
                    self.focus,
                    self.draft
                        .as_ref()
                        .filter(|d| d.table.is_none())
                        .map(|d| (d.index, d.text.as_str())),
                    None,
                    self.fonts.current.as_ref(),
                    Some(&|topic, text, font, style| {
                        let family = topic_font(&self.work.doc, topic, &font_family);
                        let format = title_format(
                            &self.work.doc,
                            topic,
                            &family,
                            font,
                            Color32::WHITE,
                            style,
                            false,
                            false,
                            bold_weight,
                        );
                        ctx.fonts_mut(|fonts| {
                            fonts.layout_job(math_text_job(text, format)).size().x
                        })
                    }),
                    Some(&|kind, source| self.drawings.measure(&ctx, kind, source)),
                )),
            ));
        }
        let layout = self.layout_cache.as_ref().unwrap().1.clone();
        if !presenting && let Some(root) = self.full_collection() {
            self.render_collection(ui, root, r, true);
            self.collection_popup(ui);
            return;
        }
        if std::mem::take(&mut self.tools.fit) {
            let bounds = layout
                .nodes
                .iter()
                .filter(|n| {
                    n.i == self.selected || self.extra.contains(self.work.doc.topics[n.i].id())
                })
                .fold(Rect::NOTHING, |a, n| a.union(n.rect));
            if bounds.is_positive() {
                self.view.frame(r, bounds);
                self.view.fit = false;
                self.reveal = false;
            }
        }
        if self.view.fit {
            self.view.frame(r, layout.bounds);
        }
        if self.reveal
            && let Some(node) = layout.nodes.iter().find(|n| {
                n.i == self.selected
                    || (self.work.doc.topics[n.i].embedded()
                        && (n.i..self.work.doc.branch_end(n.i)).contains(&self.selected))
            })
        {
            self.reveal = node.i != self.selected;
            let body = self.view.rect(r, node.rect);
            if self.draft.is_some() && self.view.zoom < 0.62 {
                self.view.fit = false;
                self.view.zoom = 0.85;
                self.view.pan = -node.rect.center().to_vec2() * self.view.zoom;
            } else if !r.shrink(12.).contains_rect(body) {
                let inset = r.shrink(22.);
                let delta = vec2(
                    (inset.left() - body.left()).max(0.) + (inset.right() - body.right()).min(0.),
                    (inset.top() - body.top()).max(0.) + (inset.bottom() - body.bottom()).min(0.),
                );
                self.view.pan += delta;
                self.view.fit = false;
            }
        }
        let now = ctx.input(|i| i.time);
        let touch = ctx.input(|i| {
            i.any_touches()
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Touch { .. }))
        });
        if touch {
            self.last_touch = now;
        }
        let is_touch = now - self.last_touch < 0.65;
        if let Some(m) = ctx.input(|i| i.multi_touch())
            && r.contains(m.center_pos)
        {
            self.pinching = true;
            self.drag = None;
            self.resize = None;
            self.view.zoom_at(r, m.center_pos, m.zoom_delta);
            self.view.pan += m.translation_delta;
        }
        if !touch && !ctx.input(|i| i.pointer.any_down()) {
            self.pinching = false;
        }
        let pointer = if response.long_touched() {
            ctx.input(|i| i.pointer.press_origin())
        } else {
            None
        }
        .or_else(|| response.interact_pointer_pos())
        .or_else(|| response.hover_pos());
        let over_table = pointer.is_some_and(|pos| {
            layout.nodes.iter().any(|n| {
                self.work.doc.topics[n.i].embedded() && self.view.rect(r, n.rect).contains(pos)
            })
        });
        let hover = response.hovered() && !over_table;
        if hover
            && !is_touch
            && let Some(pos) = pointer
        {
            let (zoom, scroll) = ctx.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if zoom != 1. {
                self.view.zoom_at(r, pos, zoom);
            } else if scroll != Vec2::ZERO {
                self.view.fit = false;
                self.view.pan += scroll;
            }
        }
        let mut hit = None;
        if let Some(pos) = pointer {
            hit = layout
                .nodes
                .iter()
                .rev()
                .find(|n| self.view.rect(r, n.rect).contains(pos))
                .map(|n| n.i);
        }
        let camera = self.view;
        let link_at = |point: Pos2| {
            let world = ((point - r.center() - camera.pan) / camera.zoom).to_pos2();
            layout.relations.iter().find(|l| {
                l.near(world, 7. / camera.zoom) || l.mid.distance(world) < 11. / camera.zoom
            })
        };
        let graph_drag = !presenting && self.graph_drag(&response, &layout, r, pointer, hit);
        if !graph_drag
            && response.drag_started()
            && !self.pinching
            && self.jump_source.is_none()
            && !self.placing_share()
        {
            let start = ctx
                .input(|i| i.pointer.press_origin())
                .unwrap_or(r.center());
            self.tools.bend = link_at(start)
                .filter(|_| {
                    !layout.nodes.iter().any(|n| {
                        !self.work.doc.topics[n.i].graph_open()
                            && self.view.rect(r, n.rect).contains(start)
                    })
                })
                .map(|l| l.index);
            self.drag = layout
                .nodes
                .iter()
                .rev()
                .find(|n| {
                    self.tools.bend.is_none()
                        && self.view.rect(r, n.rect).contains(start)
                        && n.parent.is_some()
                        && (!is_touch || n.i == self.selected)
                })
                .map(|n| Drag {
                    index: n.i,
                    start,
                    current: start,
                });
        }
        if !graph_drag
            && (response.dragged() || response.drag_stopped())
            && let Some(index) = self.tools.bend
            && !self.pinching
            && let Some(link) = layout.relations.iter().find(|l| l.index == index)
            && let Some(pos) = pointer
        {
            if response.drag_started() {
                self.snapshot();
            }
            let v = (pos - r.center() - self.view.pan) / self.view.zoom - link.center.to_vec2();
            if let Some(l) = self.work.doc.links.get_mut(index) {
                l["bend"] = json!([v.x, v.y]);
                if l["route"] == "straight" {
                    l["route"] = json!("curved");
                }
            }
            self.layout_cache = None;
            self.view.fit = false;
            ctx.request_repaint();
        } else if !graph_drag && (response.dragged() || response.drag_stopped()) && !self.pinching {
            if let Some(d) = &mut self.drag {
                if let Some(pos) = pointer.or_else(|| ctx.input(|i| i.pointer.latest_pos())) {
                    d.current = pos;
                }
            } else if response.dragged() {
                self.view.fit = false;
                self.view.pan += response.drag_delta();
            }
        }
        let moving = self
            .drag
            .as_ref()
            .map(|d| self.drag_ranges(d.index))
            .unwrap_or_default();
        let mut drop_zone =
            self.drag
                .as_ref()
                .filter(|d| {
                    !ctx.input(|i| i.modifiers.alt)
                        && self.work.doc.topics.get(d.index).is_some_and(|t| {
                            !matches!(t.string("kind"), Some("callout" | "summary"))
                        })
                })
                .and_then(|d| {
                    DropZone::find(&self.work.doc, &layout, self.view, r, d.index, d.current)
                });
        if let Some(zone) = &mut drop_zone {
            zone.check_selection(&self.work.doc, &moving);
        }
        let dark = self.dark_appearance();
        let bg = canvas::background(&self.work.doc, dark);
        p.rect_filled(r, 0., bg);
        let ppp = ctx.pixels_per_point();
        let size = [
            (r.width() * ppp).ceil() as u32,
            (r.height() * ppp).ceil() as u32,
        ];
        let key = SceneKey {
            rect: r,
            pan: self.view.pan,
            zoom: self.view.zoom,
            ppp,
            dark,
        };
        if let Some((previous, id)) = &self.scene_cache
            && previous == &key
        {
            p.image(*id, r, UV, Color32::WHITE);
        } else if let Some(gpu) = &mut self.gpu {
            let scene = canvas::scene(&self.work.doc, &layout, self.view, r, ppp, dark);
            match gpu.render(&scene, size, bg) {
                Ok(id) => {
                    self.scene_cache = Some((key, id));
                    p.image(id, r, UV, Color32::WHITE);
                }
                Err(e) => {
                    self.notice = Some(e);
                    self.gpu = None;
                    self.gpu_failed = true;
                }
            }
        }
        let picking = (self.jump_source.is_some() || self.placing_share()) && !presenting;
        let pick = picking && response.clicked() && !self.pinching;
        let mods = ctx.input(|i| i.modifiers);
        let multi_click = response.clicked()
            && !self.pinching
            && !picking
            && hit.is_some()
            && (mods.ctrl || mods.command || mods.shift);
        let clicked = response.clicked() && !self.pinching && !picking && !multi_click;
        let z = self.view.zoom;
        // On desktop the canvas itself is a type-to-edit destination, even
        // before there is a TextEdit to advertise an IME cursor.
        #[cfg(not(target_os = "android"))]
        if !presenting
            && self.draft.is_none()
            && !ctx.text_edit_focused()
            && self.writer.is_none()
            && self.pending.is_none()
            && self.notice.is_none()
            && self.overlay.is_none()
            && self.tools.open.is_none()
            && !self.keys.open
            && !self.fonts.open
            && let Some(n) = layout.nodes.iter().find(|n| n.i == self.selected)
        {
            let rect = self.view.rect(r, n.rect).intersect(r);
            if rect.is_positive() {
                ctx.output_mut(|o| {
                    if o.ime.is_none() {
                        o.ime = Some(egui::output::IMEOutput {
                            purpose: egui::IMEPurpose::Normal,
                            rect,
                            cursor_rect: Rect::from_center_size(
                                rect.center(),
                                vec2(1., rect.height().min(20.)),
                            ),
                            should_interrupt_composition: false,
                        });
                    }
                });
            }
        }
        let mut taken = false;
        let mut fold = None;
        let mut open_files = None;
        let mut live = HashSet::new();
        let mut edit_rect = None;
        let mut note_hit = None;
        let mut follow = None;
        let mut follow_inline = None;
        let mut jump_hit = None;
        let mut toggle_inline_task = None;
        let link_pointer = pointer.filter(|_| {
            !presenting
                && !self.pinching
                && self.drag.is_none()
                && self.link_from.is_none()
                && self.jump_source.is_none()
                && (hover || clicked)
                && ctx.input(|i| i.modifiers.is_none())
        });
        let badges = !self
            .work
            .doc
            .style
            .get("filter")
            .is_some_and(|v| v["adornments"] == true);
        let notes: HashSet<String> = self
            .work
            .doc
            .notes
            .iter()
            .filter(|n| !n.body.trim().is_empty())
            .map(|n| n.id.clone())
            .collect();
        let ink = self.appearance_color("ink", tone);
        let surface = self.appearance_color("surface", chrome);
        let highlight = self.appearance_color("accent", accent);
        if !presenting
            && hit.is_none_or(|i| self.work.doc.topics[i].graph_open())
            && let Some(rel) = pointer.and_then(link_at)
        {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            if clicked {
                self.tool_open("Relationship", rel.index);
                taken = true;
            }
        }
        for rel in &layout.relations {
            let mid = self.view.pos(r, rel.mid);
            if !presenting && rel.ends.contains(&self.selected) {
                p.circle_filled(mid, 4., rel.color);
            }
            if let Some(label) = self.work.doc.links[rel.index]["label"]
                .as_str()
                .filter(|s| !s.is_empty())
            {
                if z < 0.35 || !r.expand(64.).contains(mid) {
                    continue;
                }
                let gal = p.layout_no_wrap(label.into(), FontId::proportional(11. * z), ink);
                if clicked
                    && !taken
                    && pointer.is_some_and(|p| Rect::from_center_size(mid, gal.size()).contains(p))
                {
                    self.tool_open("Relationship", rel.index);
                    taken = true;
                }
                p.rect_filled(
                    Rect::from_center_size(mid, gal.size() + vec2(7., 2.)),
                    2.,
                    bg,
                );
                p.galley(mid - gal.size() / 2., gal, ink);
            }
        }
        let mut edit_connector = None;
        let mut collections = Vec::new();
        let mut graph_action = None;
        for n in &layout.nodes {
            if z >= 0.35
                && let Some(text) = self.work.doc.topics[n.i]
                    .string("connectorNote")
                    .filter(|s| !s.is_empty())
                && let Some(edge) = canvas::connector(&self.work.doc, &layout, n)
            {
                let mid = self.view.pos(r, edge.label);
                if r.expand(200. * z).contains(mid) {
                    let gal = p.layout(text.into(), FontId::proportional(12. * z), ink, 225. * z);
                    let area = Rect::from_center_size(mid, gal.size() + vec2(9., 4.) * z);
                    p.rect_filled(area, 3., bg);
                    p.galley(mid - gal.size() / 2., gal, ink);
                    if !presenting
                        && clicked
                        && pointer.is_some_and(|p| area.expand(3.).contains(p))
                    {
                        edit_connector = Some(n.i);
                        taken = true;
                    }
                }
            }
            let rc = self.view.rect(r, n.rect);
            if !rc.intersects(r) {
                continue;
            }
            let sel = !presenting
                && (n.i == self.selected || self.extra.contains(self.work.doc.topics[n.i].id()));
            if rc.height() < 7. && !sel {
                continue;
            }
            if self.work.doc.topics[n.i].graph_open() {
                let (header, action) =
                    self.graph_header(ui, n, rc, ink, sel, !presenting && !picking);
                if action.is_some() {
                    graph_action = action;
                }
                if self.draft.as_ref().is_some_and(|d| d.index == n.i) {
                    edit_rect = Some((n.i, header));
                }
                if !presenting
                    && !taken
                    && clicked
                    && hit == Some(n.i)
                    && let Some(pos) = pointer.filter(|pos| pos.y > header.bottom())
                {
                    taken = true;
                    self.taps = None;
                    if response.double_clicked() {
                        let point = ((pos - r.center() - self.view.pan) / z).to_pos2();
                        let at = canvas::graph::fraction(n.rect, vec2(100., 44.), point);
                        graph_action = Some(graph::Action::Add(n.i, Some(at)));
                    } else {
                        self.select(n.i);
                        self.commit();
                    }
                }
                continue;
            }
            if self.work.doc.topics[n.i].embedded() {
                collections.push((n.i, self.work.doc.topics[n.i].id().to_owned(), rc));
                if sel {
                    p.rect_stroke(
                        rc.expand(3.),
                        7.,
                        Stroke::new(1.5, highlight),
                        egui::StrokeKind::Outside,
                    );
                }
                continue;
            }
            if !sel
                && canvas::text_size(&self.work.doc, &self.work.doc.topics[n.i]) * z < 3.5
                && self.work.doc.topics[n.i].string("graphic").is_none()
            {
                continue;
            }
            let t = self.work.doc.topics[n.i].clone();
            let editing = self
                .draft
                .as_ref()
                .is_some_and(|d| d.index == n.i && d.table.is_none())
                && (!self.outline_active || self.dock != Some(Dock::Outline));
            let c = if let Some(ink) = canvas::themed_color(&self.work.doc, "ink") {
                ink
            } else if dark {
                canvas::mix(n.color, Color32::WHITE, 0.55)
            } else {
                canvas::mix(n.color, Color32::BLACK, 0.70)
            };
            if editing {
                p.rect_stroke(
                    rc,
                    if n.parent.is_none() { 16. } else { 8. },
                    Stroke::new(1.5, highlight),
                    egui::StrokeKind::Inside,
                );
            } else if sel {
                p.rect_stroke(
                    rc.expand(4.),
                    7.,
                    Stroke::new(1.5, highlight),
                    egui::StrokeKind::Outside,
                );
            }
            let mut body = canvas::content(rc, canvas::shape(&self.work.doc, &t), z);
            if self.inline_media(
                &p,
                &t,
                &mut body,
                z,
                c,
                pointer.filter(|_| clicked && !taken && hit == Some(n.i)),
            ) {
                taken = true;
                self.taps = None;
            }
            let container_icon = ((t.collection() || t.graph()) && t.folded()).then(|| {
                let size = 18. * z;
                let center = body.center() + vec2(n.side * (body.width() - size) * 0.5, 0.);
                if n.side < 0. {
                    body.min.x += canvas::TABLE_ICON_SPACE * z;
                } else {
                    body.max.x -= canvas::TABLE_ICON_SPACE * z;
                }
                Rect::from_center_size(center, Vec2::splat(size))
            });
            if !picking && sel && n.i == self.selected && !editing && !t.title.is_empty() {
                let point = rc.right_bottom() + vec2(3., 3.);
                let handle =
                    Rect::from_center_size(point, Vec2::splat(if is_touch { 25. } else { 12. }));
                let width_drag = ui
                    .interact(
                        handle,
                        ui.scope_id().with(("text width", t.id())),
                        Sense::drag(),
                    )
                    .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                if width_drag.hovered()
                    || width_drag.dragged()
                    || pointer.is_some_and(|p| rc.expand(12.).contains(p))
                {
                    p.rect_filled(Rect::from_center_size(point, vec2(8., 6.)), 2., highlight);
                }
                if width_drag.drag_started() {
                    self.snapshot_selection();
                    self.view.fit = false;
                }
                if width_drag.dragged() {
                    let width = canvas::style(&self.work.doc, &t, "textWidth")
                        .and_then(Value::as_f64)
                        .unwrap_or((body.width() / z - 16.) as f64);
                    let new = (width + (width_drag.drag_motion().x / z) as f64).clamp(48., 1200.);
                    for i in self.selected_indices() {
                        let s = self.work.doc.topics[i]
                            .fields
                            .entry("style")
                            .or_insert_with(|| json!({}));
                        if s.is_object() {
                            s["textWidth"] = json!(new);
                        }
                    }
                    self.layout_cache = None;
                }
            }
            if t.string("graphic").is_some() {
                let img = canvas::image_rect(&t, &mut body, z);
                let over = pointer.is_some_and(|pos| img.contains(pos));
                if !presenting
                    && !picking
                    && !editing
                    && self.drag.is_none()
                    && self.link_from.is_none()
                    && ((response.double_clicked() && over && mods.is_none())
                        || ((sel || ui.rect_contains_pointer(img))
                            && images::expand_button(ui, &mut self.icons, img)))
                {
                    self.viewer = Some(images::Viewer::new(images::Source::File(
                        t.string("graphic").unwrap().to_owned(),
                    )));
                    taken = true;
                }
                let tap = clicked && !taken && over && (is_touch || self.reduced);
                let animated = self.graphic(&p, &t, img, over && hover && !is_touch, tap, now);
                if animated {
                    live.insert(t.id().to_owned());
                    if over && clicked {
                        taken = true;
                    }
                }
                if !picking && sel && !editing {
                    let c = highlight;
                    p.rect_stroke(img, 2., Stroke::new(1., c), egui::StrokeKind::Outside);
                    let handle = Rect::from_center_size(
                        img.right_bottom(),
                        Vec2::splat(if is_touch { 30. } else { 17. }),
                    );
                    p.rect_filled(
                        Rect::from_center_size(handle.center(), Vec2::splat(9.)),
                        2.,
                        c,
                    );
                    let resize = ui
                        .interact(
                            handle,
                            ui.scope_id().with(("image-resize", t.id())),
                            Sense::drag(),
                        )
                        .on_hover_cursor(egui::CursorIcon::ResizeNwSe);
                    if resize.drag_started() {
                        self.snapshot_selection();
                        self.resize = Some((n.i, canvas::image_size(&t).x));
                        self.view.fit = false;
                    }
                    if resize.dragged()
                        && let Some((idx, w)) = self.resize
                        && idx == n.i
                    {
                        let delta = resize.drag_motion().x;
                        let width = (w + delta / z).clamp(32., 960.);
                        self.resize = Some((idx, width));
                        for i in self.selected_indices() {
                            let t = &mut self.work.doc.topics[i];
                            if t.string("graphic").is_some() {
                                t.fields.insert("imageWidth".into(), json!(width));
                            }
                        }
                        self.layout_cache = None;
                    }
                    if resize.drag_stopped() {
                        self.resize = None;
                    }
                }
            }
            if badges && let Some(ic) = t.string("icon").and_then(|s| s.strip_prefix("lucide:")) {
                paint_icon(
                    &mut self.icons,
                    &p,
                    ic,
                    Rect::from_center_size(
                        pos2(body.left() + 11. * z, body.center().y),
                        Vec2::splat(18. * z),
                    ),
                    c,
                );
                body.min.x += 24. * z;
            }
            if badges
                && let Some(task) = t.fields.get("task")
                && z > 0.5
            {
                let priority = task["priority"]
                    .as_u64()
                    .map_or(String::new(), |v| format!("P{v} "));
                let progress = if task["rollup"] == true {
                    Some(self.task_stats(n.i).1)
                } else {
                    task["progress"].as_u64()
                };
                let text = format!(
                    "{priority}{}",
                    progress.map_or(String::new(), |v| format!("{v}%"))
                );
                if !text.is_empty() {
                    let gal = p.layout_no_wrap(text, FontId::proportional(10. * z), ink);
                    let b = Rect::from_center_size(rc.center_bottom(), gal.size() + vec2(7., 3.));
                    p.rect_filled(b, 3., surface);
                    p.galley(b.center() - gal.size() / 2., gal, ink);
                }
            }
            if badges && let Some(done) = t.checked {
                let task_rect = Rect::from_center_size(
                    pos2(body.right() - 7. * z, body.center().y),
                    Vec2::splat(15. * z),
                );
                if clicked && pointer.is_some_and(|pos| task_rect.expand(4.).contains(pos)) {
                    self.toggle_task(n.i);
                    taken = true;
                }
                paint_icon(
                    &mut self.icons,
                    &p,
                    if done { "square-check" } else { "square" },
                    task_rect,
                    c,
                );
                body.max.x -= 19. * z;
            }
            if badges && t.attachments().next().is_some() {
                let b = Rect::from_center_size(
                    pos2(body.right() - 9. * z, body.center().y),
                    Vec2::splat(19. * z),
                );
                paint_icon(&mut self.icons, &p, "paperclip", b, c);
                body.max.x -= 22. * z;
                if clicked && pointer.is_some_and(|pos| b.expand(4.).contains(pos)) {
                    open_files = Some(n.i);
                    taken = true;
                }
            }
            if badges && let Some(url) = t.string("link") {
                let b = Rect::from_center_size(
                    self.view
                        .pos(r, canvas::boundary(&self.work.doc, n, n.rect.left_top())),
                    Vec2::splat(19.),
                );
                p.circle_filled(b.center(), 10., surface);
                paint_icon(&mut self.icons, &p, "link", b.shrink(2.), c);
                if clicked && pointer.is_some_and(|pos| b.expand(4.).contains(pos)) {
                    follow = Some((n.i, url.to_owned()));
                    taken = true;
                }
            }
            if !presenting && let Some(links) = t.fields.get("jumpLinks").and_then(Value::as_array)
            {
                for (k, link) in links.iter().take(16).enumerate() {
                    let (Some(page), Some(id)) = (link["page"].as_str(), link["topic"].as_str())
                    else {
                        continue;
                    };
                    let dir = if n.side < 0. { -1. } else { 1. };
                    let angle = vec2(dir, 1.3);
                    let start = self.view.pos(
                        r,
                        canvas::boundary(&self.work.doc, n, n.rect.center() + angle * 1000.),
                    );
                    let end = start
                        + vec2(
                            dir * (19. + 16. * (k % 6) as f32),
                            14. + 17. * (k / 6) as f32,
                        );
                    p.line_segment([start, end], Stroke::new(1.4, highlight));
                    p.circle_filled(end, 8., surface);
                    paint_icon(
                        &mut self.icons,
                        &p,
                        "arrow-up-right",
                        Rect::from_center_size(end, Vec2::splat(16.)),
                        highlight,
                    );
                    if self.jump_source.is_none()
                        && pointer.is_some_and(|pos| {
                            end.distance(pos) <= if is_touch { 14. } else { 10. }
                        })
                    {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                        if clicked {
                            jump_hit = Some((page.to_owned(), id.to_owned()));
                            taken = true;
                        }
                    }
                }
            }
            if badges && notes.contains(t.id()) {
                let point = canvas::boundary(&self.work.doc, n, n.rect.right_top());
                let b = Rect::from_center_size(self.view.pos(r, point), Vec2::splat(19.));
                p.circle_filled(b.center(), 10., surface);
                paint_icon(&mut self.icons, &p, "file-text", b.shrink(2.), c);
                if clicked && pointer.is_some_and(|pos| b.expand(4.).contains(pos)) {
                    note_hit = Some(n.i);
                    taken = true;
                }
            }
            if editing {
                edit_rect = Some((n.i, body));
            } else {
                let color = canvas::style(&self.work.doc, &t, "textColor")
                    .map(|v| canvas::color(v, ink))
                    .unwrap_or(if t.depth == 1 { c } else { ink });
                let font = canvas::text_size(&self.work.doc, &t) * z;
                let family = topic_font(&self.work.doc, &t, &font_family);
                let inline_pointer = link_pointer.filter(|_| !taken && hit == Some(n.i));
                let mut activate_inline = |url: &str| {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    if clicked {
                        follow_inline = Some((n.i, url.to_owned()));
                        taken = true;
                    }
                };
                if n.rich_title
                    && let Some(rich) = crate::topic_markdown::parse(&t.title)
                {
                    let style = markdown::TopicStyle {
                        doc: &self.work.doc,
                        topic: &t,
                        family: &family,
                        bold_weight,
                        color,
                    };
                    let body = n.drawing_width.map_or(body, |width| {
                        Rect::from_center_size(
                            body.center(),
                            vec2((width * z).min(body.width()), body.height()),
                        )
                    });
                    match style.paint(
                        &p,
                        rich,
                        body,
                        font,
                        inline_pointer,
                        &self.math,
                        &self.drawings,
                    ) {
                        Some(markdown::Hit::Link(url)) => activate_inline(&url),
                        Some(markdown::Hit::Drawing(kind, source)) => {
                            ctx.set_cursor_icon(egui::CursorIcon::ZoomIn);
                            if response.double_clicked() {
                                self.viewer = Some(images::Viewer::new(images::Source::Drawing(
                                    kind, source,
                                )));
                                taken = true;
                            }
                        }
                        Some(markdown::Hit::Task(byte)) => {
                            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                            if clicked {
                                toggle_inline_task = Some((n.i, byte));
                                taken = true;
                            }
                        }
                        None => {}
                    }
                } else if let Some(lines) = &n.formula {
                    for run in &lines.runs {
                        let center = body.center() + run.offset * z;
                        let run_rect = if let Some(inline) = run.math
                            && let Some((tex, _)) =
                                writer::texture(&self.math, &ctx, &run.raw, inline)
                        {
                            let rect = Rect::from_center_size(center, run.size * z);
                            p.image(tex.id(), rect, UV, color);
                            if run.link.is_some() {
                                p.line_segment(
                                    [rect.left_bottom(), rect.right_bottom()],
                                    Stroke::new(1., color),
                                );
                            }
                            rect
                        } else {
                            let format = title_format(
                                &self.work.doc,
                                &t,
                                &family,
                                font,
                                color,
                                run.style,
                                run.link.is_some(),
                                false,
                                bold_weight,
                            );
                            let gal = p.layout_job(math_text_job(&run.raw, format));
                            let start =
                                pos2(center.x - run.size.x * z / 2., center.y - gal.size().y / 2.);
                            let rect = Rect::from_min_size(start, gal.size());
                            p.galley(rect.min, gal, color);
                            rect
                        };
                        if let Some(url) = run.link.as_deref()
                            && inline_pointer.is_some_and(|pos| run_rect.contains(pos))
                        {
                            activate_inline(url);
                        }
                    }
                } else {
                    let (gal, links) = title_galley(
                        &p,
                        n.preview.as_deref().unwrap_or(&t.title),
                        font,
                        color,
                        body.width().max(10.),
                        &self.work.doc,
                        &t,
                        &family,
                        bold_weight,
                    );
                    let x = match canvas::style(&self.work.doc, &t, "align").and_then(Value::as_str)
                    {
                        Some("left") => body.left(),
                        Some("right") => body.right(),
                        _ => body.center().x,
                    };
                    let origin = pos2(x, body.center().y - gal.size().y / 2.);
                    // Hit the same shaped glyphs that are painted, including wrapped rows.
                    if !links.is_empty()
                        && let Some(pos) = inline_pointer
                        && let Some(url) = title_link_at(&gal, &links, pos - origin.to_vec2())
                    {
                        activate_inline(url);
                    }
                    p.galley(origin, gal, color);
                }
            }
            if let Some(button) = container_icon {
                paint_icon(
                    &mut self.icons,
                    &p,
                    if t.graph() { "waypoints" } else { "table-2" },
                    button,
                    c,
                );
                if !presenting
                    && !picking
                    && pointer
                        .is_some_and(|p| button.expand(if is_touch { 8. } else { 3. }).contains(p))
                {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    if clicked {
                        fold = Some(n.i);
                        taken = true;
                        self.reveal = true;
                    }
                }
            } else if n.children {
                let center = self.view.pos(r, n.fold_center());
                let radius = (5.5 * z).clamp(4., 10.);
                p.circle_filled(center, radius, bg);
                p.circle_stroke(center, radius, Stroke::new(1., n.color));
                p.line_segment(
                    [center - vec2(2.5, 0.), center + vec2(2.5, 0.)],
                    Stroke::new(1., n.color),
                );
                if t.folded() {
                    p.line_segment(
                        [center - vec2(0., 2.5), center + vec2(0., 2.5)],
                        Stroke::new(1., n.color),
                    );
                }
                if (clicked || (pick && hit.is_none()))
                    && pointer
                        .is_some_and(|pos| pos.distance(center) < if is_touch { 16. } else { 9. })
                {
                    fold = Some(n.i);
                    taken = true;
                }
            }
        }
        self.playing.retain(|id, _| live.contains(id));
        if !presenting
            && !picking
            && self.link_from.is_none()
            && self.folded_link_buttons(ui, &layout, r, highlight, surface)
        {
            ctx.request_discard("reveal hidden connection");
            return;
        }
        if picking && hover {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            if let Some(n) = layout.nodes.iter().find(|n| Some(n.i) == hit) {
                p.rect_stroke(
                    self.view.rect(r, n.rect).expand(4.),
                    7.,
                    Stroke::new(2.5, highlight),
                    egui::StrokeKind::Outside,
                );
            }
        }
        if pick && let Some(i) = hit {
            if self.placing_share() {
                self.select(i);
            } else {
                self.finish_jump_link(i, &ctx);
            }
            return;
        }
        // Finish painting the old layout before a drop can reorder its topic
        // indices. If egui has no passes left, it still presents a complete map.
        if response.drag_stopped()
            && let Some(d) = self.drag.take()
            && !self.pinching
            && (d.current - d.start).length() > 4.
            && let Some(n) = layout.nodes.iter().find(|n| n.i == d.index)
            && let Some(parent) = n.parent
        {
            let delta = (d.current - d.start) / self.view.zoom;
            let pos = n.rect.center() - layout.nodes[parent].rect.center() + delta;
            self.commit();
            self.view.fit = false;
            if let Some(zone) = &drop_zone {
                if let Some(slot) = zone.slot {
                    let manual = self
                        .work
                        .doc
                        .style
                        .get("layout")
                        .is_some_and(|v| v["balanced"] == false);
                    let sides = zone.sides(&layout, d.current, manual);
                    if moving.is_empty() {
                        self.move_topic(d.index, slot, sides);
                    } else {
                        self.move_selection(&moving, slot, sides);
                    }
                }
            } else {
                if moving.is_empty() {
                    self.snapshot();
                } else {
                    self.snapshot_selection();
                }
                if !self.move_group(&layout, d.index, delta, &moving) {
                    self.place_dragged(&layout, d.index, pos);
                }
            }
            ctx.request_discard("show updated node positions");
            ctx.request_repaint();
            return;
        }
        if let Some(i) = edit_connector {
            self.select(i);
            self.connector_editor();
        }
        if let Some((page, topic)) = jump_hit {
            self.follow_jump_link(&page, &topic, &ctx);
            return;
        }
        if let Some((topic, byte)) = toggle_inline_task {
            self.select(topic);
            let mut title = self.work.doc.topics[topic].title.clone();
            if crate::topic_markdown::toggle_task(&mut title, byte) {
                self.snapshot();
                self.work.doc.topics[topic].title = title;
            }
            return;
        }
        if let Some((from, url)) = follow_inline {
            self.select(from);
            self.follow_link(&url, &ctx);
            return;
        }
        if let Some((from, url)) = follow {
            self.select(from);
            self.follow_link(&url, &ctx);
            return;
        }
        if let Some(i) = note_hit {
            self.select(i);
            self.open_writer(&ctx);
        }
        if let Some(action) = graph_action {
            self.graph_action(action);
            ctx.request_repaint();
            return;
        }
        if let Some(from) = self.graph_edge_source().or(self.link_from)
            && let Some(n) = layout.nodes.iter().find(|n| n.i == from)
            && let Some(to) = pointer
        {
            let start = self.view.rect(r, n.rect).center();
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            let stroke = Stroke::new(1.7, highlight);
            p.extend(egui::Shape::dashed_line(&[start, to], stroke, 6., 4.));
            if let Some(target) =
                hit.and_then(|i| layout.nodes.iter().find(|n| n.i == i && i != from))
            {
                p.rect_stroke(
                    self.view.rect(r, target.rect).expand(4.),
                    8.,
                    stroke,
                    egui::StrokeKind::Outside,
                );
            }
        }
        if presenting {
            return;
        }
        if self.writer.is_none()
            && self.tools.open.is_none()
            && self.overlay.is_none()
            && self.pending.is_none()
            && self.notice.is_none()
            && !self.keys.open
        {
            self.drops(&ctx, &p, &layout, r);
        }
        if drop_zone.as_ref().is_none_or(|zone| zone.slot.is_none())
            && let Some(d) = &self.drag
        {
            for n in layout.nodes.iter().filter(|n| {
                if moving.is_empty() {
                    n.i == d.index
                } else {
                    moving.binary_search_by_key(&n.i, |r| r.start).is_ok()
                }
            }) {
                let ghost = self.view.rect(r, n.rect).translate(d.current - d.start);
                p.rect_filled(ghost, 7., Color32::from_rgba_unmultiplied(66, 131, 118, 70));
                p.rect_stroke(
                    ghost,
                    7.,
                    Stroke::new(1., highlight),
                    egui::StrokeKind::Outside,
                );
            }
        }
        if let Some(zone) = drop_zone {
            zone.paint(&ctx, &p, highlight, surface);
        }
        if let Some(i) = fold {
            self.fold(i);
        }
        if let Some(i) = open_files {
            self.select(i);
            self.dock(Dock::Files);
        }
        if (clicked && !taken) || multi_click {
            if self.outline_active {
                self.commit();
                self.outline_active = false;
            }
            if let Some(i) = hit {
                let tap = cfg!(target_os = "android")
                    && is_touch
                    && mods.is_none()
                    && self.link_from.is_none()
                    && self.jump_source.is_none()
                    && !self.placing_share();
                self.click_topic(i, mods, layout.nodes.iter().map(|n| n.i));
                if tap {
                    self.node_tap(&ctx, i);
                } else if (!cfg!(target_os = "android") || !is_touch)
                    && response.double_clicked()
                    && !(mods.shift || mods.command || mods.ctrl)
                {
                    self.edit();
                }
            } else {
                self.commit();
                self.extra.clear();
                self.link_from = None;
                if response.double_clicked()
                    && let Some(pos) = pointer
                {
                    self.selected = 0;
                    self.add(true, false);
                    let t = &mut self.work.doc.topics[self.selected];
                    t.fields.insert("kind".into(), json!("floating"));
                    if ctx.input(|i| i.modifiers.shift) {
                        t.fields.insert(
                            "style".into(),
                            json!({"shape":"rectangle","fill":"#F6E6AA","textColor":"#423924"}),
                        );
                        t.fields.insert("sticky".into(), json!(true));
                    }
                    let off = (pos - r.center() - self.view.pan) / z;
                    t.fields.insert("pos".into(), json!([off.x, off.y]));
                }
            }
        }
        let open_context = !presenting
            && !self.placing_share()
            && !self.pinching
            && self.jump_source.is_none()
            && response.secondary_clicked();
        let context_topic = response.id.with("context topic");
        let topic_menu = egui::Popup::context_menu(&response);
        let topic_menu = if open_context {
            if let Some(i) = hit {
                ctx.data_mut(|d| {
                    d.insert_temp(context_topic, self.work.doc.topics[i].id().to_owned())
                });
                self.link_from = None;
                if !self.is_selected(i) {
                    self.select(i);
                } else if self.selected != i {
                    self.select_more(i, true);
                }
            }
            if cfg!(target_os = "android")
                && let Some(i) = hit
            {
                self.touch_menu = Some(touch::Menu::Topic(i));
            }
            topic_menu.open_memory(egui::SetOpenCommand::Bool(hit.is_some()))
        } else {
            topic_menu
        };
        if !presenting && !cfg!(target_os = "android") {
            topic_menu.show(|ui| {
                let id = ctx.data(|d| d.get_temp::<String>(context_topic));
                if let Some(i) =
                    id.and_then(|id| self.work.doc.topics.iter().position(|t| t.id() == id))
                {
                    self.topic_menu(ui, i);
                } else {
                    ui.close();
                }
            });
        }
        if (!self.outline_active || self.dock != Some(Dock::Outline))
            && let Some(d) = self.draft.as_mut().filter(|d| d.table.is_none())
            && let Some(n) = layout
                .nodes
                .iter()
                .find(|n| n.i == d.index && !self.work.doc.topics[d.index].embedded())
        {
            let node = self.view.rect(r, n.rect);
            let body = edit_rect
                .filter(|(i, _)| *i == d.index)
                .map(|(_, b)| b)
                .unwrap_or_else(|| node.shrink(6. * z));
            self.topic_editor(ui, body, z, ink, false);
        }
        for (i, id, rect) in collections {
            if !self
                .work
                .doc
                .topics
                .get(i)
                .is_some_and(|t| t.id() == id && t.embedded())
            {
                break;
            }
            if presenting {
                ui.add_enabled_ui(false, |ui| self.render_collection(ui, i, rect, false));
            } else {
                self.render_collection(ui, i, rect, false);
            }
        }
        self.collection_popup(ui);
    }
    fn topic_editor(&mut self, ui: &mut Ui, body: Rect, z: f32, ink: Color32, cell: bool) {
        let ctx = ui.ctx().clone();
        let font_family = self.map_font_id(&ctx);
        let Some(d) = self.draft.as_mut() else {
            return;
        };
        let width = body.width().max(1.);
        let font =
            (canvas::text_size(&self.work.doc, &self.work.doc.topics[d.index]) * z).clamp(10., 42.);
        let box_rect =
            Rect::from_center_size(body.center(), vec2(width, body.height().max(font * 1.4)));
        let enter = ctx.input(|i| {
            i.events.iter().any(|e| match e {
                egui::Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    modifiers,
                    ..
                } => modifiers.is_none(),
                _ => false,
            })
        });
        let id = ui.make_persistent_id(("topic title", self.work.doc.topics[d.index].id()));
        if d.begin {
            // A previous edit of this topic may have left its caret at zero.
            // Reset only on entry, never while the user is moving the caret.
            egui::text_edit::TextEditState::default().store(&ctx, id);
            if cfg!(target_os = "android") {
                // Let input arriving during a node switch reach the new editor this pass.
                ctx.memory_mut(|m| m.request_focus(id));
            }
        }
        let family = topic_font(&self.work.doc, &self.work.doc.topics[d.index], &font_family);
        let before = d.text.len();
        let formatted = markdown::prepare_edit(&ctx, id, &mut d.text);
        let base = egui::TextFormat::simple(FontId::new(font, family), ink);
        let cursor = math_edit::cursor(&ctx, id);
        let mut previews = Vec::new();
        let mut style = |ui: &Ui, text: &dyn egui::TextBuffer, width| {
            math_edit::layout(
                ui,
                text.as_str(),
                width,
                base.clone(),
                egui::Align::Center,
                cursor,
                &mut previews,
            )
        };
        let mut field = ui.new_child(egui::UiBuilder::new().max_rect(box_rect).layout(
            egui::Layout::centered_and_justified(egui::Direction::TopDown),
        ));
        if cell {
            field.shrink_clip_rect(body);
        }
        // The node already provides a touch target. Don't force the 40-point
        // Android button height onto the text and its IME caret.
        if cfg!(target_os = "android") {
            field.spacing_mut().interact_size.y = 0.;
        }
        let out = egui::TextEdit::multiline(&mut d.text)
            .font(base.font_id.clone())
            .desired_rows(1)
            .return_key(self.keys.newline())
            .id(id)
            .cursor_at_end(true)
            .frame(egui::Frame::NONE)
            .margin(0)
            .align(egui::Align2::CENTER_CENTER)
            .text_color(ink)
            .layouter(&mut style)
            .desired_width(width)
            .show(&mut field);
        if d.begin
            && ((cell && self.work.doc.topics[d.index].collection())
                || self.work.doc.topics[d.index].graph_open())
        {
            let mut state = out.state.clone();
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::select_all(&out.galley)));
            state.store(&ctx, id);
        }
        math_edit::paint(
            ui,
            &out,
            &d.text,
            cursor,
            previews,
            &self.math,
            &base.font_id,
            ink,
        );
        let selecting = touch::selection::update(&out, &d.text);
        let edit = out.response;
        if formatted || edit.changed() {
            self.layout_cache = None;
            ctx.request_repaint();
        }
        if (edit.changed() || enter && !d.begin)
            && let Some(sheet) =
                table::Sheet::typed(&d.text, before, ctx.input(|i| i.key_pressed(Key::Enter)))
        {
            d.table = Some(sheet);
            edit.surrender_focus();
        } else if d.begin {
            edit.request_focus();
            d.begin = false;
        } else if ctx.input(|i| i.key_pressed(Key::Escape)) {
            edit.surrender_focus();
            self.commit();
        } else if !cell && d.created && d.text.is_empty() && enter {
            edit.surrender_focus();
            self.add(false, false);
            ctx.request_repaint();
        } else if (edit.lost_focus() && !selecting && self.touch_menu.is_none()) || enter {
            edit.surrender_focus();
            self.commit();
        }
    }
}
impl eframe::App for BigThoughts {
    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        if cfg!(target_os = "android") {
            self.keep_keyboard(ctx, &mut output.platform_output.ime);
        }
    }
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        #[cfg(target_os = "android")]
        {
            android::safe_area(_ctx, raw);
            self.mobile_clipboard(_ctx, raw);
        }
        prefer_unicode_input(&mut raw.events);
        #[cfg(not(target_os = "android"))]
        self.clipboard_shortcuts(_ctx, raw);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // egui's root UI spans the entire viewport, including Android system bars.
        let mut safe_ui;
        let ui = if cfg!(target_os = "android") {
            let safe = ctx.content_rect();
            safe_ui = ui.new_child(egui::UiBuilder::new().max_rect(safe));
            safe_ui.shrink_clip_rect(safe);
            &mut safe_ui
        } else {
            ui
        };
        if self.packages.poll() {
            self.drawings.release_textures();
            self.math.borrow_mut().clear();
            self.layout_cache = None;
            self.scene_cache = None;
        }
        if self.drawings.poll(&ctx) {
            self.layout_cache = None;
            self.scene_cache = None;
        }
        #[cfg(not(target_os = "android"))]
        self.poll_autosave(&ctx);
        #[cfg(not(target_os = "android"))]
        if self.sync_dialog(&ctx) {
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            return;
        }
        #[cfg(target_os = "android")]
        if self.poll_document(&ctx) {
            return;
        }
        #[cfg(target_os = "android")]
        if self.poll_share(&ctx) {
            return;
        }
        self.poll_tabs(&ctx);
        self.poll_drive(&ctx);
        self.poll_taps(&ctx);
        crate::preamble::activate(&self.work);
        // Vello keeps its render target and a pool of GPU buffers until dropped.
        if !self.tabs.editing() {
            self.gpu = None;
            self.scene_cache = None;
            self.math.borrow_mut().clear();
            self.drawings.release_textures();
        } else if self.gpu.is_none()
            && !self.gpu_failed
            && let Some(state) = frame.wgpu_render_state()
        {
            match GpuCanvas::new(state.clone()) {
                Ok(gpu) => self.gpu = Some(gpu),
                Err(error) => {
                    self.gpu_failed = true;
                    self.notice = Some(error);
                }
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            self.poll_api(&ctx);
            self.poll_print();
        }
        self.poll_font(&ctx);
        self.graphics.begin();
        self.poll_media(&ctx);
        if ctx.input(|i| i.viewport().close_requested()) {
            self.finish_writer();
        }
        let compact = ui.available_width() < 700.;
        let caption = if self.tabs.editing() {
            format!(
                "{}{} — BigThoughts",
                self.work.label(),
                if self.work.dirty { " •" } else { "" }
            )
        } else {
            "BigThoughts".into()
        };
        if caption != self.caption {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(caption.clone()));
            self.caption = caption;
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.closing {
            if self.has_unsaved_tabs() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                if self.pending.is_none() {
                    self.action(Action::Quit, &ctx);
                }
            } else {
                self.persist_tabs();
            }
        }
        if self.pending.is_none() && self.show.is_some() {
            self.show_ui(ui);
            return;
        }
        #[cfg(not(target_os = "android"))]
        let updating = self.updater.prompt();
        #[cfg(target_os = "android")]
        let updating = false;
        if !updating
            && !self.placing_share()
            && !self.fonts.open
            && !self.drive.open
            && !self.editing_table()
            && self.viewer.is_none()
        {
            self.shortcuts(&ctx);
        }
        if !self.fonts.open
            && self.viewer.is_none()
            && !self.editing_table()
            && self.writer.is_none()
            && self.tools.open.is_none()
            && !updating
            && self.overlay.is_none()
            && let Some(p) = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()))
        {
            let ext = p
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            if crate::workspace::drive_url(&p)
                || crate::workspace::native(&p)
                || matches!(
                    ext.as_str(),
                    "md" | "itmz" | "zip" | "mm" | "opml" | "xmind" | "json" | "jsonl" | "canvas"
                )
                || p.is_dir()
            {
                self.action(Action::Open(p), &ctx);
                ctx.input_mut(|i| i.raw.dropped_files.clear());
            }
        }
        // When the landscape keyboard is up, prioritize the editor and its thumb row.
        let short_editor =
            cfg!(target_os = "android") && self.draft.is_some() && ui.available_height() < 280.;
        if !short_editor && !self.placing_share() {
            self.top(ui, compact);
        }
        if self.tabs.editing() {
            self.bottom(ui, compact);
            if !short_editor {
                self.pages_bar(ui);
            }
        }
        self.tabs_drawer(ui);
        crate::preamble::activate(&self.work);
        if self.tabs.editing()
            && let Some(which) = self.dock
        {
            if compact {
                egui::Panel::bottom("sheet")
                    .resizable(true)
                    .default_size(310.)
                    .min_size(180.)
                    .show(ui, |ui| self.panel(ui, which));
            } else {
                egui::Panel::right("inspector")
                    .resizable(true)
                    .default_size(318.)
                    .min_size(235.)
                    .show(ui, |ui| self.panel(ui, which));
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                if self.tabs.editing() {
                    self.canvas(ui)
                } else {
                    self.landing(ui)
                }
            });
        #[cfg(not(target_os = "android"))]
        if !self.fonts.open
            && !self.preferences.open
            && !self.drive.open
            && self.writer.is_none()
            && self.viewer.is_none()
            && self.pending.is_none()
            && self.overlay.is_none()
            && self.notice.is_none()
            && !self.keys.open
            && self.draft.is_none()
            && let Some(event) = self.updater.poll(&ctx)
        {
            match event {
                update::Event::Ready => self.action(Action::ApplyUpdate, &ctx),
                update::Event::Notice(text) => self.notice = Some(text),
            }
        }
        #[cfg(not(target_os = "android"))]
        self.maybe_autosave(&ctx);
        if self.pending.is_some() {
            self.overlay = None;
            self.cancel_font_dialog();
        }
        if self.viewer.is_some() && self.pending.is_none() && self.notice.is_none() {
            self.image_dialog(&ctx);
        } else if let Some(menu) = self.touch_menu
            && self.pending.is_none()
            && self.notice.is_none()
        {
            self.touch_actions(&ctx, menu);
        } else if self.drive.open && self.pending.is_none() && self.notice.is_none() {
            self.drive_dialog(&ctx);
        } else if self.collection.modal() && self.pending.is_none() && self.notice.is_none() {
            self.column_dialog(&ctx);
        } else if self.markup_help && self.pending.is_none() && self.notice.is_none() {
            self.markup_reference(&ctx);
        } else if self.preferences.open && self.pending.is_none() && self.notice.is_none() {
            self.preferences_dialog(&ctx);
        } else if self.page_delete.is_some() && self.pending.is_none() {
            self.page_delete_dialog(&ctx);
        } else if self.page_rename.is_some() && self.pending.is_none() {
            self.page_rename_dialog(&ctx);
        } else if self.fonts.open {
            self.font_dialog(&ctx);
        } else if self.tools.open.is_some() {
            self.tools_ui(&ctx);
        } else if self.overlay.is_some() {
            self.overlay_ui(&ctx);
        } else if self.writer.is_some() {
            self.writer_dialog(&ctx);
        } else if self.editing_table() && self.pending.is_none() && self.notice.is_none() {
            self.table_dialog(&ctx);
        } else if self.keys.open {
            self.keys.dialog(&ctx);
        } else if let Some(msg) = self.notice.clone() {
            egui::Modal::new(egui::Id::unique("notice")).show(&ctx, |ui| {
                ui.set_max_width(400.);
                ui.label(msg);
                if modal_actions(ui, |ui| ui.button("OK").clicked()) {
                    self.notice = None;
                }
            });
        } else if !self.autosave_busy()
            && let Some(action) = self.pending.clone()
        {
            egui::Modal::new(egui::Id::unique("unsaved")).show(&ctx, |ui| {
                ui.heading("Save changes?");
                ui.label(self.work.label());
                ui.add_space(8.);
                modal_actions(ui, |ui| {
                    if ui.button("Save").clicked() {
                        self.save(false);
                        if !cfg!(target_os = "android") && !self.work.dirty && !self.work.unsaved {
                            self.pending = None;
                            self.action(action.clone(), &ctx);
                        }
                    }
                    if ui.button("Discard").clicked() {
                        self.pending = None;
                        self.work.dirty = false;
                        self.action(action.clone(), &ctx);
                    }
                    if ui.button("Cancel").clicked() {
                        #[cfg(not(target_os = "android"))]
                        if matches!(action, Action::ApplyUpdate) {
                            self.updater.cancel();
                        }
                        self.pending = None;
                    }
                });
            });
        }
    }
}
