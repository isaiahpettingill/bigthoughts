use super::*;
use crate::drawing::{self, Kind};
use std::{cell::RefCell, sync::mpsc};

type Key = (Kind, String);
struct Job {
    key: Key,
    source: String,
    ctx: egui::Context,
}
type Done = (Key, Result<(egui::ColorImage, Vec2), String>);
#[derive(Clone)]
pub(super) enum Preview {
    Pending,
    Ready(egui::TextureHandle, Vec2),
    Error(String),
}
struct Worker {
    tx: mpsc::SyncSender<Job>,
    rx: mpsc::Receiver<Done>,
    cache: HashMap<Key, Preview>,
}
#[derive(Clone, Default)]
pub(super) struct Cache(std::rc::Rc<RefCell<Option<Worker>>>);
impl Worker {
    fn start() -> Self {
        let (tx, queue) = mpsc::sync_channel::<Job>(12);
        let (done, rx) = mpsc::channel::<Done>();
        std::thread::spawn(move || {
            while let Ok(job) = queue.recv() {
                let result = std::panic::catch_unwind(|| {
                    let drawing = drawing::render(job.key.0, &job.source)?;
                    use resvg::{tiny_skia, usvg};
                    let tree = usvg::Tree::from_str(&drawing.svg, &usvg::Options::default())
                        .map_err(|e| e.to_string())?;
                    let [w, h] = drawing.size;
                    let scale = 960. / w.max(h);
                    let (pw, ph) = (
                        (w * scale).ceil().max(1.) as u32,
                        (h * scale).ceil().max(1.) as u32,
                    );
                    // Keep diagram labels readable over dark map themes.
                    let mut pixels =
                        tiny_skia::Pixmap::new(pw, ph).ok_or("Invalid drawing size")?;
                    pixels.fill(tiny_skia::Color::WHITE);
                    resvg::render(
                        &tree,
                        tiny_skia::Transform::from_scale(scale, scale),
                        &mut pixels.as_mut(),
                    );
                    Ok((
                        egui::ColorImage::from_rgba_premultiplied(
                            [pw as usize, ph as usize],
                            pixels.data(),
                        ),
                        vec2(w, h),
                    ))
                })
                .unwrap_or_else(|_| Err("Drawing renderer failed".into()));
                if done.send((job.key, result)).is_err() {
                    break;
                }
                job.ctx.request_repaint();
            }
        });
        Self {
            tx,
            rx,
            cache: HashMap::new(),
        }
    }
}
impl Cache {
    pub fn get(&self, ctx: &egui::Context, kind: Kind, source: &str) -> Preview {
        if source.len() > 12 * 1024 {
            return Preview::Error("Drawing source limit exceeded".into());
        }
        let mut slot = self.0.borrow_mut();
        let worker = slot.get_or_insert_with(Worker::start);
        while let Ok((key, state)) = worker.rx.try_recv() {
            worker.cache.insert(
                key,
                match state {
                    Ok((pixels, size)) => Preview::Ready(
                        ctx.load_texture("drawing", pixels, egui::TextureOptions::LINEAR),
                        size,
                    ),
                    Err(error) => Preview::Error(error.chars().take(500).collect()),
                },
            );
        }
        let key = (kind, media::digest(source.as_bytes()));
        if let Some(result) = worker.cache.get(&key) {
            return result.clone();
        }
        if worker.cache.len() >= 24 {
            if let Some(old) = worker
                .cache
                .iter()
                .find(|(_, v)| !matches!(v, Preview::Pending))
                .map(|(k, _)| k.clone())
            {
                worker.cache.remove(&old);
            } else {
                return Preview::Pending;
            }
        }
        if worker
            .tx
            .try_send(Job {
                key: key.clone(),
                source: source.to_owned(),
                ctx: ctx.clone(),
            })
            .is_ok()
        {
            worker.cache.insert(key, Preview::Pending);
        }
        Preview::Pending
    }
    pub fn block(&self, ui: &mut Ui, kind: Kind, source: &str) {
        match self.get(ui.ctx(), kind, source) {
            Preview::Ready(texture, natural) => {
                let size = fit(natural, vec2(ui.available_width().min(640.), 380.));
                ui.add(egui::Image::new((texture.id(), size)));
            }
            Preview::Pending => {
                ui.spinner();
            }
            Preview::Error(error) => {
                ui.label(egui::RichText::new(error).color(ui.visuals().error_fg_color));
            }
        }
    }
}
pub(super) fn fit(natural: Vec2, bounds: Vec2) -> Vec2 {
    natural * (bounds.x / natural.x).min(bounds.y / natural.y).max(0.01)
}
