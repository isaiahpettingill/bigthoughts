use super::*;
use std::sync::mpsc::{self, Receiver, TryRecvError};

const TAB_LIMIT: usize = 64;
mod session;
use session::Source;

fn tab_row(
    ui: &mut Ui,
    width: f32,
    title: &str,
    active: bool,
    icon: Option<egui::TextureId>,
) -> (egui::Response, egui::Response) {
    let height = if cfg!(target_os = "android") {
        48.
    } else {
        32.
    };
    let (row, _) = ui.allocate_exact_size(vec2(width, height), egui::Sense::hover());
    let mut close = row;
    close.min.x = row.right() - height;
    let mut label = row;
    label.max.x = close.left() - 4.;
    let button = egui::Button::new((title.replace(['\r', '\n'], " "), egui::Atom::grow()))
        .selected(active)
        .truncate();
    let x = match icon {
        Some(id) => egui::Button::image(egui::Image::from_texture((id, Vec2::splat(18.)))),
        None => egui::Button::new("Close").truncate(),
    };
    (
        ui.place(label, button).on_hover_text(title),
        ui.place(close, x.frame_when_inactive(false))
            .on_hover_text("Close tab"),
    )
}

struct Parked {
    work: Workspace,
    history: book::History,
    page_history: HashMap<String, book::History>,
    #[cfg(not(target_os = "android"))]
    autosave: autosave::Autosave,
}

enum State {
    Landing,
    Dormant,
    Loading(PathBuf, Receiver<Result<Option<Workspace>, String>>),
    Ready(Box<Parked>),
    Active,
}
struct Tab {
    state: State,
    source: Option<Source>,
}

pub(super) struct Tabs {
    tabs: Vec<Tab>,
    active: Option<usize>,
    pub drawer: bool,
    placeholder: Workspace,
    session: Option<PathBuf>,
    restore: Option<usize>,
}
impl Tabs {
    pub(super) fn parked_cloud(&self) -> impl Iterator<Item = &Workspace> {
        self.tabs.iter().filter_map(|tab| match &tab.state {
            State::Ready(p) if p.work.drive.is_some() && p.work.dirty => Some(&p.work),
            _ => None,
        })
    }
    pub fn editing(&self) -> bool {
        self.active
            .is_some_and(|i| matches!(self.tabs[i].state, State::Active))
    }
    fn loading(&self) -> bool {
        self.active
            .is_some_and(|i| matches!(self.tabs[i].state, State::Loading(..)))
    }
    fn title(&self, i: usize, work: &Workspace) -> String {
        let (title, dirty) = match &self.tabs[i].state {
            State::Active => (work.label(), work.dirty),
            State::Ready(tab) => (tab.work.label(), tab.work.dirty),
            State::Dormant | State::Loading(..) => (
                self.tabs[i]
                    .source
                    .as_ref()
                    .map(Source::label)
                    .unwrap_or_else(|| "Opening…".into()),
                false,
            ),
            State::Landing => ("New tab".into(), false),
        };
        #[cfg(target_os = "android")]
        let title = match &self.tabs[i].source {
            Some(Source::Document { name, .. }) if !name.is_empty() => name.clone(),
            _ => title,
        };
        if dirty { format!("{title} •") } else { title }
    }
}
fn path_label(path: &Path) -> String {
    let path = if path.ends_with(crate::project::RECORDS) {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into()
}

impl BigThoughts {
    #[cfg(not(target_os = "android"))]
    pub(super) fn set_parked_autosave(&mut self, enabled: bool) {
        for tab in &mut self.tabs.tabs {
            if let State::Ready(parked) = &mut tab.state {
                parked.autosave.set_enabled(enabled);
            }
        }
    }
    pub(super) fn persist_tabs(&self) {
        self.tabs.persist(&self.work);
    }
    pub(super) fn drive_parked(&mut self) -> impl Iterator<Item = &mut Workspace> {
        self.tabs
            .tabs
            .iter_mut()
            .filter_map(|tab| match &mut tab.state {
                State::Ready(p) if p.work.drive.is_some() => Some(&mut p.work),
                _ => None,
            })
    }
    pub(super) fn focus_drive(&mut self, account: &str, id: &str, ctx: &egui::Context) -> bool {
        let index = self.tabs.tabs.iter().position(|tab| {
            match &tab.state {
                State::Ready(p) => p.work.drive.as_ref(),
                State::Active => self.work.drive.as_ref(),
                _ => None,
            }
            .is_some_and(|d| d.account == account && d.file.id == id)
        });
        if let Some(i) = index {
            self.select_tab(i, ctx);
            if let Some(binding) = &self.work.drive {
                self.recent.drive(binding);
            }
            true
        } else {
            false
        }
    }
    pub(super) fn drive_slot(&mut self, work: &Workspace, ctx: &egui::Context) -> bool {
        if let Some(b) = &work.drive
            && let Some(i) = self.tabs.tabs.iter().position(|t| {
                matches!(t.state, State::Dormant)
                    && t.source
                        .as_ref()
                        .is_some_and(|s| s.matches_drive(&b.account, &b.file.id))
            })
        {
            self.park_tab();
            self.tabs.active = Some(i);
            return true;
        }
        self.landing_slot(ctx).is_some()
    }
    #[cfg(target_os = "android")]
    pub(super) fn document_source(&mut self, uri: String, name: String) {
        if let Some(i) = self.tabs.active {
            self.tabs.tabs[i].source = uri
                .starts_with("content://")
                .then_some(Source::Document { uri, name });
            self.persist_tabs();
        }
    }
    #[cfg(target_os = "android")]
    pub(super) fn open_document(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        uri: String,
        name: String,
    ) {
        let existing = self
            .tabs
            .tabs
            .iter()
            .position(|t| matches!(&t.source,Some(Source::Document{uri:u,..}) if u==&uri));
        if let Some(i) = existing
            && !matches!(self.tabs.tabs[i].state, State::Dormant)
        {
            self.select_tab(i, ctx);
            return;
        }
        if let Some(i) = existing.or_else(|| self.landing_slot(ctx)) {
            if self.tabs.active != Some(i) {
                self.park_tab();
                self.tabs.active = Some(i);
            }
            self.begin_tab_open(i, path, ctx);
            self.document_source(uri, name);
        }
    }
    pub(super) fn refresh_tab_path(&mut self) {
        if let Some(i) = self.tabs.active {
            let tab = &mut self.tabs.tabs[i];
            tab.source = Source::saved(&self.work, tab.source.as_ref());
        }
        self.persist_tabs();
    }
    fn park_tab(&mut self) {
        self.collection = Default::default();
        if self.tabs.editing() {
            self.finish_writer();
            self.commit();
            self.store_view();
            self.graphics.clear();
            let state = Parked {
                work: std::mem::replace(&mut self.work, self.tabs.placeholder.clone()),
                history: (
                    std::mem::take(&mut self.undo),
                    std::mem::take(&mut self.redo),
                ),
                page_history: std::mem::take(&mut self.page_history),
                #[cfg(not(target_os = "android"))]
                autosave: std::mem::replace(&mut self.autosave, autosave::Autosave::load()),
            };
            self.tabs.tabs[self.tabs.active.unwrap()].state = State::Ready(Box::new(state));
        }
        self.tabs.active = None;
        self.jump_source = None;
        self.page_rename = None;
        self.page_delete = None;
        self.page_tab_focus = None;
        self.tools = Default::default();
        self.show = None;
        self.overlay = None;
        self.dock = None;
        self.layout_cache = None;
        self.scene_cache = None;
        self.summary = None;
    }
    #[cfg(target_os = "android")]
    pub(super) fn share_maps(&self) -> Vec<(usize, String)> {
        self.tabs
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let w = match &t.state {
                    State::Active => &self.work,
                    State::Ready(p) => &p.work,
                    _ => return None,
                };
                Some((
                    i,
                    format!(
                        "{} · {}",
                        self.tabs.title(i, &self.work),
                        w.doc.topics[0].title.chars().take(48).collect::<String>()
                    ),
                ))
            })
            .collect()
    }
    pub(super) fn select_tab(&mut self, i: usize, ctx: &egui::Context) {
        if i >= self.tabs.tabs.len()
            || (self.tabs.active == Some(i) && !matches!(self.tabs.tabs[i].state, State::Dormant))
        {
            return;
        }
        self.park_tab();
        self.tabs.restore = None;
        self.tabs.active = Some(i);
        let state = std::mem::replace(&mut self.tabs.tabs[i].state, State::Landing);
        match state {
            State::Ready(state) => {
                self.work = state.work;
                (self.undo, self.redo) = state.history;
                self.page_history = state.page_history;
                #[cfg(not(target_os = "android"))]
                {
                    self.autosave = state.autosave;
                    self.sync.status.clear();
                }
                self.tabs.tabs[i].state = State::Active;
                self.reset_active_page(ctx);
            }
            State::Dormant => {
                self.tabs.tabs[i].state = State::Dormant;
                match self.tabs.tabs[i].source.clone().unwrap() {
                    Source::Local(path) => self.begin_tab_open(i, path, ctx),
                    Source::Drive { account, id, .. } => self.open_drive_recent(account, id, ctx),
                    #[cfg(target_os = "android")]
                    Source::Document { uri, .. } => self.reopen_document(&uri),
                }
            }
            other => self.tabs.tabs[i].state = other,
        }
        if self.tabs.tabs[i].source.is_some() {
            self.persist_tabs();
        }
        ctx.request_repaint();
    }
    fn empty_tab(&mut self, ctx: &egui::Context) -> Option<usize> {
        if let Some(i) = self
            .tabs
            .tabs
            .iter()
            .position(|t| matches!(t.state, State::Landing))
        {
            self.select_tab(i, ctx);
            return Some(i);
        }
        if self.tabs.tabs.len() >= TAB_LIMIT {
            self.notice = Some("Tab limit reached".into());
            return None;
        }
        let i = self.tabs.tabs.len();
        self.tabs.tabs.push(Tab {
            state: State::Landing,
            source: None,
        });
        self.select_tab(i, ctx);
        Some(i)
    }
    pub(super) fn new_tab(&mut self, ctx: &egui::Context) {
        self.tabs.drawer = true;
        self.empty_tab(ctx);
    }
    pub(super) fn landing_slot(&mut self, ctx: &egui::Context) -> Option<usize> {
        if let Some(i) = self.tabs.active
            && matches!(self.tabs.tabs[i].state, State::Landing)
        {
            Some(i)
        } else {
            self.empty_tab(ctx)
        }
    }
    pub(super) fn new_map(&mut self, ctx: &egui::Context) {
        if self.landing_slot(ctx).is_some() {
            self.load_result(Workspace::fresh(themes::new_map()), ctx);
        }
    }
    pub(super) fn open_map_tab(&mut self, path: PathBuf, ctx: &egui::Context) {
        #[cfg(target_os = "linux")]
        let path = path
            .to_str()
            .and_then(crate::workspace::kde::local_url)
            .unwrap_or(path);
        let full = crate::workspace::document_path(&path);
        if let Some(i) = self
            .tabs
            .tabs
            .iter()
            .position(|t| matches!(&t.source,Some(Source::Local(p)) if p==&full))
        {
            self.select_tab(i, ctx);
            return;
        }
        if let Some(i) = self.landing_slot(ctx) {
            self.begin_tab_open(i, full, ctx);
        }
    }
    fn begin_tab_open(&mut self, i: usize, path: PathBuf, ctx: &egui::Context) {
        if !cfg!(target_os = "android") {
            self.tabs.tabs[i].source = Some(Source::Local(path.clone()));
        }
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.tabs.tabs[i].state = State::Loading(path.clone(), rx);
        std::thread::spawn(move || {
            let _ = tx.send(Workspace::open_tab(&path));
            ctx.request_repaint();
        });
    }
    pub(super) fn poll_tabs(&mut self, ctx: &egui::Context) {
        if let Some(i) = self.tabs.restore.take()
            && self.tabs.active.is_none()
        {
            self.select_tab(i, ctx);
        }
        for i in 0..self.tabs.tabs.len() {
            let State::Loading(path, rx) = &self.tabs.tabs[i].state else {
                continue;
            };
            let result = match rx.try_recv() {
                Ok(Ok(Some(work))) => Ok(work),
                Ok(Ok(None)) => {
                    let path = path.clone();
                    self.tabs.tabs[i].state = if self.tabs.tabs[i].source.is_some() {
                        State::Dormant
                    } else {
                        State::Landing
                    };
                    if self.tabs.active == Some(i) {
                        self.tools.unlock = Some(path);
                        self.tool_open("Password", 0);
                    }
                    continue;
                }
                Ok(Err(error)) => Err(error),
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => Err("Map loading stopped".into()),
            };
            self.tabs.tabs[i].state = State::Landing;
            if let Ok(work) = &result {
                if crate::workspace::drive_url(work.reopen_path()) {
                    self.tabs.tabs[i].source = Some(Source::Local(work.reopen_path().to_owned()));
                }
            } else if self.tabs.tabs[i].source.is_some() {
                self.tabs.tabs[i].state = State::Dormant;
            }
            #[cfg(not(target_os = "android"))]
            if result.is_ok()
                && let Some(Source::Local(path)) = &self.tabs.tabs[i].source
            {
                self.recent.remember(path);
            }
            if self.tabs.active == Some(i) {
                self.load_result(result, ctx);
            } else if let Ok(work) = result {
                self.tabs.tabs[i].state = State::Ready(Box::new(Parked {
                    work,
                    history: Default::default(),
                    page_history: Default::default(),
                    #[cfg(not(target_os = "android"))]
                    autosave: autosave::Autosave::load(),
                }));
                self.persist_tabs();
            }
        }
    }
    pub(super) fn mark_tab_active(&mut self, ctx: &egui::Context) -> bool {
        if self.tabs.active.is_none() && self.empty_tab(ctx).is_none() {
            return false;
        }
        self.tabs.tabs[self.tabs.active.unwrap()].state = State::Active;
        true
    }
    pub(super) fn has_unsaved_tabs(&self) -> bool {
        (self.tabs.editing() && (self.work.dirty || self.draft.is_some() || self.autosave_busy()))
            || self
                .tabs
                .tabs
                .iter()
                .any(|t| matches!(&t.state, State::Ready(p) if p.work.dirty || parked_busy(p)))
    }
    pub(super) fn select_tab_needing_save(&mut self, ctx: &egui::Context) -> bool {
        if self.tabs.editing() && (self.work.dirty || self.draft.is_some() || self.autosave_busy())
        {
            return true;
        }
        if let Some(i) = self
            .tabs
            .tabs
            .iter()
            .position(|t| matches!(&t.state, State::Ready(p) if p.work.dirty || parked_busy(p)))
        {
            self.select_tab(i, ctx);
            true
        } else {
            false
        }
    }
    pub(super) fn close_map_tab(&mut self, ctx: &egui::Context) {
        if let Some(i) = self.tabs.active {
            self.park_tab();
            self.tabs.tabs.remove(i);
            self.tabs
                .tabs
                .retain(|t| !matches!(t.state, State::Landing));
            if !self.tabs.tabs.is_empty() {
                self.select_tab(i.min(self.tabs.tabs.len() - 1), ctx);
            }
            self.persist_tabs();
        }
    }
    pub(super) fn clear_map_tabs(&mut self) {
        self.park_tab();
        self.tabs.tabs.clear();
        self.persist_tabs();
    }
    pub(super) fn tabs_drawer(&mut self, ui: &mut Ui) {
        if !self.tabs.drawer {
            return;
        }
        let mut choose = None;
        let mut close = None;
        let mut add = false;
        egui::Panel::left("vertical maps")
            .exact_size(if cfg!(target_os = "android") {
                (ui.available_width() * 0.72).min(294.)
            } else {
                (ui.available_width() * 0.36).clamp(135., 224.)
            })
            .resizable(false)
            .show(ui, |ui| {
                egui::Panel::bottom("maps new tab")
                    .exact_size(if cfg!(target_os = "android") {
                        56.
                    } else {
                        37.
                    })
                    .show(ui, |ui| {
                        add = tool(
                            ui,
                            &mut self.icons,
                            "plus",
                            "New tab",
                            false,
                            if cfg!(target_os = "android") {
                                48.
                            } else {
                                30.
                            },
                        );
                    });
                egui::ScrollArea::vertical()
                    .id_salt("open maps")
                    .auto_shrink([false; 2])
                    .show(ui, |ui| {
                        // Measure once: a long label must not widen subsequent rows.
                        let width = ui.available_width();
                        let icon = self
                            .icons
                            .texture(ui.ctx(), "x", ui.visuals().text_color())
                            .map(|t| t.id());
                        for i in 0..self.tabs.tabs.len() {
                            if matches!(self.tabs.tabs[i].state, State::Landing) {
                                continue;
                            }
                            let title = self.tabs.title(i, &self.work);
                            let (tab, x) =
                                tab_row(ui, width, &title, self.tabs.active == Some(i), icon);
                            if tab.clicked() {
                                choose = Some(i);
                            }
                            if x.clicked() {
                                close = Some(i);
                            }
                        }
                    });
            });
        if let Some(i) = close {
            if self.tabs.active != Some(i)
                && matches!(self.tabs.tabs[i].state, State::Dormant | State::Loading(..))
            {
                self.tabs.tabs.remove(i);
                if let Some(active) = &mut self.tabs.active
                    && *active > i
                {
                    *active -= 1;
                }
                self.persist_tabs();
            } else {
                if self.tabs.active != Some(i) {
                    self.select_tab(i, ui.ctx());
                }
                self.action(Action::CloseTab, ui.ctx());
            }
        } else if let Some(i) = choose {
            self.select_tab(i, ui.ctx());
            if cfg!(target_os = "android") {
                self.tabs.drawer = false;
            }
        }
        if add {
            self.new_tab(ui.ctx());
            if cfg!(target_os = "android") {
                self.tabs.drawer = false;
            }
        }
    }
    pub(super) fn landing(&mut self, ui: &mut Ui) {
        let mut new = false;
        let mut open = false;
        let mut selected = None;
        let rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(rect, 0., ui.visuals().panel_fill);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                let offset = (rect.height() * 0.30).min(180.);
                ui.add_space(if cfg!(target_os = "android") {
                    offset.min((rect.height() - 310.).max(0.))
                } else {
                    offset
                });
                ui.heading("BigThoughts");
                ui.add_space(8.);
                if self.tabs.loading() {
                    ui.spinner();
                    return;
                }
                let target = if cfg!(target_os = "android") {
                    ui.spacing_mut().item_spacing.y = 10.;
                    vec2(ui.available_width().min(240.), 52.)
                } else {
                    Vec2::ZERO
                };
                let button = |text: &'static str| egui::Button::new(text).min_size(target);
                new = ui.add(button("New map")).clicked();
                open = ui.add(button("Open map…")).clicked();
                if ui.add(button("Google Drive…")).clicked() {
                    self.browse_cloud(ui.ctx(), crate::drive::Provider::Google);
                }
                if ui.add(button("WebDAV…")).clicked() {
                    self.browse_cloud(ui.ctx(), crate::drive::Provider::WebDav);
                }
                if !self.recent.entries().is_empty() {
                    ui.add_space(12.);
                    ui.strong("Recent maps");
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for entry in self.recent.entries().iter().take(5) {
                                if entry.button(ui) {
                                    selected = Some(entry.clone());
                                }
                            }
                        });
                }
            });
        });
        if new {
            self.new_map(ui.ctx());
        } else if open {
            self.pick(ui.ctx(), false);
        } else if let Some(entry) = selected {
            self.open_recent(entry, ui.ctx());
        }
    }
    #[cfg(not(target_os = "android"))]
    pub(super) fn new_window(&mut self, map: bool) {
        let result = (|| -> std::io::Result<()> {
            #[cfg(target_os = "linux")]
            let executable = update::running_appimage()
                .map(Ok)
                .unwrap_or_else(std::env::current_exe)?;
            #[cfg(not(target_os = "linux"))]
            let executable = std::env::current_exe()?;
            let mut cmd = std::process::Command::new(executable);
            cmd.env_remove("BIGTHOUGHTS_API_TOKEN")
                .env_remove("BIGTHOUGHTS_API_PORT");
            #[cfg(target_os = "linux")]
            if update::running_appimage().is_some() {
                for key in [
                    "APPIMAGE",
                    "APPDIR",
                    "OWD",
                    "ARGV0",
                    "APPIMAGE_EXTRACT_AND_RUN",
                    "LD_LIBRARY_PATH",
                ] {
                    cmd.env_remove(key);
                }
            }
            let mut child = cmd
                .arg(if map {
                    "--new-map-window"
                } else {
                    "--new-window"
                })
                .spawn()?;
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(())
        })();
        if let Err(error) = result {
            self.notice = Some(error.to_string());
        }
    }
}
fn parked_busy(tab: &Parked) -> bool {
    #[cfg(not(target_os = "android"))]
    {
        tab.autosave.busy()
    }
    #[cfg(target_os = "android")]
    {
        let _ = tab;
        false
    }
}
