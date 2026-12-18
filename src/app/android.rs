use super::*;
use jni::{JValue, JavaVM, jni_sig, jni_str, objects::JObject};
use tempfile::TempDir;
#[derive(Default)]
pub(super) struct Saf {
    request: Option<(i32, TempDir)>,
    opened: Vec<TempDir>,
}
impl BigThoughts {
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
    fn request_file(&mut self, op: i32, ext: &str, root: Option<&[usize]>) {
        let start = || -> Result<TempDir, String> {
            let dir = crate::project::scratch().map_err(|e| e.to_string())?;
            if op == 2 {
                self.work.copy_as(&dir.path().join("out.bigthoughts"))?;
            }
            if op == 7 {
                crate::export::save(&self.work, &dir.path().join("export"), ext, root)?;
            }
            let title = if let Some([root]) = root {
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
            match op {
                1 => {
                    self.execute(Action::Open(file), ctx);
                    self.saf.opened.push(dir);
                }
                2 if self.work.drive.is_some() => {}
                2 => {
                    self.work.dirty = false;
                    self.work.unsaved = false;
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
