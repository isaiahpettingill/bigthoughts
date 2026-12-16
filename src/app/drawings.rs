use super::*;
use crate::drawing::{self, Kind};
use std::{cell::RefCell, sync::mpsc};

use crate::drawing::Key;
struct Job {
    key: Key,
    settings: std::sync::Arc<crate::preamble::Settings>,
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
    cache: HashMap<Key, (Preview, u64)>,
    sizes: HashMap<Key, Vec2>,
    clock: u64,
}
#[derive(Clone, Default)]
pub(super) struct Cache(std::rc::Rc<RefCell<Option<Worker>>>);
impl Worker {
    fn start() -> Self {
        let (tx, queue) = mpsc::sync_channel::<Job>(12);
        // Backpressure while minimized: never queue a whole map of RGBA buffers.
        let (done, rx) = mpsc::sync_channel::<Done>(2);
        std::thread::spawn(move || {
            while let Ok(job) = queue.recv() {
                let result = std::panic::catch_unwind(|| {
                    let _scope = crate::preamble::enter(job.settings);
                    let drawing = drawing::render_cached(job.key.0, &job.source)?;
                    use resvg::{tiny_skia, usvg};
                    let tree = usvg::Tree::from_str(&drawing.svg, &usvg::Options::default())
                        .map_err(|e| e.to_string())?;
                    let [w, h] = drawing.size;
                    let scale = (768. / w.max(h)).min(2.5);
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
            sizes: HashMap::new(),
            clock: 0,
        }
    }
}
impl Cache {
    pub fn release_textures(&self) {
        // Dropping the receiver also stops queued work. The shared SVG cache
        // survives, so returning to a map doesn't require recompilation.
        self.0.borrow_mut().take();
    }
    /// Publish worker results before layout starts so geometry and painting see
    /// the same drawing sizes for the entire frame.
    pub fn poll(&self, ctx: &egui::Context) -> bool {
        let mut slot = self.0.borrow_mut();
        let Some(worker) = slot.as_mut() else {
            return false;
        };
        let mut changed = false;
        // Limit staging memory until egui uploads this frame's textures.
        for _ in 0..2 {
            let Ok((key, state)) = worker.rx.try_recv() else {
                break;
            };
            ctx.request_repaint();
            if let Ok((_, size)) = &state {
                if worker.sizes.len() >= 4096
                    && !worker.sizes.contains_key(&key)
                    && let Some(old) = worker.sizes.keys().next().cloned()
                {
                    worker.sizes.remove(&old);
                }
                changed |= worker.sizes.insert(key.clone(), *size) != Some(*size);
            }
            worker.cache.insert(
                key,
                (
                    match state {
                        Ok((pixels, size)) => Preview::Ready(
                            ctx.load_texture("drawing", pixels, egui::TextureOptions::LINEAR),
                            size,
                        ),
                        Err(error) => Preview::Error(error.chars().take(500).collect()),
                    },
                    worker.clock,
                ),
            );
        }
        changed
    }
    pub fn size_hint(&self, kind: Kind, source: &str) -> Option<Vec2> {
        if source.len() > 12 * 1024 {
            return None;
        }
        self.0
            .borrow()
            .as_ref()?
            .sizes
            .get(&drawing::key(kind, source))
            .copied()
    }
    pub fn measure(&self, ctx: &egui::Context, kind: Kind, source: &str) -> Option<Vec2> {
        self.size_hint(kind, source)
            .or_else(|| match self.get(ctx, kind, source) {
                Preview::Ready(_, size) => Some(size),
                _ => None,
            })
    }
    pub fn get(&self, ctx: &egui::Context, kind: Kind, source: &str) -> Preview {
        if source.len() > 12 * 1024 {
            return Preview::Error("Drawing source limit exceeded".into());
        }
        let mut slot = self.0.borrow_mut();
        let worker = slot.get_or_insert_with(Worker::start);
        worker.clock += 1;
        let key = drawing::key(kind, source);
        if let Some((result, used)) = worker.cache.get_mut(&key) {
            *used = worker.clock;
            return result.clone();
        }
        if worker.cache.len() >= 24 {
            if let Some(old) = worker
                .cache
                .iter()
                .filter(|(_, (v, _))| !matches!(v, Preview::Pending))
                .min_by_key(|(_, (_, used))| *used)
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
                settings: crate::preamble::current(),
                source: source.to_owned(),
                ctx: ctx.clone(),
            })
            .is_ok()
        {
            worker.cache.insert(key, (Preview::Pending, worker.clock));
        }
        Preview::Pending
    }
    pub fn block(&self, ui: &mut Ui, kind: Kind, source: &str) {
        match self.get(ui.ctx(), kind, source) {
            Preview::Ready(texture, natural) => {
                let size = drawing::fit(natural, vec2(ui.available_width().min(640.), 380.));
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
