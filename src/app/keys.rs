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
    ("New tab", Key::T, 1),
    ("Close tab", Key::W, 1),
    ("Close all tabs", Key::W, 3),
    ("New window with map", Key::N, 3),
    ("New window", Key::T, 3),
    ("New page", Key::N, 4),
    ("Print", Key::P, 1),
    ("Open", Key::O, 1),
    ("Save", Key::S, 1),
    ("Save as", Key::S, 3),
    ("Undo", Key::Z, 1),
    ("Redo", Key::Y, 1),
    ("Redo alternate", Key::Z, 3),
    ("Child", Key::Tab, 0),
    ("Sibling after", Key::Enter, 0),
    ("New line", Key::Enter, 2),
    ("Sibling before", Key::Enter, 3),
    ("Edit document", Key::Enter, 1),
    ("Edit", Key::F2, 0),
    ("Delete branch", Key::Delete, 0),
    ("Fold / unfold", Key::Space, 0),
    ("Link topics", Key::L, 1),
    ("Callout", Key::T, 5),
    ("Notes pane", Key::T, 7),
    ("Outline", Key::O, 3),
    ("Fit map", Key::Num0, 1),
    ("Move left", Key::ArrowLeft, 0),
    ("Move right", Key::ArrowRight, 0),
    ("Move up", Key::ArrowUp, 0),
    ("Move down", Key::ArrowDown, 0),
    ("Shortcuts", Key::F1, 0),
    ("Child table", Key::K, 1),
    ("Sibling table", Key::K, 3),
    ("Convert to table", Key::K, 5),
    ("Command palette", Key::P, 3),
    ("Find", Key::F, 1),
    ("Select all", Key::A, 1),
    ("Duplicate", Key::D, 1),
    ("Copy", Key::C, 1),
    ("Cut", Key::X, 1),
    ("Paste", Key::V, 1),
    ("Paste as sibling", Key::V, 5),
    ("Export", Key::E, 1),
    ("Bold", Key::B, 1),
    ("Italic", Key::I, 1),
    ("Underline", Key::U, 1),
    ("Strikethrough", Key::Backtick, 3),
    ("Strikethrough alternate", Key::Backtick, 1),
    ("Inspector", Key::I, 5),
    ("Actual size", Key::Num1, 1),
    ("Zoom in", Key::Equals, 1),
    ("Zoom out", Key::Minus, 1),
    ("Shortcut help", Key::Slash, 1),
    ("Help", Key::Questionmark, 2),
    ("Focus branch", Key::Period, 1),
    ("Present topics", Key::F5, 0),
    ("Present branches", Key::F5, 2),
    ("Delete alternate", Key::Backspace, 0),
    ("Central topic", Key::Home, 0),
    ("Move up in list", Key::ArrowUp, 4),
    ("Move down in list", Key::ArrowDown, 4),
    ("Indent", Key::ArrowRight, 4),
    ("Outdent", Key::ArrowLeft, 4),
    ("Extend left", Key::ArrowLeft, 2),
    ("Extend right", Key::ArrowRight, 2),
    ("Extend up", Key::ArrowUp, 2),
    ("Extend down", Key::ArrowDown, 2),
    ("Quick capture", Key::Space, 6),
    ("Insert parent", Key::Insert, 2),
    ("Delete topic", Key::Delete, 4),
    ("Delete topic alternate", Key::Backspace, 4),
    ("Group", Key::G, 1),
    ("Summary", Key::G, 3),
    ("Find and replace", Key::F, 5),
    ("Hyperlink", Key::L, 3),
    ("Fit selection", Key::Num0, 3),
    ("Back", Key::OpenBracket, 1),
    ("Forward", Key::CloseBracket, 1),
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
            let old_redo =
                data["Redo"] == json!(["Z", 3]) && data["Redo alternate"] == json!(["Y", 1]);
            for (i, (name, _, _)) in DEFAULTS.iter().enumerate() {
                if *name == "Hyperlink"
                    && data.get("Convert to table").is_none()
                    && data[*name] == json!(["K", 5])
                {
                    continue;
                }
                if data.get("Child table").is_none()
                    && ((*name == "Command palette" && data[*name] == json!(["K", 1]))
                        || (*name == "Hyperlink" && data[*name] == json!(["K", 3])))
                {
                    continue;
                }
                if *name == "Sibling before"
                    && data.get("Edit document").is_none()
                    && (data[*name] == json!(["Enter", 1]) || data[*name] == json!(["Enter", 2]))
                {
                    continue;
                }
                if old_redo && matches!(*name, "Redo" | "Redo alternate") {
                    continue;
                }
                if *name == "Delete topic"
                    && data.get("Delete topic alternate").is_none()
                    && data[*name] == json!(["Delete", 1])
                {
                    continue;
                }
                if *name == "Inspector"
                    && data.get("Italic").is_none()
                    && data[*name] == json!(["I", 1])
                {
                    continue;
                }
                if data.get("New tab").is_none()
                    && ((*name == "Callout" && data[*name] == json!(["T", 1]))
                        || (*name == "Notes pane" && data[*name] == json!(["T", 3])))
                {
                    continue;
                }
                let binding = if *name == "Callout" && data.get(*name).is_none() {
                    &data["Topic note"]
                } else {
                    &data[*name]
                };
                if let Some(key) = binding[0].as_str().and_then(Key::from_name)
                    && let Some(flags @ 0..=7) = binding[1].as_u64()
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
    pub fn newline(&self) -> egui::KeyboardShortcut {
        let i = DEFAULTS.iter().position(|d| d.0 == "New line").unwrap();
        let Chord { key, flags } = self.bindings[i];
        let mut modifiers = egui::Modifiers::NONE;
        modifiers.command = flags & 1 != 0;
        modifiers.shift = flags & 2 != 0;
        modifiers.alt = flags & 4 != 0;
        egui::KeyboardShortcut::new(modifiers, key)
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
        let mut chord = Self::pressed(ctx)?;
        if matches!(chord.key, Key::Plus | Key::Equals) && matches!(chord.flags, 1 | 3) {
            chord = Chord {
                key: Key::Equals,
                flags: 1,
            };
        }
        if (chord.key == Key::Slash && chord.flags == 2)
            || (chord.key == Key::Questionmark && chord.flags == 0)
        {
            chord = Chord {
                key: Key::Questionmark,
                flags: 2,
            };
        }
        self.bindings
            .iter()
            .position(|&c| c == chord)
            .map(|i| DEFAULTS[i].0)
    }
    pub fn commands(&self) -> impl Iterator<Item = (&'static str, String)> + '_ {
        DEFAULTS
            .iter()
            .zip(&self.bindings)
            .map(|(d, k)| (d.0, k.label()))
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
            modal_actions(ui, |ui| {
                if ui.button("Done").clicked() {
                    self.open = false;
                    self.editing = None;
                }
                if ui.button("Reset defaults").clicked() {
                    self.bindings = Self::defaults();
                    self.editing = None;
                    self.persist();
                }
            });
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn newline_shortcut() {
        let keys = Keys {
            bindings: Keys::defaults(),
            ..Default::default()
        };
        assert_eq!(
            keys.newline(),
            egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, Key::Enter)
        );
    }
    #[test]
    fn history_shortcuts() {
        let keys = Keys {
            bindings: Keys::defaults(),
            ..Default::default()
        };
        for (name, key, flags) in [
            ("Undo", Key::Z, 1),
            ("Redo", Key::Y, 1),
            ("Redo alternate", Key::Z, 3),
        ] {
            assert_eq!(keys.label(name), Chord { key, flags }.label());
        }
    }
    #[test]
    fn defaults_are_distinct() {
        let keys = Keys::defaults();
        for (i, c) in keys.iter().enumerate() {
            assert!(!keys[..i].contains(c));
            assert_eq!(Key::from_name(c.key.name()), Some(c.key));
        }
    }
}
