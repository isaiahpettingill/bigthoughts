use super::*;
use crate::drawing::Kind;

pub(in crate::app) enum Source {
    File(String),
    Drawing(Kind, String),
}

// Keep high-resolution textures out of the canvas thumbnail cache. Dropping
// the modal also drops its receiver if a decode is still in flight.
pub(in crate::app) struct Viewer {
    source: Source,
    cache: Cache,
    zoom: f32,
    pan: Vec2,
    start: Option<f64>,
}
impl Viewer {
    pub(in crate::app) fn new(source: Source) -> Self {
        Self {
            source,
            cache: Cache::default(),
            zoom: 1.,
            pan: Vec2::ZERO,
            start: None,
        }
    }
    fn show(&mut self, ctx: &egui::Context, doc: &Path, icons: &mut Icons, reduced: bool) -> bool {
        let mut close = false;
        let size = (ctx.content_rect().size() - vec2(48., 48.)).max(vec2(100., 80.));
        let modal = egui::Modal::new(egui::Id::unique("large image")).show(ctx, |ui| {
            ui.set_width(size.x);
            let mut factor = 1.;
            ui.horizontal(|ui| {
                let tap = if cfg!(target_os = "android") {
                    44.
                } else {
                    30.
                };
                if tool(ui, icons, "zoom-out", "Zoom out", false, tap) {
                    factor = 1. / 1.4;
                }
                if tool(ui, icons, "zoom-in", "Zoom in", false, tap) {
                    factor = 1.4;
                }
                if ui.button("Fit").clicked() {
                    self.zoom = 1.;
                    self.pan = Vec2::ZERO;
                }
                if size.x > 300. {
                    ui.label(format!("{:.0}%", 100. * self.zoom));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.button("Close").clicked();
                });
            });
            let height = (size.y - (ui.cursor().top() - ui.max_rect().top())).max(20.);
            let (area, hit) = ui.allocate_exact_size(vec2(size.x, height), Sense::click_and_drag());
            let p = ui.painter_at(area);
            let drawing = matches!(self.source, Source::Drawing(..));
            p.rect_filled(
                area,
                4.,
                if drawing {
                    Color32::WHITE
                } else {
                    ui.visuals().extreme_bg_color
                },
            );
            let edge = (area.size().max_elem() * ctx.pixels_per_point() * 1.5)
                .ceil()
                .clamp(
                    1024.,
                    if cfg!(target_os = "android") {
                        2048.
                    } else {
                        3072.
                    },
                ) as u32;
            self.cache.begin();
            let loaded = match &self.source {
                Source::File(file) => self.cache.get(ctx, doc, file, edge),
                Source::Drawing(kind, source) => {
                    let kind = *kind;
                    let settings = crate::preamble::current();
                    let source = source.clone();
                    self.cache.load(ctx, format!("drawing:{edge}"), move |ctx| {
                        let _scope = crate::preamble::enter(settings);
                        let drawing = crate::drawing::render_cached(kind, &source)?;
                        media::decode(ctx, "diagram.svg", drawing.svg.as_bytes(), edge)
                    })
                }
            };
            let image = match loaded {
                None => {
                    ui.place(
                        Rect::from_center_size(area.center(), Vec2::splat(36.)),
                        egui::Spinner::new(),
                    );
                    return;
                }
                Some(Err(error)) => {
                    ui.place(
                        area,
                        egui::Label::new(
                            egui::RichText::new(error).color(ui.visuals().error_fg_color),
                        ),
                    );
                    return;
                }
                Some(Ok(image)) => image,
            };
            let now = ctx.input(|i| i.time);
            let start = *self.start.get_or_insert(now);
            let (frame, wait) = if reduced {
                (0, None)
            } else {
                tex_index(image, now - start)
            };
            if let Some(wait) = wait {
                ctx.request_repaint_after(wait);
            }
            let tex = &image.frames[frame].tex;
            let native = tex.resolution_vec2();
            let fit = (area.size() / native).min_elem();
            let mut focus = Vec2::ZERO;
            if hit.hovered() {
                let (pinch, scroll) = ctx.input(|i| (i.zoom_delta(), i.smooth_scroll_delta.y));
                factor *= if pinch != 1. {
                    pinch
                } else {
                    (scroll * 0.004).exp()
                };
                focus = hit.hover_pos().unwrap_or(area.center()) - area.center();
            }
            if hit.double_clicked() {
                factor = if self.zoom > 1. { 1. / self.zoom } else { 2. };
            }
            let zoom = (self.zoom * factor).clamp(1., 8.);
            self.pan = focus + (self.pan - focus) * (zoom / self.zoom) + hit.drag_delta();
            self.zoom = zoom;
            let dimensions = native * (fit * self.zoom);
            let limit = ((dimensions - area.size()) * 0.5).max(Vec2::ZERO);
            self.pan = self.pan.clamp(-limit, limit);
            if zoom > 1. {
                hit.on_hover_cursor(egui::CursorIcon::Grab);
            }
            p.image(
                tex.id(),
                Rect::from_center_size(area.center() + self.pan, dimensions),
                UV,
                Color32::WHITE,
            );
        });
        close || modal.should_close()
    }
}

pub(in crate::app) fn expand_button(ui: &mut Ui, icons: &mut Icons, area: Rect) -> bool {
    let side = area.size().min_elem().min(if cfg!(target_os = "android") {
        44.
    } else {
        26.
    });
    if side < 16. {
        return false;
    }
    let rect = Rect::from_min_size(area.right_top() - vec2(side, 0.), Vec2::splat(side));
    ui.place(rect, icon_button(ui, icons, "maximize-2", "", "Expand"))
        .on_hover_text("Expand image")
        .clicked()
}

impl BigThoughts {
    pub(in crate::app) fn preview_menu(&mut self, ui: &mut Ui, i: usize) {
        let Some(t) = self.work.doc.topics.get(i) else {
            return;
        };
        let mut chosen = None;
        if let Some(file) = t.string("graphic")
            && ui.button("Expand image…").clicked()
        {
            chosen = Some(Source::File(file.to_owned()));
        }
        if let Some(rich) = crate::topic_markdown::parse(&t.title) {
            let mut n = 0;
            for block in rich.0 {
                if let crate::topic_markdown::Block::Drawing(kind, source) = block {
                    n += 1;
                    let label = if n == 1 {
                        "Expand diagram…".to_owned()
                    } else {
                        format!("Expand diagram {n}…")
                    };
                    if ui.button(label).clicked() {
                        chosen = Some(Source::Drawing(kind, source));
                    }
                }
            }
        }
        if let Some(source) = chosen {
            ui.close();
            self.viewer = Some(Viewer::new(source));
        }
    }
    pub(in crate::app) fn image_dialog(&mut self, ctx: &egui::Context) {
        if let Some(viewer) = &mut self.viewer
            && viewer.show(ctx, &self.work.path, &mut self.icons, self.reduced)
        {
            self.viewer = None;
        }
    }
}
