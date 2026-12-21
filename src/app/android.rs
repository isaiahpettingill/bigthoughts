use super::*;
use jni::{JValue, JavaVM, jni_sig, jni_str, objects::JObject};
use std::sync::atomic::{AtomicU64, Ordering};
use tempfile::TempDir;
mod sharing;
pub(super) use sharing::Share;

static INSETS: AtomicU64 = AtomicU64::new(0);
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_bigthoughts_MapActivity_safeArea(
    _: *mut std::ffi::c_void,
    _: *mut std::ffi::c_void,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) {
    let packed = [left, top, right, bottom]
        .into_iter()
        .fold(0u64, |bits, v| (bits << 16) | v.clamp(0, 65535) as u64);
    INSETS.store(packed, Ordering::Relaxed);
}

pub(super) fn safe_area(ctx: &egui::Context, raw: &mut egui::RawInput) {
    let bits = INSETS.load(Ordering::Relaxed);
    let scale = raw
        .viewports
        .get(&raw.viewport_id)
        .and_then(|v| v.native_pixels_per_point)
        .map(|s| s * ctx.zoom_factor())
        .unwrap_or_else(|| ctx.pixels_per_point());
    let inset = |shift: u32| ((bits >> shift) & 0xffff) as f32 / scale;
    let mut safe = egui::SafeAreaInsets::default();
    safe.0.left = inset(48);
    safe.0.top = inset(32);
    safe.0.right = inset(16);
    safe.0.bottom = inset(0);
    raw.safe_area_insets = Some(safe);
}
#[derive(Default)]
pub(super) struct Saf {
    request: Option<(i32, TempDir)>,
    opened: Vec<TempDir>,
}
impl BigThoughts {
    pub(super) fn android_drive_client(
        &self,
        request: &str,
    ) -> Result<Option<[String; 3]>, String> {
        let app = self.activity.as_ref().ok_or("No active Android window")?;
        // AndroidApp keeps the activity global reference and VM alive.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
        let bytes = vm
            .attach_current_thread(|env| -> jni::errors::Result<Vec<u8>> {
                let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
                let input = env.new_string(request)?;
                let out = env
                    .call_method(
                        &activity,
                        jni_str!("driveClient"),
                        jni_sig!("(Ljava/lang/String;)[B"),
                        &[JValue::Object(&input)],
                    )?
                    .l()?;
                let result = jni::objects::JByteArray::cast_local(env, out)?;
                env.convert_byte_array(&result)
            })
            .map_err(|e| e.to_string())?;
        if bytes.is_empty() {
            return Ok(None);
        }
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| "Invalid Android dialog result".into())
    }
    fn exchange(&self, request: &str) -> Result<String, String> {
        String::from_utf8(self.android_bytes(request)?).map_err(|e| e.to_string())
    }
    pub(super) fn android_bytes(&self, request: &str) -> Result<Vec<u8>, String> {
        let app = self.activity.as_ref().ok_or("No active Android window")?;
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
        let bytes = vm
            .attach_current_thread(|env| -> jni::errors::Result<Vec<u8>> {
                let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
                let input = env.new_string(request)?;
                let out = env
                    .call_method(
                        &activity,
                        jni_str!("exchange"),
                        jni_sig!("(Ljava/lang/String;)[B"),
                        &[JValue::Object(&input)],
                    )?
                    .l()?;
                let result = jni::objects::JByteArray::cast_local(env, out)?;
                env.convert_byte_array(&result)
            })
            .map_err(|e| e.to_string())?;
        Ok(bytes)
    }
    pub(super) fn android_url(&mut self, url: &str) {
        let Some(app) = self.activity.as_ref() else {
            return;
        };
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
        if let Err(e) = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
            let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
            let link = env.new_string(url)?;
            env.call_method(
                &activity,
                jni_str!("openWeb"),
                jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(&link)],
            )?;
            Ok(())
        }) {
            self.notice = Some(e.to_string());
        }
    }
    pub(super) fn request_document(&mut self, op: i32) {
        self.request_file(op, crate::workspace::DEFAULT_EXT, None);
    }
    pub(super) fn export_as(&mut self, _name: &str, ext: &str, root: Option<&[usize]>) {
        self.commit();
        self.request_file(7, ext, root);
    }
    pub(super) fn reopen_document(&mut self, uri: &str) {
        self.request_file(10, uri, None);
    }
    fn request_file(&mut self, op: i32, ext: &str, root: Option<&[usize]>) {
        let start = || -> Result<TempDir, String> {
            let dir = crate::project::scratch().map_err(|e| e.to_string())?;
            if op == 2 {
                self.work.copy_as(&dir.path().join("out.bigthoughts"))?;
            }
            if op == 7 {
                crate::export::save(&self.work, &dir.path().join("export"), ext, root)?;
            }
            let title = if op == 10 {
                ext.to_owned()
            } else if let Some([root]) = root {
                crate::picker::topic_name(&self.work.doc.topics[*root].title, ext)
            } else {
                crate::picker::suggested_name(&self.work, ext)
            };
            let app = self.activity.as_ref().ok_or("No active Android window")?;
            // AndroidApp owns the VM and activity global ref for the duration of android_main.
            let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
            vm.attach_current_thread(|env| -> jni::errors::Result<()> {
                let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
                let folder = env.new_string(dir.path().to_string_lossy())?;
                let name = env.new_string(title)?;
                env.call_method(
                    &activity,
                    jni_str!("pickDocument"),
                    jni_sig!("(ILjava/lang/String;Ljava/lang/String;)V"),
                    &[
                        JValue::Int(op),
                        JValue::Object(&folder),
                        JValue::Object(&name),
                    ],
                )?;
                Ok(())
            })
            .map_err(|e| e.to_string())?;
            Ok(dir)
        };
        match start() {
            Ok(dir) => self.saf.request = Some((op, dir)),
            Err(e) => self.notice = Some(e),
        }
    }
    pub(super) fn poll_document(&mut self, ctx: &egui::Context) -> bool {
        let Some((_, dir)) = &self.saf.request else {
            return false;
        };
        let Ok(result) = std::fs::read_to_string(dir.path().join("result")) else {
            ctx.request_repaint_after(Duration::from_millis(150));
            egui::Modal::new(egui::Id::unique("saf")).show(ctx, |ui| {
                ui.spinner();
            });
            return true;
        };
        let (op, dir) = self.saf.request.take().unwrap();
        if let Some(name) = result.strip_prefix("ok:") {
            let file = dir.path().join("input").join(name);
            let uri = || std::fs::read_to_string(dir.path().join("uri")).unwrap_or_default();
            match op {
                1 | 10 => {
                    self.open_document(ctx, file, uri(), name.into());
                    self.saf.opened.push(dir);
                }
                2 if self.work.drive.is_some() => {}
                2 => {
                    self.work.dirty = false;
                    self.work.unsaved = false;
                    self.document_source(uri(), name.into());
                    if let Some(action) = self.pending.take() {
                        self.action(action, ctx);
                    }
                }
                7 => {}
                8 => self.import_android_font(ctx, file, dir),
                9 => self.drive.android_config(ctx, file, dir),
                5 => match media::import_svg(&file) {
                    Ok(_) => self.files = media::vectors(),
                    Err(e) => self.notice = Some(e),
                },
                _ => {
                    if let Err(e) = self.attach(&file, op == 4) {
                        self.notice = Some(e);
                    }
                }
            }
        } else if result != "cancel" {
            if op == 8 {
                self.cancel_font_dialog();
            }
            self.notice = Some(result);
        }
        false
    }
}
