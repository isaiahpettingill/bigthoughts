use super::*;
use media::Playback;

#[derive(Default)]
pub(super) struct Player {
    choice: HashMap<String, usize>,
    active: Option<(PathBuf, String, String, String)>,
    texture: Option<egui::TextureHandle>,
    #[cfg(not(target_os = "android"))]
    process: Option<desktop::Stream>,
}
impl BigThoughts {
    fn stop_media(&mut self) {
        self.player.active = None;
        self.player.texture = None;
        #[cfg(not(target_os = "android"))]
        {
            self.player.process = None;
        }
        #[cfg(target_os = "android")]
        {
            let _ = self.android_bytes("stop");
        }
    }
    pub(super) fn play_selected_file(&mut self, rel: &str) -> bool {
        let t = &self.work.doc.topics[self.selected];
        let Some(n) = t
            .attachments()
            .filter(|r| media::playable(r).is_some())
            .position(|r| r == rel)
        else {
            return false;
        };
        let id = t.id().to_owned();
        self.player.choice.insert(id.clone(), n);
        if self
            .player
            .active
            .as_ref()
            .is_some_and(|(_, _, topic, path)| topic == &id && path == rel)
        {
            self.stop_media();
        } else if let Err(e) = self.start_media(&id, rel) {
            self.notice = Some(e);
        }
        self.reveal = true;
        true
    }
    fn start_media(&mut self, topic: &str, rel: &str) -> Result<(), String> {
        let path = document::resolve_media(&self.work.path, rel)?;
        let video = media::playable(rel) == Some(Playback::Video);
        self.stop_media();
        #[cfg(not(target_os = "android"))]
        {
            self.player.process = Some(desktop::Stream::start(&path, video)?);
        }
        #[cfg(target_os = "android")]
        {
            self.android_bytes(&json!({"play":path,"video":video}).to_string())?;
        }
        self.player.active = Some((
            self.work.path.clone(),
            self.work.pages.id().into(),
            topic.into(),
            rel.into(),
        ));
        Ok(())
    }
    pub(super) fn poll_media(&mut self, ctx: &egui::Context) {
        let Some((path, page, topic, rel)) = &self.player.active else {
            return;
        };
        if !self.tabs.editing()
            || *path != self.work.path
            || page != self.work.pages.id()
            || !self
                .work
                .doc
                .topics
                .iter()
                .any(|t| t.id() == topic && t.attachments().any(|r| r == rel))
        {
            self.stop_media();
            return;
        }
        let video = media::playable(rel) == Some(Playback::Video);
        ctx.request_repaint_after(Duration::from_millis(if video { 40 } else { 200 }));
        #[cfg(not(target_os = "android"))]
        let result = self.player.process.as_mut().unwrap().poll();
        #[cfg(target_os = "android")]
        let result = self
            .android_bytes("frame")
            .and_then(|bytes| match bytes.as_slice() {
                [] => Ok(None),
                [0] => Ok(Some(vec![])),
                [1] => Err("Cannot play this attachment".to_owned()),
                _ => Ok(Some(bytes)),
            });
        match result {
            Ok(None) => {}
            Ok(Some(bytes)) if bytes.len() == 384 * 216 * 4 => {
                let frame = egui::ColorImage::from_rgba_unmultiplied([384, 216], &bytes);
                if let Some(tex) = &mut self.player.texture {
                    tex.set(frame, egui::TextureOptions::LINEAR);
                } else {
                    self.player.texture =
                        Some(ctx.load_texture("inline video", frame, egui::TextureOptions::LINEAR));
                }
            }
            other => {
                self.stop_media();
                if let Err(e) = other {
                    self.notice = Some(e);
                }
            }
        }
    }
    pub(super) fn inline_media(
        &mut self,
        p: &egui::Painter,
        t: &document::Topic,
        body: &mut Rect,
        z: f32,
        ink: Color32,
        click: Option<Pos2>,
    ) -> bool {
        let height = media::player_height(t) * z;
        if height <= 0. {
            return false;
        }
        let files: Vec<_> = t
            .attachments()
            .filter(|r| media::playable(r).is_some())
            .collect();
        let n = self.player.choice.get(t.id()).copied().unwrap_or(0) % files.len();
        let rel = files[n];
        let active = self
            .player
            .active
            .as_ref()
            .is_some_and(|(_, _, id, r)| id == t.id() && r == rel);
        let bottom = body.bottom();
        body.max.y -= height;
        let bar = Rect::from_min_max(
            pos2(body.left(), bottom - 46. * z),
            pos2(body.right(), bottom),
        );
        let screen = Rect::from_min_max(pos2(body.left(), body.bottom()), bar.right_top());
        if screen.height() > 4. * z && media::playable(rel) == Some(Playback::Video) {
            p.rect_filled(screen, 3., Color32::BLACK);
            if active && let Some(tex) = &self.player.texture {
                let size = vec2(16., 9.) * (screen.width() / 16.).min(screen.height() / 9.);
                p.image(
                    tex.id(),
                    Rect::from_center_size(screen.center(), size),
                    UV,
                    Color32::WHITE,
                );
            } else {
                paint_icon(
                    &mut self.icons,
                    p,
                    "video",
                    Rect::from_center_size(screen.center(), Vec2::splat(30. * z)),
                    Color32::WHITE,
                );
            }
        }
        let next = files.len() > 1;
        let icon = |x| Rect::from_center_size(pos2(x, bar.center().y), Vec2::splat(21. * z));
        paint_icon(
            &mut self.icons,
            p,
            if active { "square" } else { "play" },
            icon(bar.left() + 20. * z),
            ink,
        );
        if next {
            paint_icon(
                &mut self.icons,
                p,
                "skip-forward",
                icon(bar.right() - 20. * z),
                ink,
            );
        }
        let name = rel.rsplit('/').next().unwrap_or(rel);
        let name = name
            .split_once('-')
            .filter(|(prefix, _)| prefix.len() == 16)
            .map_or(name, |(_, n)| n);
        let mut label = bar;
        label.min.x += 40. * z;
        if next {
            label.max.x -= 42. * z;
        }
        p.with_clip_rect(label).text(
            label.left_center(),
            egui::Align2::LEFT_CENTER,
            name,
            FontId::proportional(13. * z),
            ink,
        );
        if let Some(pos) = click.filter(|pos| bar.contains(*pos) || screen.contains(*pos)) {
            if next && bar.contains(pos) && pos.x > bar.right() - 42. * z {
                if active {
                    self.stop_media();
                }
                self.player
                    .choice
                    .insert(t.id().to_owned(), (n + 1) % files.len());
            } else if active {
                self.stop_media();
            } else if let Err(e) = self.start_media(t.id(), rel) {
                self.notice = Some(e);
            }
            p.ctx().request_repaint();
            return true;
        }
        false
    }
}

#[cfg(not(target_os = "android"))]
mod desktop {
    use super::*;
    use std::{
        io::Read,
        process::{Child, Command, Stdio},
        sync::mpsc::{Receiver, sync_channel},
    };
    pub(super) struct Stream {
        audio: Child,
        video: Option<(Child, Receiver<Vec<u8>>)>,
    }
    impl Drop for Stream {
        fn drop(&mut self) {
            for child in
                std::iter::once(&mut self.audio).chain(self.video.as_mut().map(|v| &mut v.0))
            {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
    fn decoder(name: &str, path: &Path) -> Command {
        // Never probe playlists, URL protocols or arbitrary input devices.
        let mut cmd = Command::new(name);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let format = match path
            .extension()
            .unwrap()
            .to_string_lossy()
            .to_ascii_lowercase()
            .as_str()
        {
            "ogg" | "oga" | "opus" => "ogg",
            "mp3" => "mp3",
            "wav" => "wav",
            "flac" => "flac",
            "webm" => "matroska",
            _ => "mov",
        };
        cmd.stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::null())
            .args([
                "-loglevel",
                "error",
                "-protocol_whitelist",
                "file",
                "-f",
                format,
                "-threads",
                "2",
            ]);
        cmd
    }
    impl Stream {
        pub(super) fn start(path: &Path, video: bool) -> Result<Self, String> {
            let audio = decoder("ffplay", path)
                .args(["-autoexit", "-nodisp", "-vn", "-i"])
                .arg(path)
                .spawn()
                .map_err(|e| format!("ffplay: {e}"))?;
            let mut stream = Self { audio, video: None };
            if video {
                const FILTER: &str = "fps=25,scale=384:216:force_original_aspect_ratio=decrease,pad=384:216:(ow-iw)/2:(oh-ih)/2";
                let mut child = decoder("ffmpeg", path)
                    .arg("-i")
                    .arg(path)
                    .args([
                        "-an", "-vf", FILTER, "-threads", "1", "-pix_fmt", "rgba", "-f",
                        "rawvideo", "pipe:1",
                    ])
                    .stdout(Stdio::piped())
                    .spawn()
                    .map_err(|e| format!("ffmpeg: {e}"))?;
                let mut pipe = child.stdout.take().unwrap();
                let (tx, rx) = sync_channel(1);
                std::thread::spawn(move || {
                    // ffmpeg can emit an initial burst even with -re. Clock the
                    // fixed-rate output, not input packets or UI repaints.
                    let mut deadline = None;
                    loop {
                        if let Some(at) = deadline {
                            std::thread::sleep(at - std::time::Instant::now());
                        }
                        let mut frame = vec![0; 384 * 216 * 4];
                        if pipe.read_exact(&mut frame).is_err() {
                            break;
                        }
                        deadline = Some(
                            deadline.unwrap_or_else(std::time::Instant::now)
                                + Duration::from_millis(40),
                        );
                        if matches!(
                            tx.try_send(frame),
                            Err(std::sync::mpsc::TrySendError::Disconnected(_))
                        ) {
                            break;
                        }
                    }
                });
                stream.video = Some((child, rx));
            }
            Ok(stream)
        }
        pub(super) fn poll(&mut self) -> Result<Option<Vec<u8>>, String> {
            let status = if let Some((child, rx)) = &mut self.video {
                match rx.try_recv() {
                    Ok(frame) => return Ok(Some(frame)),
                    Err(std::sync::mpsc::TryRecvError::Empty) => return Ok(None),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => child.try_wait(),
                }
            } else {
                self.audio.try_wait()
            }
            .map_err(|e| e.to_string())?;
            match status {
                None => Ok(None),
                Some(s) if s.success() => Ok(Some(vec![])),
                _ => Err("Cannot play this attachment".into()),
            }
        }
    }
}
