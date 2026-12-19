//! Protect account data with the current OS user, never an app password.
use super::*;

#[derive(Clone, Default)]
pub(super) struct Device {
    #[cfg(target_os = "android")]
    pub activity: Option<android_activity::AndroidApp>,
}

impl Device {
    #[cfg(target_os = "linux")]
    pub fn crypt(&self, data: &[u8], seal: bool) -> Result<Vec<u8>> {
        use age::secrecy::ExposeSecret;
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        // Keep only a short key in Secret Service, not the whole account list.
        let attrs = [
            "application",
            "io.github.isaiahpettingill.BigThoughts",
            "purpose",
            "google-drive-v1",
        ];
        let lookup = || {
            Command::new("secret-tool")
                .arg("lookup")
                .args(attrs)
                .output()
                .map_err(err)
        };
        let read = |out: std::process::Output| -> Result<age::x25519::Identity> {
            std::str::from_utf8(&out.stdout)
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .ok_or_else(|| "Drive key unavailable".to_string())
        };
        let result = lookup()?;
        let key = if result.status.success() {
            read(result)?
        } else if seal && result.status.code() == Some(1) && result.stderr.is_empty() {
            let key = age::x25519::Identity::generate();
            let mut child = Command::new("secret-tool")
                .args(["store", "--label=BigThoughts Google Drive"])
                .args(attrs)
                .stdin(Stdio::piped())
                .spawn()
                .map_err(err)?;
            child
                .stdin
                .take()
                .unwrap()
                .write_all(key.to_string().expose_secret().as_bytes())
                .map_err(err)?;
            if !child.wait().map_err(err)?.success() {
                return Err("Secret Service unavailable".into());
            }
            read(lookup()?)?
        } else {
            return Err("Drive key unavailable".into());
        };
        if seal {
            age::encrypt(&key.to_public(), data).map_err(err)
        } else {
            age::decrypt(&key, data).map_err(err)
        }
    }

    #[cfg(target_os = "windows")]
    pub fn crypt(&self, data: &[u8], seal: bool) -> Result<Vec<u8>> {
        use std::ptr::null_mut;
        #[repr(C)]
        struct Blob {
            size: u32,
            data: *mut u8,
        }
        type Ptr = *mut std::ffi::c_void;
        #[link(name = "crypt32")]
        unsafe extern "system" {
            fn CryptProtectData(
                input: *const Blob,
                description: *const u16,
                entropy: *const Blob,
                reserved: Ptr,
                prompt: Ptr,
                flags: u32,
                output: *mut Blob,
            ) -> i32;
            fn CryptUnprotectData(
                input: *const Blob,
                description: *mut *mut u16,
                entropy: *const Blob,
                reserved: Ptr,
                prompt: Ptr,
                flags: u32,
                output: *mut Blob,
            ) -> i32;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LocalFree(p: Ptr) -> Ptr;
        }
        let input = Blob {
            size: data.len().try_into().map_err(err)?,
            data: data.as_ptr().cast_mut(),
        };
        let mut out = Blob {
            size: 0,
            data: null_mut(),
        };
        // DPAPI uses the current Windows login; CRYPTPROTECT_UI_FORBIDDEN=1.
        // Input stays alive for the call, output is owned by LocalAlloc.
        unsafe {
            let ok = if seal {
                CryptProtectData(
                    &input,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    1,
                    &mut out,
                )
            } else {
                CryptUnprotectData(
                    &input,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    1,
                    &mut out,
                )
            };
            if ok == 0 || out.data.is_null() {
                return Err(err(std::io::Error::last_os_error()));
            }
            let bytes = std::slice::from_raw_parts(out.data, out.size as usize).to_vec();
            LocalFree(out.data.cast());
            Ok(bytes)
        }
    }

    // Called only by Drive workers. An empty account means an explicit sign-in;
    // a named account can only obtain a token silently.
    #[cfg(target_os = "android")]
    pub fn drive_token(&self, email: &str) -> Result<String> {
        use jni::{
            JValue, JavaVM, jni_sig, jni_str,
            objects::{JByteArray, JObject},
        };
        let app = self.activity.as_ref().ok_or("No Android activity")?;
        // AndroidApp owns the activity global reference and VM for this call.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
        let bytes = vm
            .attach_current_thread(|env| -> jni::errors::Result<Vec<u8>> {
                let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
                let name = env.new_string(email)?;
                let out = env
                    .call_method(
                        &activity,
                        jni_str!("driveToken"),
                        jni_sig!("(Ljava/lang/String;)[B"),
                        &[JValue::Object(&name)],
                    )?
                    .l()?;
                let out = JByteArray::cast_local(env, out)?;
                env.convert_byte_array(&out)
            })
            .map_err(|_| "Google Play services unavailable")?;
        let [token, error]: [String; 2] =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid Google authorization response")?;
        if error.is_empty() && !token.is_empty() {
            Ok(token)
        } else {
            Err(error)
        }
    }

    #[cfg(target_os = "android")]
    pub fn crypt(&self, data: &[u8], seal: bool) -> Result<Vec<u8>> {
        use jni::{
            JValue, JavaVM, jni_sig, jni_str,
            objects::{JByteArray, JObject},
        };
        let app = self.activity.as_ref().ok_or("No Android activity")?;
        // AndroidApp keeps the activity global reference and VM alive.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
        vm.attach_current_thread(|env| -> jni::errors::Result<Vec<u8>> {
            let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
            let bytes = env.byte_array_from_slice(data)?;
            let out = env
                .call_method(
                    &activity,
                    jni_str!("driveCrypt"),
                    jni_sig!("([BZ)[B"),
                    &[JValue::Object(&bytes), JValue::Bool(seal)],
                )?
                .l()?;
            let out = JByteArray::cast_local(env, out)?;
            env.convert_byte_array(&out)
        })
        .map_err(err)
        .and_then(|out| {
            if out.is_empty() {
                Err("Android Keystore unavailable".into())
            } else {
                Ok(out)
            }
        })
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "android")))]
    pub fn crypt(&self, _: &[u8], _: bool) -> Result<Vec<u8>> {
        Err("Device storage unavailable".into())
    }
}
