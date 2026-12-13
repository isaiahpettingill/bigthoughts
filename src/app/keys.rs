use super::*;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Chord {
    key: Key,
    flags: u8,
}
impl Chord {
    fn new(key: Key, m: egui::Modifiers) -> Self {
        Self {
            key,
            flags: u8::from(m.command || m.ctrl) + 2 * u8::from(m.shift) + 4 * u8::from(m.alt),
        }
    }
    fn label(self) -> String {
        format!(
            "{}{}{}{}",
            if self.flags & 1 != 0 {
                if cfg!(target_os = "macos") {
                    "Cmd+"
                } else {
                    "Ctrl+"
                }
            } else {
                ""
            },
            if self.flags & 4 != 0 { "Alt+" } else { "" },
            if self.flags & 2 != 0 { "Shift+" } else { "" },
            self.key.name()
        )
    }
}
const DEFAULTS: &[(&str, Key, u8)] = &[
    ("New", Key::N, 1),
    ("Open", Key::O, 1),
    ("Save", Key::S, 1),
    ("Save as", Key::S, 3),
    ("Undo", Key::Z, 1),
    ("Redo", Key::Z, 3),
    ("Redo alternate", Key::Y, 1),
    ("Child", Key::Tab, 0),
    ("Sibling after", Key::Enter, 0),
    ("Sibling before", Key::Enter, 2),
    ("Edit", Key::F2, 0),
    ("Delete branch", Key::Delete, 0),
    ("Fold / unfold", Key::Space, 0),
    ("Link topics", Key::L, 1),
    ("Topic note", Key::T, 1),
    ("Notes pane", Key::T, 3),
    ("Outline", Key::O, 3),
    ("Fit map", Key::Num0, 1),
    ("Move left", Key::ArrowLeft, 0),
    ("Move right", Key::ArrowRight, 0),
    ("Move up", Key::ArrowUp, 0),
    ("Move down", Key::ArrowDown, 0),
    ("Shortcuts", Key::F1, 0),
];
#[derive(Default)]
pub(super) struct Keys {
    pub open: bool,
    editing: Option<usize>,
    bindings: Vec<Chord>,
    message: String,
}
impl Keys {
    fn path() -> PathBuf {
        media::cache_dir().join("shortcuts.json")
    }
    fn defaults() -> Vec<Chord> {
        DEFAULTS
            .iter()
            .map(|&(_, key, flags)| Chord { key, flags })
            .collect()
    }
    pub fn load() -> Self {
        let mut k = Self {
            bindings: Self::defaults(),
            ..Default::default()
        };
        if let Ok(bytes) = media::read_file(&Self::path(), 65536)
            && let Ok(data) = serde_json::from_slice::<Value>(&bytes)
        {
            for (i, (name, _, _)) in DEFAULTS.iter().enumerate() {
                if let Some(key) = data[*name][0].as_str().and_then(Key::from_name)
                    && let Some(flags @ 0..=7) = data[*name][1].as_u64()
                {
                    k.bindings[i] = Chord {
                        key,
                        flags: flags as u8,
                    };
                }
            }
        }
        k
    }
    fn persist(&mut self) {
        let mut data = json!({});
        for ((name, ..), key) in DEFAULTS.iter().zip(&self.bindings) {
            data[*name] = json!([key.key.name(), key.flags]);
        }
        self.message = std::fs::create_dir_all(media::cache_dir())
            .and_then(|_| document::save(&Self::path(), &data.to_string()))
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
    }
    pub fn label(&self, command: &str) -> String {
        DEFAULTS
            .iter()
            .position(|d| d.0 == command)
            .map(|i| self.bindings[i].label())
            .unwrap_or_default()
    }
    fn pressed(ctx: &egui::Context) -> Option<Chord> {
        ctx.input(|i| {
            i.events.iter().find_map(|ev| match ev {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => Some(Chord::new(*key, *modifiers)),
                _ => None,
            })
        })
    }
    pub fn command(&self, ctx: &egui::Context) -> Option<&'static str> {
        let chord = Self::pressed(ctx)?;
        self.bindings
            .iter()
            .position(|&c| c == chord)
            .map(|i| DEFAULTS[i].0)
    }
    pub fn dialog(&mut self, ctx: &egui::Context) {
        if let Some(chord) = Self::pressed(ctx) {
            if chord.key == Key::Escape {
                if self.editing.take().is_none() {
                    self.open = false;
                }
                return;
            }
            if let Some(i) = self.editing {
                if let Some(j) = self.bindings.iter().position(|&c| c == chord)
                    && i != j
                {
                    self.message = format!("{}: {}", chord.label(), DEFAULTS[j].0);
                } else {
                    self.bindings[i] = chord;
                    self.editing = None;
                    self.persist();
                }
            }
        }
        egui::Modal::new(egui::Id::unique("keys")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 48.).clamp(260., 390.));
            ui.heading("Keyboard shortcuts");
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(ctx.content_rect().height() * 0.62)
                .show(ui, |ui| {
                    for (i, (name, ..)) in DEFAULTS.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(*name);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let active = self.editing == Some(i);
                                    let text = if active {
                                        "Press keys…".into()
                                    } else {
                                        self.bindings[i].label()
                                    };
                                    if ui
                                        .add_sized(
                                            [146., 25.],
                                            egui::Button::new(text).selected(active),
                                        )
                                        .clicked()
                                    {
                                        self.editing = if active { None } else { Some(i) };
                                        self.message.clear();
                                    }
                                },
                            );
                        });
                    }
                });
            if !self.message.is_empty() {
                ui.label(&self.message);
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Reset defaults").clicked() {
                    self.bindings = Self::defaults();
                    self.editing = None;
                    self.persist();
                }
                if ui.button("Done").clicked() {
                    self.open = false;
                    self.editing = None;
                }
            });
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_are_distinct() {
        let keys = Keys::defaults();
        for (i, c) in keys.iter().enumerate() {
            assert!(!keys[..i].contains(c));
            assert_eq!(Key::from_name(c.key.name()), Some(c.key));
        }
    }
}
