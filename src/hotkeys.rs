use super::*;
use egui::Key;
#[path = "binding_map.rs"]
mod binding_map;
pub(crate) use binding_map::{hint, tool_hint};
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Keys {
    #[serde(default)]
    bindings: Bindings,
    browser: [u8; 9],
    editor: [u8; 9],
}
const KEYS: [Key; 9] = [
    Key::F2,
    Key::F3,
    Key::F4,
    Key::F6,
    Key::F7,
    Key::F8,
    Key::F9,
    Key::F10,
    Key::F12,
];
const BROWSER: [&str; 9] = [
    "Develop",
    "Export",
    "New tab",
    "Review",
    "Open folder",
    "Preferences",
    "Import photos",
    "Edit metadata",
    "Second Content",
];
const EDITOR: [&str; 9] = [
    "White balance",
    "Straighten",
    "Crop",
    "Loupe",
    "Split",
    "Grid",
    "Clipping",
    "Before / after",
    "Auto tone",
];
impl Keys {
    pub(crate) fn recording(&self) -> bool {
        self.bindings.capture != 0
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, query: &str) {
        self.bindings.ui(ui);
        ui.strong("Custom function keys");
        ui.small("Assign one additional key per command. Assigning a used key moves it. Standard shortcuts stay available.");
        for (title, names, map) in [
            ("Browser", BROWSER, &mut self.browser),
            ("Develop", EDITOR, &mut self.editor),
        ] {
            ui.collapsing(title, |ui| {
                for (i, name) in names.iter().enumerate() {
                    if !name.to_lowercase().contains(query)
                        && !query.is_empty()
                        && query != "shortcuts"
                    {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        let mut choice = map[i];
                        egui::ComboBox::from_id_salt((title, i))
                            .width(75.)
                            .selected_text(label(choice))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut choice, 0, "None");
                                for k in 1..=9 {
                                    let used = map
                                        .iter()
                                        .position(|v| *v == k)
                                        .map(|p| names[p])
                                        .unwrap_or("");
                                    ui.selectable_value(
                                        &mut choice,
                                        k,
                                        format!("{}  {used}", label(k)),
                                    );
                                }
                            });
                        if choice != map[i] {
                            assign(map, i, choice);
                        }
                        ui.label(*name);
                    });
                }
                if ui.button("Reset custom keys").clicked() {
                    *map = [0; 9];
                }
            });
        }
    }
}
fn label(v: u8) -> String {
    if v == 0 || v > 9 {
        "None".into()
    } else {
        format!("{:?}", KEYS[v as usize - 1])
    }
}
fn assign(map: &mut [u8; 9], index: usize, k: u8) {
    for v in map.iter_mut() {
        if *v == k {
            *v = 0;
        }
    }
    map[index] = k;
}
impl Browser {
    pub fn custom_key(&mut self, ctx: &egui::Context) {
        if self.settings
            || ctx.wants_keyboard_input()
            || self.desk.rename.open
            || self.desk.popup.is_open()
            || self.merge.visible
            || self.places.visible
            || self.migration.visible
            || self.editor.as_ref().is_some_and(|e| {
                e.single_paste.is_some()
                    || e.output.visible()
                    || e.finishing
                    || e.exporting
                    || e.state.framing.is_some()
            })
            || self.files.visible()
            || self.ingest.visible()
            || self.metadata.visible()
            || self.relink.visible()
            || self.desk.export_dialog.visible()
        {
            return;
        }
        self.desk.keys.bindings.apply(ctx, self.editor.is_some());
        if self.editor.is_none() && self.content_keys(ctx) {
            return;
        }
        let k = ctx.input(|i| {
            if i.modifiers.is_none() {
                KEYS.iter().position(|k| i.key_pressed(*k))
            } else {
                None
            }
        });
        let Some(k) = k else { return };
        let matches = |v: &u8| usize::from(*v) == k + 1;
        if let Some(e) = &mut self.editor {
            if !e.output.visible()
                && e.state.framing.is_none()
                && e.texture.is_some()
                && !e.finishing
            {
                e.roll.command = self.desk.keys.editor.iter().position(matches);
            }
            return;
        }
        match self.desk.keys.browser.iter().position(matches) {
            Some(0) => self.raw_editor(ctx),
            Some(1) => self.start_output(),
            Some(2) => self.duplicate_tab(),
            Some(3) => self.begin_review(ctx),
            Some(4) => self.pick_folder(),
            Some(5) => self.settings = true,
            Some(6) => self.ingest.open(false),
            Some(7) => {
                let files = self
                    .selection()
                    .into_iter()
                    .map(|p| {
                        let m = self.org.mark(&p).cloned().unwrap_or_default();
                        (p, m)
                    })
                    .collect();
                self.metadata.open(files, self.org.read_xmp, self.desk.adobe_xmp_naming, self.desk.xmp_develop);
            }
            Some(8) => self.extra.second = !self.extra.second,
            _ => {}
        }
    }
}
#[test]
fn collision_clears_previous_binding() {
    let mut map = [0; 9];
    assign(&mut map, 2, 4);
    assign(&mut map, 3, 4);
    assert_eq!(map[2], 0);
    assert_eq!(map[3], 4);
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Chord {
    key: String,
    cmd: bool,
    alt: bool,
    shift: bool,
}
impl Chord {
    fn new(k: Key, m: egui::Modifiers) -> Self {
        Self {
            key: k.name().into(),
            cmd: m.command,
            alt: m.alt,
            shift: m.shift,
        }
    }
    fn title(&self) -> String {
        format!(
            "{}{}{}{}",
            if self.cmd { "Ctrl+" } else { "" },
            if self.alt { "Alt+" } else { "" },
            if self.shift { "Shift+" } else { "" },
            self.key
        )
    }
}
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct Bindings {
    #[serde(default)]
    bridge: bool,
    maps: Vec<(bool, Chord, Chord)>,
    #[serde(skip)]
    editor: bool,
    #[serde(skip)]
    capture: u8,
    #[serde(skip)]
    source: Option<Chord>,
    #[serde(skip)]
    message: String,
}
impl Bindings {
    fn assign(&mut self, source: Chord, target: Chord) -> Result<(), String> {
        if let Some((_, old, _)) = self
            .maps
            .iter()
            .find(|(e, from, to)| *e == self.editor && *to == target && *from != source)
        {
            return Err(format!(
                "{} is assigned to {}. Remove that binding first.",
                target.title(),
                old.title()
            ));
        }
        if self.reserved(&source) || self.reserved(&target) {
            return Err("Window controls, clipboard and custom function keys are reserved.".into());
        }
        if self.built_in(&source).is_none() {
            return Err(format!(
                "{} is not an active command in this scope.",
                source.title()
            ));
        }
        if source != target
            && let Some(command) = self.built_in(&target)
            && !self
                .maps
                .iter()
                .any(|(e, from, _)| *e == self.editor && *from == target)
        {
            return Err(format!(
                "{} is assigned to {command}. Rebind that action first.",
                target.title()
            ));
        }
        self.maps
            .retain(|(e, from, _)| *e != self.editor || *from != source);
        if source != target {
            self.maps.push((self.editor, source, target));
        }
        Ok(())
    }
    fn ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Shortcut remapping");
        ui.small("Record the current shortcut, then its replacement. Move a conflicting command to an unused key first. Esc cancels recording. Text fields keep normal typing.");
        ui.horizontal(|ui| {
            let scope = self.editor;
            ui.selectable_value(&mut self.editor, false, "Browser");
            ui.selectable_value(&mut self.editor, true, "Develop");
            if self.editor != scope {
                self.capture = 0;
                self.source = None;
                self.message.clear();
            }
            if !self.editor {
                for (bridge, title) in [(false, "FastBridge"), (true, "Bridge preset")] {
                    if ui
                        .selectable_label(self.bridge == bridge, title)
                        .on_hover_text("Switch browser layout and clear custom browser remaps")
                        .clicked()
                        && self.bridge != bridge
                    {
                        self.bridge = bridge;
                        self.maps.retain(|(e, _, _)| *e);
                        self.capture = 0;
                        self.source = None;
                        self.message.clear();
                    }
                }
            }
            if ui.button("Reset remaps").clicked() {
                self.maps.retain(|(e, _, _)| *e != self.editor);
                self.capture = 0;
                self.source = None;
                self.message.clear();
            }
        });
        if self.bridge && !self.editor {
            ui.small("Bridge • Ctrl+T thumbnails only, Ctrl+Shift+T new tab, Ctrl+W close window, Ctrl+Shift+W close tab, Ctrl+Alt+T reopen tab.");
            ui.small("Ctrl+Right / Left opens or closes the active stack. Add Alt for all stacks. Ctrl+[ / ] rotates a selection locally. Ctrl+F1 through F6 switches workspace. Shift+backtick maximizes or restores a dock group or Content.");
        }
        if self.capture != 0 {
            ui.strong("Press shortcut now…");
            if let Some(c) = ui.input(|s| {
                s.events.iter().find_map(|e| {
                    if let egui::Event::Key {
                        key,
                        modifiers,
                        pressed: true,
                        repeat: false,
                        ..
                    } = e
                    {
                        Some(Chord::new(*key, *modifiers))
                    } else {
                        None
                    }
                })
            }) {
                if c.key != "Escape" {
                    if self.capture == 1 {
                        self.source = Some(
                            self.maps
                                .iter()
                                .find(|(e, _, to)| *e == self.editor && *to == c)
                                .map_or(c, |(_, source, _)| source.clone()),
                        );
                    } else if let Some(src) = self.source.take() {
                        self.message = self.assign(src, c).err().unwrap_or_default();
                    }
                }
                self.capture = 0;
            }
        }
        ui.horizontal(|ui| {
            if ui
                .button(
                    self.source
                        .as_ref()
                        .map(Chord::title)
                        .unwrap_or_else(|| "Record original".into()),
                )
                .clicked()
            {
                self.capture = 1;
            }
            if ui
                .add_enabled(
                    self.source.is_some(),
                    egui::Button::new("Record replacement"),
                )
                .clicked()
            {
                self.capture = 2;
            }
        });
        ui.label(&self.message);
        let mut reset = None;
        for (ed, old, new) in &self.maps {
            if *ed == self.editor {
                ui.horizontal(|ui| {
                    ui.label(format!("{}  →  {}", old.title(), new.title()));
                    if ui.small_button("Reset").clicked() {
                        reset = Some(old.clone());
                    }
                });
            }
        }
        if let Some(old) = reset {
            self.message = self.assign(old.clone(), old).err().unwrap_or_default();
        }
    }
    fn apply(&self, ctx: &egui::Context, editor: bool) {
        if self.maps.is_empty() {
            return;
        }
        ctx.input_mut(|input| {
            let mut new_mods = None;
            input.events.retain_mut(|event| {
                if let egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } = event
                {
                    let hit = Chord::new(*key, *modifiers);
                    if let Some((_, source, _)) = self
                        .maps
                        .iter()
                        .find(|(e, _, target)| *e == editor && *target == hit)
                    {
                        if let Some(src) = Key::from_name(&source.key) {
                            *key = src;
                            modifiers.command = source.cmd;
                            modifiers.ctrl = source.cmd && !cfg!(target_os = "macos");
                            modifiers.mac_cmd = source.cmd && cfg!(target_os = "macos");
                            modifiers.shift = source.shift;
                            modifiers.alt = source.alt;
                            new_mods = Some(*modifiers);
                        }
                    } else if self
                        .maps
                        .iter()
                        .any(|(e, source, _)| *e == editor && *source == hit)
                    {
                        return false;
                    }
                }
                true
            });
            if let Some(m) = new_mods {
                input.modifiers = m;
            }
        });
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BridgeAction {
    Stack { open: bool, all: bool },
    Rotate(bool),
    Workspace(usize),
    Maximize,
}
impl BridgeAction {
    fn find(c: &Chord) -> Option<Self> {
        use Key::*;
        let k = Key::from_name(&c.key)?;
        match (c.cmd, c.alt, c.shift, k) {
            (true, all, false, ArrowLeft | ArrowRight) => Some(Self::Stack {
                open: k == ArrowRight,
                all,
            }),
            (true, false, false, OpenBracket | CloseBracket) => {
                Some(Self::Rotate(k == CloseBracket))
            }
            (false, false, true, Backtick) => Some(Self::Maximize),
            (true, false, false, _) => [F1, F2, F3, F4, F5, F6]
                .iter()
                .position(|v| *v == k)
                .map(Self::Workspace),
            _ => None,
        }
    }
}
impl Keys {
    pub(crate) fn bridge(&self) -> bool {
        self.bindings.bridge
    }
    pub(crate) fn bridge_action(&self, ctx: &egui::Context) -> Option<BridgeAction> {
        if !self.bridge() {
            return None;
        }
        ctx.input_mut(|input| {
            let mut action = None;
            input.events.retain(|e| {
                if let egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat,
                    ..
                } = e
                    && let Some(hit) = BridgeAction::find(&Chord::new(*key, *modifiers))
                {
                    if !repeat {
                        action.get_or_insert(hit);
                    }
                    return false;
                }
                true
            });
            action
        })
    }
}
#[test]
fn bridge_workspace_uses_modified_function_key_without_opening_help() {
    let m = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
    for bridge in [false, true] {
        let mut keys = Keys::default();
        keys.bindings.bridge = bridge;
        let ctx = egui::Context::default();
        let _ = ctx.run(
            egui::RawInput {
                modifiers: m,
                events: vec![egui::Event::Key {
                    key: Key::F1,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: m,
                }],
                ..Default::default()
            },
            |ctx| {
                assert_eq!(
                    keys.bridge_action(ctx),
                    bridge.then_some(BridgeAction::Workspace(0))
                );
                assert_eq!(ctx.input(|i| i.key_pressed(Key::F1)), !bridge);
            },
        );
    }
}
#[test]
fn bridge_commands_are_exact_and_can_be_reassigned() {
    use BridgeAction::*;
    let c = |k, m| Chord::new(k, m);
    let cmd = egui::Modifiers::COMMAND;
    let alt = cmd | egui::Modifiers::ALT;
    let shift = egui::Modifiers::SHIFT;
    let mut keys = Bindings::default();
    assert!(keys.built_in(&c(Key::ArrowRight, cmd)).is_none());
    keys.bridge = true;
    for (hit, expected) in [
        (
            c(Key::ArrowLeft, cmd),
            Stack {
                open: false,
                all: false,
            },
        ),
        (
            c(Key::ArrowRight, alt),
            Stack {
                open: true,
                all: true,
            },
        ),
        (c(Key::OpenBracket, cmd), Rotate(false)),
        (c(Key::CloseBracket, cmd), Rotate(true)),
        (c(Key::Backtick, shift), Maximize),
        (c(Key::F1, cmd), Workspace(0)),
        (c(Key::F6, cmd), Workspace(5)),
    ] {
        assert_eq!(BridgeAction::find(&hit), Some(expected));
        assert!(keys.assign(c(Key::S, cmd), hit.clone()).is_err());
        keys.assign(hit.clone(), c(Key::J, cmd)).unwrap();
        keys.assign(hit.clone(), hit).unwrap();
    }
    for hit in [
        c(Key::ArrowLeft, shift),
        c(Key::F1, egui::Modifiers::NONE),
        c(Key::F4, alt),
        c(Key::Backtick, cmd),
        c(Key::CloseBracket, cmd | shift),
    ] {
        assert_eq!(BridgeAction::find(&hit), None);
    }
}
#[test]
fn scoped_shortcuts() {
    let mut b = Bindings::default();
    let c = |k| Chord::new(k, egui::Modifiers::COMMAND);
    b.assign(c(Key::O), c(Key::Y)).unwrap();
    assert!(b.assign(c(Key::L), c(Key::Y)).is_err());
    b.editor = true;
    assert!(
        b.assign(Chord::new(Key::L, egui::Modifiers::NONE), c(Key::R))
            .is_ok()
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabAction {
    New,
    Close,
    Reopen,
    Thumbnails,
    NewWindow,
    CloseWindow,
}
impl TabAction {
    fn chord(self, bridge: bool) -> Option<Chord> {
        use TabAction::*;
        let (key, cmd, shift, alt) = match self {
            New => (Key::T, true, bridge, false),
            Close => (Key::W, true, bridge, false),
            Reopen => (Key::T, true, !bridge, bridge),
            Thumbnails => (Key::T, bridge, false, false),
            NewWindow => (Key::N, true, false, false),
            CloseWindow if bridge => (Key::W, true, false, false),
            CloseWindow => return None,
        };
        Some(Chord {
            key: key.name().into(),
            cmd,
            alt,
            shift,
        })
    }
    fn find(bridge: bool, hit: &Chord) -> Option<Self> {
        use TabAction::*;
        [New, Close, Reopen, Thumbnails, NewWindow, CloseWindow]
            .into_iter()
            .find(|action| action.chord(bridge).as_ref() == Some(hit))
    }
}
impl Keys {
    pub(crate) fn tab_hint(&self, action: TabAction) -> String {
        let Some(source) = action.chord(self.bindings.bridge) else {
            return "Alt+F4".into();
        };
        self.bindings
            .maps
            .iter()
            .find(|(e, from, _)| !*e && *from == source)
            .map_or_else(|| source.title(), |(_, _, to)| to.title())
    }
    pub(crate) fn tab_action(&self, ctx: &egui::Context) -> Option<TabAction> {
        ctx.input(|i| {
            i.events.iter().find_map(|e| {
                if let egui::Event::Key {
                    key: key @ (Key::T | Key::W | Key::N),
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } = e
                {
                    TabAction::find(self.bindings.bridge, &Chord::new(*key, *modifiers))
                } else {
                    None
                }
            })
        })
    }
}
#[test]
fn bridge_tab_bindings_and_custom_conflicts() {
    use TabAction::*;
    for bridge in [false, true] {
        for action in [New, Close, Reopen, Thumbnails, NewWindow, CloseWindow] {
            if let Some(chord) = action.chord(bridge) {
                assert_eq!(TabAction::find(bridge, &chord), Some(action));
            }
        }
    }
    let mut keys = Keys::default();
    assert_eq!(keys.tab_hint(New), "Ctrl+T");
    assert_eq!(keys.tab_hint(Reopen), "Ctrl+Shift+T");
    keys.bindings.bridge = true;
    assert_eq!(keys.tab_hint(New), "Ctrl+Shift+T");
    assert_eq!(keys.tab_hint(Thumbnails), "Ctrl+T");
    assert_eq!(keys.tab_hint(CloseWindow), "Ctrl+W");
    assert_eq!(keys.tab_hint(Close), "Ctrl+Shift+W");
    assert_eq!(keys.tab_hint(Reopen), "Ctrl+Alt+T");
    assert!(
        keys.bindings
            .assign(New.chord(true).unwrap(), CloseWindow.chord(true).unwrap())
            .is_err()
    );
    keys.bindings
        .assign(
            New.chord(true).unwrap(),
            Chord::new(Key::J, egui::Modifiers::COMMAND),
        )
        .unwrap();
    assert_eq!(keys.tab_hint(New), "Ctrl+J");
}

impl Browser {
    pub(crate) fn apply_browse_bindings(&self, ctx: &egui::Context) {
        self.desk.keys.bindings.apply(ctx, false);
    }
}
