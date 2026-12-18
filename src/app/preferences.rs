use super::*;

#[cfg(not(target_os = "android"))]
use super::api_http::{self, Call, Server};

#[derive(Default)]
pub(super) struct Preferences {
    pub open: bool,
    #[cfg(not(target_os = "android"))]
    local_api: Option<ApiForm>,
}

#[cfg(not(target_os = "android"))]
#[derive(Clone)]
struct ApiSettings {
    enabled: bool,
    port: u16,
    token: String,
}
#[cfg(not(target_os = "android"))]
impl Default for ApiSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            port: api_http::DEFAULT_PORT,
            token: String::new(),
        }
    }
}

#[cfg(not(target_os = "android"))]
impl ApiSettings {
    fn from_json(bytes: &[u8]) -> Option<Self> {
        let value: Value = serde_json::from_slice(bytes).ok()?;
        let enabled = value["enabled"].as_bool()?;
        let port = u16::try_from(value["port"].as_u64()?).ok()?;
        let token = value["token"].as_str().unwrap_or_default();
        if (enabled || !token.is_empty()) && !api_http::valid_token(token) {
            return None;
        }
        Some(Self {
            enabled,
            port,
            token: token.to_owned(),
        })
    }
    fn path() -> PathBuf {
        media::cache_dir().join("local-api.json")
    }
    fn load() -> Self {
        media::read_file(&Self::path(), 4096)
            .ok()
            .and_then(|bytes| Self::from_json(&bytes))
            .unwrap_or_default()
    }
    fn from_env() -> Result<Option<Self>, String> {
        let Some(token) = std::env::var_os("BIGTHOUGHTS_API_TOKEN") else {
            return Ok(None);
        };
        let token = token.to_str().filter(|token|api_http::valid_token(token))
            .ok_or("BIGTHOUGHTS_API_TOKEN must contain 32–256 printable ASCII characters without spaces")?.to_owned();
        let port = match std::env::var("BIGTHOUGHTS_API_PORT") {
            Ok(value) => value
                .parse::<u16>()
                .map_err(|_| "Invalid BIGTHOUGHTS_API_PORT")?,
            Err(std::env::VarError::NotPresent) => api_http::DEFAULT_PORT,
            Err(_) => return Err("Invalid BIGTHOUGHTS_API_PORT".into()),
        };
        Ok(Some(Self {
            enabled: true,
            port,
            token,
        }))
    }
    fn save(&self) -> Result<(), String> {
        let file = Self::path();
        std::fs::create_dir_all(file.parent().unwrap())
            .and_then(|_| {
                document::save(
                    &file,
                    &json!({
                        "enabled":self.enabled,"port":self.port,"token":self.token
                    })
                    .to_string(),
                )
            })
            .map_err(|e| e.to_string())
    }
    fn fresh_token() -> Result<String, String> {
        let mut random = [0; 32];
        getrandom::fill(&mut random).map_err(|e| e.to_string())?;
        Ok(media::digest(&random))
    }
}

#[cfg(not(target_os = "android"))]
pub(super) struct LocalApi {
    settings: ApiSettings,
    server: Option<Server>,
    persist: bool,
}
#[cfg(not(target_os = "android"))]
impl LocalApi {
    pub fn load(ctx: &egui::Context, primary: bool) -> (Self, Option<String>) {
        let mut api = Self {
            settings: ApiSettings::default(),
            server: None,
            persist: primary,
        };
        match ApiSettings::from_env() {
            Ok(Some(settings)) => {
                api.persist = false;
                api.settings = settings;
            }
            Ok(None) if primary => {
                api.settings = ApiSettings::load();
            }
            Ok(None) => (),
            Err(error) => {
                api.persist = false;
                return (api, Some(error));
            }
        }
        let mut error = None;
        if api.settings.enabled {
            match api_http::start(ctx, api.settings.port, &api.settings.token) {
                Ok(server) => api.server = Some(server),
                Err(message) => error = Some(message),
            }
        }
        (api, error)
    }
    pub fn take(&self) -> Option<Call> {
        self.server.as_ref()?.incoming.try_recv().ok()
    }
    fn save(&self, settings: &ApiSettings) -> Result<(), String> {
        if self.persist {
            settings.save()?;
        }
        Ok(())
    }
    fn apply(&mut self, ctx: &egui::Context, enabled: bool, port: u16) -> Result<(), String> {
        let mut settings = ApiSettings {
            enabled,
            port,
            ..self.settings.clone()
        };
        if !enabled {
            // Disabling must stop this listener even if the preferences file cannot be saved.
            self.server = None;
            self.settings = settings;
            return self.save(&self.settings);
        }
        if settings.token.is_empty() {
            settings.token = ApiSettings::fresh_token()?;
        }
        let new_server = if self.server.is_none() || self.settings.port != port {
            Some(api_http::start(ctx, port, &settings.token)?)
        } else {
            None
        };
        self.save(&settings)?;
        if let Some(server) = new_server {
            self.server = Some(server);
        }
        self.settings = settings;
        Ok(())
    }
    fn rotate(&mut self) -> Result<(), String> {
        let settings = ApiSettings {
            token: ApiSettings::fresh_token()?,
            ..self.settings.clone()
        };
        self.save(&settings)?;
        if let Some(server) = &self.server {
            server.set_token(&settings.token);
        }
        self.settings = settings;
        Ok(())
    }
}

#[cfg(not(target_os = "android"))]
struct ApiForm {
    enabled: bool,
    port: String,
    error: Option<String>,
}
#[cfg(not(target_os = "android"))]
impl ApiForm {
    fn new(api: &LocalApi) -> Self {
        Self {
            enabled: api.settings.enabled,
            port: api.settings.port.to_string(),
            error: None,
        }
    }
    fn show(&mut self, ui: &mut Ui, api: &mut LocalApi) {
        ui.strong("Local API");
        ui.checkbox(&mut self.enabled, "Enable local API");
        let port = self.port.trim().parse::<u16>().ok();
        let changed = self.enabled != api.settings.enabled
            || port != Some(api.settings.port)
            || (self.enabled && api.server.is_none());
        ui.horizontal(|ui| {
            ui.label("Port");
            modal_field(
                ui,
                egui::TextEdit::singleline(&mut self.port)
                    .desired_width(74.)
                    .char_limit(5),
            );
            if ui
                .add_enabled(
                    changed && (port.is_some() || !self.enabled),
                    egui::Button::new("Apply"),
                )
                .clicked()
            {
                self.error = api
                    .apply(ui.ctx(), self.enabled, port.unwrap_or(api.settings.port))
                    .err();
                if self.error.is_none() {
                    self.port = api.settings.port.to_string();
                }
            }
        });
        if let Some(server) = &api.server {
            let url = server.url.clone();
            ui.monospace(&url);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Copy endpoint").clicked() {
                    ui.ctx().copy_text(url.clone());
                }
                if ui.button("Copy token").clicked() {
                    ui.ctx().copy_text(api.settings.token.clone());
                }
                if ui.button("Regenerate token").clicked() {
                    self.error = api.rotate().err();
                }
            });
            if ui.button("Open API documentation").clicked() {
                self.error = open::that_detached(format!("{url}/docs"))
                    .err()
                    .map(|e| e.to_string());
            }
        } else {
            ui.weak("Stopped");
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }
}

impl BigThoughts {
    pub(super) fn preferences_entry(&mut self, ui: &mut Ui) {
        if ui.button("Settings").clicked() {
            ui.close();
            self.preferences.open = true;
            #[cfg(not(target_os = "android"))]
            {
                self.preferences.local_api = Some(ApiForm::new(&self.api));
            }
        }
    }
    pub(super) fn preferences_dialog(&mut self, ctx: &egui::Context) {
        let dialog = egui::Modal::new(egui::Id::unique("global preferences")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 36.).clamp(240., 410.));
            ui.heading("Settings");
            #[cfg(not(target_os = "android"))]
            self.autosave_menu(ui);
            let shortcuts = ui.button("Keyboard shortcuts…").clicked();
            let drive = ui.button("Google Drive OAuth client…").clicked();
            #[cfg(not(target_os = "android"))]
            if let Some(form) = &mut self.preferences.local_api {
                ui.separator();
                form.show(ui, &mut self.api);
            }
            ui.separator();
            let close = modal_actions(ui, |ui| ui.button("Close").clicked());
            (close, shortcuts, drive)
        });
        let (close, shortcuts, drive) = dialog.inner;
        if close || shortcuts || drive || dialog.should_close() || self.notice.is_some() {
            self.preferences = Preferences::default();
        }
        if drive {
            self.configure_drive(ctx);
        }
        if shortcuts {
            self.keys.open = true;
        }
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    #[test]
    fn api_pref_requires_explicit_opt_in_and_a_valid_token() {
        assert!(!ApiSettings::default().enabled);
        assert!(ApiSettings::from_json(br#"{"enabled":true,"port":0}"#).is_none());
        let token = ApiSettings::fresh_token().unwrap();
        assert!(api_http::valid_token(&token));
        let valid = json!({"enabled":true,"port":0,"token":token}).to_string();
        assert!(ApiSettings::from_json(valid.as_bytes()).unwrap().enabled);
    }
}
