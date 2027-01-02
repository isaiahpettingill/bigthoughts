use super::*;
mod browser;
use crate::drive::{Account, CONFLICT, Change, File, Folder, Provider, Vault};
use age::secrecy::ExposeSecret;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Instant,
};

enum Output {
    Config(String),
    Vault(Vault),
    Connected(Vault, String, Vec<Folder>, Vec<File>),
    Listing(Vec<Folder>, Vec<File>),
    Files(Vec<File>, String),
    Folders(Vec<Folder>, String),
    Open(Box<Workspace>),
    Saved(PathBuf, Box<Workspace>),
    Reload(Box<Workspace>),
}
enum Event {
    Browser(String),
    Done(Result<Output, String>),
}
#[derive(Default, PartialEq, Eq, Clone, Copy, Hash, Debug)]
enum Form {
    #[default]
    Browse,
    Folder,
    Login,
    Client,
    Remove,
    Reload,
    Password,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Create {
    New,
    Save,
    Copy,
}
impl Create {
    fn action(self) -> &'static str {
        match self {
            Self::New => "Create",
            Self::Save => "Save",
            Self::Copy => "Create copy",
        }
    }
}
#[derive(Default)]
struct Destination {
    selected: Vec<Folder>,
    path: Vec<Folder>,
    children: Vec<Folder>,
    next: String,
}
impl Destination {
    fn parent(path: &[Folder]) -> &str {
        path.last().map_or("root", |f| &f.id)
    }
    fn label(path: &[Folder], provider: Provider) -> String {
        let mut label = String::from(provider.root());
        for folder in path {
            label.push_str(" / ");
            label.push_str(&folder.name);
        }
        label
    }
}
struct Sync {
    path: PathBuf,
    generation: u64,
    rx: mpsc::Receiver<Result<Change, String>>,
}
#[derive(Default)]
pub(super) struct Drive {
    pub open: bool,
    vault: Option<Vault>,
    provider: Provider,
    all_accounts: Vec<Account>,
    accounts: Vec<Account>,
    location: Vec<Folder>,
    folders: Vec<Folder>,
    server_url: String,
    username: String,
    selected: usize,
    form: Form,
    password: String,
    client_id: String,
    client_secret: String,
    #[cfg(target_os = "android")]
    client_dialog: bool,
    query: String,
    create: Option<Create>,
    destination: Destination,
    name: String,
    pub(super) edited_during_save: bool,
    files: Vec<File>,
    next: String,
    chosen: Option<String>,
    recent: Option<(String, String)>,
    error: Option<String>,
    job: Option<mpsc::Receiver<Event>>,
    cancel: Option<Arc<AtomicBool>>,
    sync: Option<Sync>,
    reading: bool,
    reload_source: Option<(PathBuf, u64)>,
}
fn read_config(path: &Path) -> Result<Output, String> {
    let bytes = crate::media::read_file(path, 64 * 1024)?;
    String::from_utf8(bytes)
        .map(Output::Config)
        .map_err(|_| "Invalid OAuth JSON".into())
}
impl Drive {
    fn provider_accounts(&self) -> Vec<Account> {
        self.all_accounts
            .iter()
            .filter(|a| Provider::of(&a.id) == self.provider)
            .cloned()
            .collect()
    }
    fn set_vault(&mut self, v: Vault, connected: Option<&str>) {
        // Keep both providers available to the sync worker, even when only
        // one provider is visible in the account picker.
        self.all_accounts = v.accounts();
        let accounts = self.provider_accounts();
        self.selected = accounts
            .iter()
            .position(|a| match connected {
                Some(id) => a.id == id,
                None => !self.accounts.iter().any(|old| old.id == a.id),
            })
            .unwrap_or(0);
        self.accounts = accounts;
        self.vault = Some(v);
        self.location.clear();
        self.query.clear();
        self.folders.clear();
        self.files.clear();
        self.next.clear();
    }
    fn select_provider(&mut self, provider: Provider) {
        if self.provider != provider {
            self.back();
            self.create = None;
            self.recent = None;
            self.provider = provider;
            self.accounts = self.provider_accounts();
            self.selected = 0;
            self.files.clear();
            self.next.clear();
            self.query.clear();
            self.location.clear();
            self.folders.clear();
        }
    }
    fn connect_webdav(&mut self, ctx: &egui::Context) {
        let vault = self.vault.clone().unwrap();
        let url = self.server_url.clone();
        let user = self.username.trim().to_owned();
        let pass = std::mem::take(&mut self.password);
        self.start(ctx, move |_, _| {
            vault
                .connect_webdav(&url, &user, &pass)
                .map(|(v, id, folders, files)| Output::Connected(v, id, folders, files))
        });
    }
    fn webdav_login(&mut self, ui: &mut Ui) {
        ui.label("WebDAV folder URL");
        modal_field(
            ui,
            egui::TextEdit::singleline(&mut self.server_url)
                .hint_text("https://")
                .desired_width(f32::INFINITY),
        );
        ui.label("Username");
        ui.add(egui::TextEdit::singleline(&mut self.username).desired_width(f32::INFINITY));
        ui.label("Password or app password");
        let field = ui.add(
            egui::TextEdit::singleline(&mut self.password)
                .password(true)
                .desired_width(f32::INFINITY),
        );
        let valid = !self.server_url.trim().is_empty() && !self.username.trim().is_empty();
        modal_actions(ui, |ui| {
            if ui
                .add_enabled(valid, egui::Button::new("Connect"))
                .clicked()
                || valid && field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
            {
                self.connect_webdav(ui.ctx());
            }
            if ui.button("Cancel").clicked() {
                self.back();
                if self.accounts.is_empty() || self.recent.is_some() {
                    self.open = false;
                }
            }
        });
    }
    #[cfg(target_os = "android")]
    pub(super) fn android_config(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        dir: tempfile::TempDir,
    ) {
        self.start(ctx, move |_, _| {
            let _dir = dir;
            read_config(&path)
        });
    }
    fn start(
        &mut self,
        ctx: &egui::Context,
        run: impl FnOnce(mpsc::Sender<Event>, egui::Context) -> Result<Output, String> + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        self.reading = false;
        self.job = Some(rx);
        self.error = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = run(tx.clone(), ctx.clone());
            let _ = tx.send(Event::Done(result));
            ctx.request_repaint();
        });
    }
    fn name_map(&mut self, work: &Workspace, new: bool) {
        self.error = None;
        self.destination = Destination {
            selected: self.location.clone(),
            ..Default::default()
        };
        self.create = Some(if new {
            Create::New
        } else if work.unsaved {
            Create::Save
        } else {
            Create::Copy
        });
        self.name = if new {
            String::new()
        } else {
            crate::picker::suggested_name(work, "bts")
                .trim_end_matches(".bts")
                .to_owned()
        };
    }
    fn browser_login(&mut self, ctx: &egui::Context) {
        let v = self.vault.clone().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(cancel.clone());
        self.start(ctx, move |tx, ctx| {
            v.login(cancel, |url| {
                let _ = tx.send(Event::Browser(url));
                ctx.request_repaint();
            })
            .map(Output::Vault)
        });
    }
    fn list(&mut self, ctx: &egui::Context, more: bool) {
        self.chosen = None;
        let page = if more {
            self.next.clone()
        } else {
            self.files.clear();
            self.next.clear();
            String::new()
        };
        let Some(account) = self.accounts.get(self.selected).cloned() else {
            return;
        };
        let search = self.query.clone();
        self.folders.clear();
        let parent = Destination::parent(&self.location).to_owned();
        self.start(ctx, move |_, _| {
            if Provider::of(&account.id) == Provider::WebDav {
                return account
                    .list_webdav(&parent, &search)
                    .map(|(folders, files)| Output::Listing(folders, files));
            }
            account
                .list(&search, &page)
                .map(|(files, next)| Output::Files(files, next))
        });
        self.reading = true;
    }
    fn load_folders(&mut self, ctx: &egui::Context, more: bool) {
        let account = self.accounts[self.selected].clone();
        let dest = &mut self.destination;
        if !more {
            dest.children.clear();
            dest.next.clear();
        }
        let page = dest.next.clone();
        let parent = Destination::parent(&dest.path).to_owned();
        self.start(ctx, move |_, _| {
            account
                .folders(&parent, &page)
                .map(|(v, next)| Output::Folders(v, next))
        });
    }
    fn folder_picker(&mut self, ui: &mut egui::Ui, icons: &mut crate::media::Icons) {
        let busy = self.job.is_some();
        let dest = &mut self.destination;
        let mut load = None;
        ui.horizontal(|ui| {
            if !dest.path.is_empty()
                && ui
                    .add(icon_button(ui, icons, "arrow-up", "Up", "Up"))
                    .clicked()
            {
                dest.path.pop();
                load = Some(false);
            }
            ui.add(egui::Label::new(Destination::label(&dest.path, self.provider)).truncate());
        });
        if busy {
            ui.spinner();
        } else {
            if self.error.is_some() && ui.button("Retry").clicked() {
                load = Some(true);
            }
            egui::ScrollArea::vertical()
                .id_salt(Destination::parent(&dest.path))
                .max_height((ui.ctx().content_rect().height() - 200.).clamp(60., 360.))
                .show(ui, |ui| {
                    for folder in &dest.children {
                        if ui
                            .add(
                                icon_button(ui, icons, "folder", &folder.name, &folder.name)
                                    .truncate(),
                            )
                            .clicked()
                        {
                            dest.path.push(folder.clone());
                            load = Some(false);
                            break;
                        }
                    }
                    if !dest.next.is_empty() && ui.button("More").clicked() {
                        load = Some(true);
                    }
                });
        }
        let mut close = false;
        modal_actions(ui, |ui| {
            if ui
                .add_enabled(
                    !busy && self.error.is_none() && load.is_none(),
                    egui::Button::new("Select folder"),
                )
                .clicked()
            {
                dest.selected = dest.path.clone();
                close = true;
            }
            close |= ui.button("Cancel").clicked();
        });
        if close {
            self.job = None;
            self.back();
        } else if let Some(more) = load {
            self.load_folders(ui.ctx(), more);
        }
    }
    fn back(&mut self) {
        self.form = Form::Browse;
        self.error = None;
        self.password.clear();
        self.server_url.clear();
        self.username.clear();
        self.client_id.clear();
        self.client_secret.clear();
        self.chosen = None;
        self.reload_source = None;
    }
    fn resume_recent(&mut self, ctx: &egui::Context) -> bool {
        let Some((account, id)) = self.recent.as_ref() else {
            return false;
        };
        let Some(index) = self.accounts.iter().position(|a| a.id == *account) else {
            self.form = Form::Login;
            self.error = Some(format!(
                "Sign in to the {} account for this map.",
                self.provider.name()
            ));
            return true;
        };
        self.selected = index;
        let id = id.clone();
        self.recent = None;
        self.open_file(ctx, self.accounts[index].clone(), id, false);
        true
    }
    fn open_file(&mut self, ctx: &egui::Context, account: Account, file: String, reload: bool) {
        let pass = std::mem::take(&mut self.password);
        self.chosen = Some(file.clone());
        self.start(ctx, move |_, _| {
            let work = Box::new(account.open(&file, pass)?);
            Ok(if reload {
                Output::Reload(work)
            } else {
                Output::Open(work)
            })
        });
        self.reading = true;
    }
}
#[cfg(test)]
#[test]
fn drive_destination_distinguishes_first_save_from_copy() {
    let mut work = Workspace::fresh(Document::new()).unwrap();
    work.doc.topics[0].title = "Statistics".into();
    let mut drive = Drive::default();
    drive.name_map(&work, false);
    assert!(drive.create == Some(Create::Save));
    assert_eq!(drive.name, "Statistics");
    work.unsaved = false;
    drive.name_map(&work, false);
    assert!(drive.create == Some(Create::Copy));
    drive.name_map(&work, true);
    assert!(drive.create == Some(Create::New));
    assert!(drive.name.is_empty());
}
impl BigThoughts {
    pub(super) fn create_drive_map(&mut self, ctx: &egui::Context, new: bool, provider: Provider) {
        self.commit();
        self.drive.select_provider(provider);
        self.drive.location.clear();
        self.drive.back();
        self.drive.name_map(&self.work, new);
        self.browse_drive(ctx);
    }
    pub(super) fn open_drive_recent(&mut self, account: String, id: String, ctx: &egui::Context) {
        if self.focus_drive(&account, &id, ctx) {
            return;
        }
        self.drive.select_provider(Provider::of(&account));
        self.drive.back();
        self.drive.location.clear();
        self.drive.folders.clear();
        self.drive.files.clear();
        self.drive.next.clear();
        self.drive.recent = Some((account, id));
        self.browse_drive(ctx);
    }
    pub(super) fn configure_drive(&mut self, ctx: &egui::Context) {
        self.drive.select_provider(Provider::Google);
        self.drive.form = Form::Client;
        self.browse_drive(ctx);
    }
    pub(super) fn browse_cloud(&mut self, ctx: &egui::Context, provider: Provider) {
        self.drive.select_provider(provider);
        self.drive.back();
        self.drive.location.clear();
        self.browse_drive(ctx);
    }
    fn browse_drive(&mut self, ctx: &egui::Context) {
        self.drive.open = true;
        if self.drive.vault.is_none() && self.drive.job.is_none() {
            #[cfg(target_os = "android")]
            let activity = self.activity.clone();
            self.drive.start(ctx, move |_, _| {
                Vault::load(
                    #[cfg(target_os = "android")]
                    activity,
                )
                .map(Output::Vault)
            });
            return;
        }
        if self.drive.form == Form::Client {
            self.drive.client_id = self.drive.vault.as_ref().unwrap().client_id().into();
            return;
        }
        if self.drive.job.is_none() && self.drive.resume_recent(ctx) {
            return;
        }
        if self.drive.job.is_none() && !self.drive.accounts.is_empty() {
            if let Some(binding) = &self.work.drive
                && let Some(i) = self
                    .drive
                    .accounts
                    .iter()
                    .position(|a| a.id == binding.account)
            {
                self.drive.selected = i;
            }
            self.drive.query.clear();
            if self.drive.create.is_none() {
                self.drive.list(ctx, false);
            }
        }
    }
    pub(super) fn poll_drive(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.drive.job {
            let event = match job.try_recv() {
                Ok(event) => Some(event),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Event::Done(Err("Drive worker stopped".into()))),
            };
            match event {
                None => {}
                Some(Event::Browser(url)) => {
                    #[cfg(target_os = "android")]
                    self.android_url(&url);
                    #[cfg(not(target_os = "android"))]
                    if let Err(e) = open::that_detached(url) {
                        if let Some(cancel) = &self.drive.cancel {
                            cancel.store(true, Ordering::Relaxed);
                        }
                        self.notice = Some(e.to_string());
                    }
                }
                Some(Event::Done(result)) => {
                    self.drive.job = None;
                    self.drive.cancel = None;
                    match result {
                        Err(e) => {
                            if self.drive.chosen.is_some()
                                && e.contains("Incorrect password")
                                && self.drive.form != Form::Reload
                            {
                                self.drive.form = Form::Password;
                            }
                            self.drive.error = Some(e);
                        }
                        Ok(Output::Config(s)) => match Vault::import(&s) {
                            Ok((id, secret)) => {
                                self.drive.client_id = id;
                                self.drive.client_secret = secret;
                            }
                            Err(e) => self.drive.error = Some(e),
                        },
                        Ok(Output::Connected(v, id, folders, files)) => {
                            self.drive.set_vault(v, Some(&id));
                            self.drive.back();
                            self.drive.folders = folders;
                            self.drive.files = files;
                            self.drive.resume_recent(ctx);
                        }
                        Ok(Output::Vault(v)) => {
                            let initial = self.drive.vault.is_none();
                            self.drive.set_vault(v, None);
                            if initial && self.drive.form == Form::Client {
                                self.drive.client_id =
                                    self.drive.vault.as_ref().unwrap().client_id().into();
                                return;
                            }
                            self.drive.back();
                            if self.drive.create.is_none() && !self.drive.resume_recent(ctx) {
                                self.drive.list(ctx, false);
                            }
                        }
                        Ok(Output::Folders(folders, next)) => {
                            self.drive.destination.children.extend(folders);
                            self.drive.destination.next = next;
                        }
                        Ok(Output::Listing(folders, files)) => {
                            self.drive.folders = folders;
                            self.drive.files = files;
                        }
                        Ok(Output::Files(files, next)) => {
                            self.drive.files.extend(files);
                            self.drive.next = next;
                        }
                        Ok(Output::Saved(path, mut w))
                            if self.tabs.editing()
                                && self.work.unsaved
                                && self.work.path == path =>
                        {
                            // First save binds this tab without replacing its undo history or view.
                            self.work.drive = w.drive.take();
                            self.work.unsaved = false;
                            self.work.dirty = self.drive.edited_during_save;
                            if let Some(binding) = &mut self.work.drive {
                                if self.work.dirty {
                                    binding.edited();
                                }
                                self.recent.drive(binding);
                            }
                            self.drive.back();
                            self.drive.create = None;
                            self.drive.open = false;
                            self.refresh_tab_path();
                            std::thread::spawn(move || drop(w));
                        }
                        Ok(Output::Open(w) | Output::Saved(_, w)) => {
                            self.drive.create = None;
                            self.drive.back();
                            self.drive.open = false;
                            if self.drive_slot(&w, ctx) {
                                self.load_result(Ok(*w), ctx);
                            }
                        }
                        Ok(Output::Reload(w)) => {
                            let source = self.drive.reload_source.take();
                            self.drive.back();
                            self.drive.open = false;
                            if let Some((path, generation)) = source
                                && path == self.work.path
                                && self
                                    .work
                                    .drive
                                    .as_ref()
                                    .is_some_and(|b| b.generation == generation)
                                && self.draft.is_none()
                                && self.writer.is_none()
                            {
                                self.apply_remote(*w, ctx);
                            } else {
                                self.notice = Some("Map changed during reload".into());
                            }
                        }
                    }
                }
            }
        }
        let idle = self.touch_menu.is_none()
            && self.draft.is_none()
            && self.writer.is_none()
            && self.drag.is_none()
            && self.tools.open.is_none()
            && self.overlay.is_none()
            && self.page_rename.is_none()
            && self.page_delete.is_none()
            && self.show.is_none()
            && !self.fonts.open
            && self.jump_source.is_none()
            && !ctx.input(|i| i.pointer.any_down());
        let safe = idle && !self.drive.open && self.pending.is_none() && !ctx.text_edit_focused();
        if let Some(job) = self.drive.sync.take() {
            let result = match job.rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => {
                    self.drive.sync = Some(job);
                    return;
                }
                Err(_) => Err("Drive sync stopped".into()),
            };
            let active = self.work.path == job.path;
            let work = if active {
                Some(&mut self.work)
            } else {
                self.drive_parked().find(|w| w.path == job.path)
            };
            if let Some(w) = work
                && let Some(d) = &mut w.drive
            {
                d.uploading = false;
                d.error = None;
                let unchanged = d.generation == job.generation;
                match result {
                    Ok(Change::Uploaded(file)) => {
                        if d.uploaded(file, job.generation) {
                            w.dirty = false;
                        }
                    }
                    Ok(Change::Same) => {
                        if unchanged {
                            d.defer();
                        }
                    }
                    Ok(Change::Downloaded(new)) => {
                        if !unchanged || w.dirty {
                            d.conflict = true;
                            d.error = Some(CONFLICT.into());
                        } else if active && safe {
                            self.apply_remote(*new, ctx);
                        } else {
                            d.next = Instant::now();
                        }
                    }
                    Err(e) => {
                        d.defer();
                        d.conflict = e == CONFLICT;
                        d.error = Some(e);
                    }
                }
            }
            if active && let Some(action) = self.pending.take() {
                if let Some(e) = self.work.drive.as_ref().and_then(|d| d.error.clone()) {
                    self.notice = Some(e);
                } else {
                    self.action(action, ctx);
                }
            }
        }
        if self.drive.all_accounts.is_empty() {
            return;
        }
        let now = Instant::now();
        let due = |w: &Workspace| {
            w.drive
                .as_ref()
                .is_some_and(|d| !d.conflict && d.next <= now)
        };
        let active = due(&self.work)
            && (if self.work.dirty {
                idle && !self.drive.open || self.pending.is_some()
            } else {
                safe
            });
        let mut wait = None::<Duration>;
        for w in std::iter::once(&self.work).chain(self.tabs.parked_cloud()) {
            if let Some(d) = &w.drive
                && !d.conflict
            {
                let delay = d.next.saturating_duration_since(now);
                wait = Some(wait.map_or(delay, |w| w.min(delay)));
            }
        }
        if let Some(wait) = wait {
            ctx.request_repaint_after(wait.max(Duration::from_millis(500)));
        }
        if active && self.work.dirty {
            self.store_view();
        }
        let w = if active {
            &mut self.work
        } else if let Some(w) = self.drive_parked().find(|w| w.dirty && due(w)) {
            w
        } else {
            return;
        };
        let d = w.drive.as_mut().unwrap();
        d.uploading = w.dirty;
        let id = d.account.clone();
        let file = d.file.clone();
        let generation = d.generation;
        let path = w.path.clone();
        let pass = w
            .password
            .as_ref()
            .map(|p| p.expose_secret().to_string())
            .unwrap_or_default();
        let upload = w.dirty.then(|| w.clone());
        let account = self.drive.all_accounts.iter().find(|a| a.id == id).cloned();
        let (tx, rx) = mpsc::channel();
        self.drive.sync = Some(Sync {
            path,
            generation,
            rx,
        });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let r = account
                .ok_or_else(|| format!("Sign in to {}", Provider::of(&id).name()))
                .and_then(|a| a.sync(file, upload, pass));
            let _ = tx.send(r);
            ctx.request_repaint();
        });
    }
    fn apply_remote(&mut self, mut remote: Workspace, ctx: &egui::Context) {
        // Keep this device's page and camera if the page still exists. History
        // is local to the replaced version and must not resurrect stale edits.
        let page = remote.pages.find(self.work.pages.id());
        let view = self.view;
        let selected = self
            .work
            .doc
            .topics
            .get(self.selected)
            .map(|t| t.id().to_owned());
        if let Some(i) = page {
            remote.pages.turn(&mut remote.doc, i);
        }
        let old = std::mem::replace(&mut self.work, remote);
        self.reset_active_page(ctx);
        self.graphics.clear();
        self.page_tab_focus = None;
        self.undo.clear();
        self.redo.clear();
        self.page_history.clear();
        self.summary = None;
        if page.is_some() {
            self.view = view;
            if let Some(i) = self
                .work
                .doc
                .topics
                .iter()
                .position(|t| Some(t.id()) == selected.as_deref())
            {
                self.selected = i;
            }
        }
        // Last scratch-directory owner: releasing it can remove large media trees.
        std::thread::spawn(move || drop(old));
    }
    #[cfg(target_os = "android")]
    fn android_client_form(&mut self, ctx: &egui::Context) {
        let Some(vault) = self.drive.vault.as_ref() else {
            return;
        };
        let request = if self.drive.client_dialog {
            String::new()
        } else {
            self.drive.client_dialog = true;
            if self.drive.provider == Provider::WebDav {
                json!({"webdav":true,"url":self.drive.server_url,"id":self.drive.username,"error":self.drive.error.take().unwrap_or_default()}).to_string()
            } else {
                json!({
                    "id": self.drive.client_id,
                    "secret": self.drive.client_secret,
                    "saved": vault.client_id(),
                    "error": self.drive.error.take().unwrap_or_default()
                })
                .to_string()
            }
        };
        let result = self.android_drive_client(&request);
        let d = &mut self.drive;
        match result {
            Ok(None) => {
                ctx.request_repaint_after(Duration::from_millis(150));
                return;
            }
            Ok(Some([action, user, password, url]))
                if action == "connect" && d.provider == Provider::WebDav =>
            {
                d.server_url = url;
                d.username = user;
                d.password = password;
                d.connect_webdav(ctx);
            }
            Ok(Some([action, id, secret, _])) if action == "save" => {
                let vault = d.vault.clone().unwrap();
                d.client_id = id.clone();
                d.client_secret.clear();
                d.start(ctx, move |_, _| {
                    vault.configure(id, secret).map(Output::Vault)
                });
            }
            Ok(Some([action, id, secret, _])) if action == "import" => {
                d.client_id = id;
                d.client_secret = secret;
                d.client_dialog = false;
                self.request_document(9);
                ctx.request_repaint();
                return;
            }
            other => {
                d.back();
                d.open = !d.accounts.is_empty() && d.recent.is_none() && other.is_ok();
                if !d.open {
                    d.create = None;
                    d.recent = None;
                }
                match other {
                    Err(message) => self.notice = Some(message),
                    Ok(Some([action, ..])) if action != "cancel" => {
                        self.notice = Some("Cannot open Android account dialog".into())
                    }
                    _ => {}
                }
            }
        }
        d.client_dialog = false;
        ctx.request_repaint();
    }
    pub(super) fn drive_dialog(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "android")]
        if self.drive.job.is_none()
            && self.drive.vault.is_some()
            && (self.drive.form == Form::Client
                || (self.drive.provider == Provider::WebDav
                    && (self.drive.form == Form::Login || self.drive.accounts.is_empty())))
        {
            self.android_client_form(ctx);
            return;
        }
        let mut chosen = None;
        let mut forget = None;
        let mut pick_config = false;
        let mut create = None;
        let editing = self.tabs.editing();
        let binding = self.work.drive.clone();
        let d = &mut self.drive;
        // A file listing keeps the picker in place; opening and signing in
        // still use the dedicated progress/cancel dialog.
        let listing = d.job.is_some() && d.reading && d.chosen.is_none();
        let browse = d.form == Form::Browse
            && d.create.is_none()
            && !d.accounts.is_empty()
            && d.vault.as_ref().is_some_and(|v| {
                d.provider == Provider::WebDav
                    || cfg!(target_os = "android")
                    || !v.client_id().is_empty()
            })
            && (d.job.is_none() || listing);
        let modal = egui::Modal::new(egui::Id::unique((
            "drive",
            d.provider,
            d.form,
            d.create.is_some(),
            d.vault.is_some(),
            d.job.is_some() && !listing && d.form != Form::Folder,
        )))
        .show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 54.).clamp(230., 490.));
            if browse {
                chosen = d.browser(
                    ui,
                    &mut self.icons,
                    &mut self.work,
                    editing,
                    self.draft.is_none() && self.writer.is_none(),
                );
                return;
            }
            ui.heading(d.provider.name());
            if d.form == Form::Folder {
                if let Some(e) = &d.error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                d.folder_picker(ui, &mut self.icons);
                return;
            }
            if d.job.is_some() {
                ui.spinner();
                if (d.reading || d.cancel.is_some())
                    && modal_actions(ui, |ui| ui.button("Cancel").clicked())
                {
                    if let Some(cancel) = &d.cancel {
                        cancel.store(true, Ordering::Relaxed);
                    } else {
                        d.job = None;
                        d.back();
                        d.open = false;
                    }
                }
                return;
            }
            if let Some(e) = &d.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            let Some(vault) = d.vault.as_ref() else {
                if modal_actions(ui, |ui| ui.button("Close").clicked()) {
                    d.open = false;
                    d.back();
                }
                return;
            };
            if vault.session_only {
                ui.weak("Session only · device storage unavailable");
            }
            if d.provider == Provider::WebDav && (d.form == Form::Login || d.accounts.is_empty()) {
                d.webdav_login(ui);
                return;
            }
            let saved = vault.client_id().to_owned();
            if d.provider == Provider::Google
                && !cfg!(target_os = "android")
                && (d.form == Form::Client || saved.is_empty())
            {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Client ID");
                    pick_config = ui.button("Import JSON…").clicked();
                });
                modal_field(
                    ui,
                    egui::TextEdit::singleline(&mut d.client_id).desired_width(f32::INFINITY),
                );
                ui.label("Client secret");
                let reuse = !saved.is_empty() && saved == d.client_id.trim();
                ui.add(
                    egui::TextEdit::singleline(&mut d.client_secret)
                        .password(true)
                        .hint_text(if reuse { "Saved" } else { "" })
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.label("Redirect URI");
                    ui.monospace("http://127.0.0.1:43782/");
                });
                modal_actions(ui, |ui| {
                    if ui
                        .add_enabled(
                            !d.client_id.trim().is_empty()
                                && (reuse || !d.client_secret.trim().is_empty()),
                            egui::Button::new("Save"),
                        )
                        .clicked()
                    {
                        let v = d.vault.clone().unwrap();
                        let id = d.client_id.clone();
                        let secret = std::mem::take(&mut d.client_secret);
                        d.start(ctx, move |_, _| v.configure(id, secret).map(Output::Vault));
                    }
                    if ui.button("Cancel").clicked() {
                        d.back();
                        if saved.is_empty() || d.accounts.is_empty() {
                            d.open = false;
                        }
                    }
                });
                return;
            }
            if d.form == Form::Login || d.accounts.is_empty() {
                #[cfg(not(target_os = "android"))]
                if ui.button("OAuth client…").clicked() {
                    d.client_id = saved;
                    d.form = Form::Client;
                }
                #[cfg(target_os = "android")]
                if !saved.is_empty() && ui.button("Browser sign-in").clicked() {
                    d.browser_login(ctx);
                }
                modal_actions(ui, |ui| {
                    if ui.button("Sign in with Google").clicked() {
                        #[cfg(target_os = "android")]
                        {
                            let v = d.vault.clone().unwrap();
                            d.start(ctx, move |_, _| v.android_login().map(Output::Vault));
                        }
                        #[cfg(not(target_os = "android"))]
                        d.browser_login(ctx);
                    }
                    if ui.button("Cancel").clicked() {
                        d.back();
                        if d.accounts.is_empty() {
                            d.open = false;
                        }
                    }
                });
                return;
            }
            let account = d.accounts[d.selected].clone();
            if let Some(intent) = d.create
                && d.form == Form::Browse
            {
                let provider = d.provider.name();
                ui.label(match intent {
                    Create::New => format!("New map in {provider}"),
                    Create::Save => format!("Save to {provider}"),
                    Create::Copy => format!("Save a copy to {provider}"),
                });
                let previous = d.selected;
                egui::ComboBox::from_id_salt("drive-destination")
                    .selected_text(&account.label)
                    .show_ui(ui, |ui| {
                        for (i, a) in d.accounts.iter().enumerate() {
                            ui.selectable_value(&mut d.selected, i, &a.label);
                        }
                    });
                if previous != d.selected {
                    d.destination = Destination::default();
                    d.error = None;
                }
                ui.horizontal(|ui| {
                    if ui
                        .add(icon_button(
                            ui,
                            &mut self.icons,
                            "folder",
                            "Choose folder…",
                            "Choose folder…",
                        ))
                        .clicked()
                    {
                        d.form = Form::Folder;
                        d.destination.path = d.destination.selected.clone();
                        d.load_folders(ctx, false);
                    }
                    let path = Destination::label(&d.destination.selected, d.provider);
                    ui.add(egui::Label::new(&path).truncate())
                        .on_hover_text(path);
                });
                let field = modal_field(
                    ui,
                    egui::TextEdit::singleline(&mut d.name)
                        .hint_text("Map name")
                        .desired_width(f32::INFINITY),
                );
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                modal_actions(ui, |ui| {
                    let valid = !d.name.trim().is_empty();
                    if ui
                        .add_enabled(valid, egui::Button::new(intent.action()))
                        .clicked()
                        || valid && enter
                    {
                        create = Some(intent);
                    }
                    if ui.button("Cancel").clicked() {
                        d.back();
                        d.open = false;
                    }
                });
                return;
            }
            if d.form != Form::Browse {
                match d.form {
                    Form::Remove => {
                        ui.label(&account.label);
                    }
                    Form::Reload | Form::Password => {
                        if d.form == Form::Reload {
                            ui.label(format!(
                                "Discard local edits and reload from {}?",
                                d.provider.name()
                            ));
                        }
                        ui.label("Map password");
                        modal_field(
                            ui,
                            egui::TextEdit::singleline(&mut d.password).password(true),
                        );
                    }
                    _ => {}
                }
                modal_actions(ui, |ui| {
                    match d.form {
                        Form::Remove => {
                            if ui.button("Remove account").clicked() {
                                forget = Some(account.id);
                            }
                        }
                        Form::Password => {
                            if ui.button("Open").clicked() {
                                d.open_file(ctx, account, d.chosen.clone().unwrap(), false);
                            }
                        }
                        Form::Reload => {
                            if ui.button("Reload").clicked()
                                && let Some(b) = &binding
                                && let Some(a) =
                                    d.all_accounts.iter().find(|a| a.id == b.account).cloned()
                            {
                                d.reload_source = Some((self.work.path.clone(), b.generation));
                                d.open_file(ctx, a, b.file.id.clone(), true);
                            }
                        }
                        _ => {}
                    }
                    if ui.button("Cancel").clicked() {
                        d.back();
                    }
                });
                return;
            }
        });
        if modal.should_close() && browse {
            d.job = None;
            d.open = false;
            d.back();
        } else if modal.should_close() && d.form == Form::Folder {
            d.job = None;
            d.back();
        } else if modal.should_close() && d.job.is_none() {
            d.open = false;
            d.back();
        }
        if !d.open {
            d.create = None;
            d.recent = None;
        }
        if pick_config {
            #[cfg(target_os = "android")]
            self.request_document(9);
            #[cfg(not(target_os = "android"))]
            self.drive.start(ctx, move |_, _| {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("OAuth JSON", &["json"])
                    .pick_file()
                else {
                    return Ok(Output::Config(String::new()));
                };
                read_config(&path)
            });
        }
        if let Some((account, file)) = chosen {
            if self.focus_drive(&account.id, &file.id, ctx) {
                self.drive.open = false;
            } else {
                self.drive.recent = None;
                self.drive.open_file(ctx, account, file.id, false);
            }
        }
        if let Some(id) = forget {
            if self.work.drive.as_ref().is_some_and(|d| d.account == id)
                || self
                    .drive_parked()
                    .any(|w| w.drive.as_ref().is_some_and(|d| d.account == id))
            {
                self.drive.error = Some("Close this account’s maps first".into());
            } else {
                let v = self.drive.vault.clone().unwrap();
                self.drive
                    .start(ctx, move |_, _| v.forget(&id).map(Output::Vault));
            }
        }
        if let Some(intent) = create.filter(|_| self.drive.open) {
            let work = if intent == Create::New {
                None
            } else {
                self.commit();
                self.store_view();
                Some(self.work.clone())
            };
            let d = &mut self.drive;
            d.edited_during_save = false;
            let a = d.accounts[d.selected].clone();
            let name = d.name.trim().to_owned();
            let parent = Destination::parent(&d.destination.selected).to_owned();
            d.start(ctx, move |_, _| {
                let work = if let Some(work) = work {
                    work
                } else {
                    let mut doc = themes::new_map();
                    doc.topics[0].title = if crate::workspace::native(Path::new(&name)) {
                        Path::new(&name)
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or(&name)
                            .to_owned()
                    } else {
                        name.clone()
                    };
                    Workspace::fresh(doc)?
                };
                let path = work.path.clone();
                let uploaded = Box::new(a.create(work, name, &parent)?);
                Ok(if intent == Create::Save {
                    Output::Saved(path, uploaded)
                } else {
                    Output::Open(uploaded)
                })
            });
        }
    }
}
