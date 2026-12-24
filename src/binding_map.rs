use super::*;
type Aliases = std::collections::BTreeMap<(bool, String), String>;
fn id() -> egui::Id {
    egui::Id::new("grainstride-key-hints")
}
impl Keys {
    pub(crate) fn publish(&self, ctx: &egui::Context) {
        let aliases: Aliases = self
            .bindings
            .maps
            .iter()
            .map(|(editor, from, to)| ((*editor, from.title()), to.title()))
            .collect();
        ctx.data_mut(|d| d.insert_temp(id(), Arc::new(aliases)));
    }
}
fn canonical(key: &str) -> String {
    let (prefix, part) = key
        .rsplit_once('+')
        .map_or(("", key), |(a, b)| (&key[..a.len() + 1], b));
    if let Some(k) = Key::from_name(part) {
        format!("{prefix}{}", k.name())
    } else {
        key.to_owned()
    }
}
pub(crate) fn hint(ctx: &egui::Context, editor: bool, key: &str) -> String {
    if key.is_empty() {
        return String::new();
    }
    let aliases = ctx.data(|d| d.get_temp::<Arc<Aliases>>(id()));
    let Some(map) = aliases.filter(|m| !m.is_empty()) else {
        return key.to_owned();
    };
    key.split(" / ")
        .map(|part| {
            if let Some((start, end)) = part.split_once(" … ")
                && let Some(first) = start.chars().last().and_then(|d| d.to_digit(10))
                && let Ok(last) = end.parse::<u32>()
                && first <= last
                && last <= 9
            {
                let prefix = &start[..start.len() - 1];
                let keys: Vec<_> = (first..=last).map(|d| format!("{prefix}{d}")).collect();
                if keys.iter().any(|k| map.contains_key(&(editor, k.clone()))) {
                    return keys
                        .into_iter()
                        .map(|k| map.get(&(editor, k.clone())).cloned().unwrap_or(k))
                        .collect::<Vec<_>>()
                        .join(", ");
                }
            }
            map.get(&(editor, canonical(part)))
                .map_or_else(|| part.to_owned(), Clone::clone)
        })
        .collect::<Vec<_>>()
        .join(" / ")
}
pub(crate) fn tool_hint(ctx: &egui::Context, title: &str) -> String {
    if let Some((label, key)) = title.split_once("   ") {
        format!("{label}   {}", hint(ctx, true, key))
    } else {
        hint(ctx, true, title)
    }
}
impl Bindings {
    pub(super) fn built_in(&self, c: &Chord) -> Option<&'static str> {
        use Key::*;
        let k = Key::from_name(&c.key)?;
        let digit = matches!(
            k,
            Num0 | Num1 | Num2 | Num3 | Num4 | Num5 | Num6 | Num7 | Num8 | Num9
        );
        let zoom = matches!(k, Plus | Equals | Minus);
        if !self.editor && TabAction::find(self.bridge, c).is_some() {
            return Some("a tab or window command");
        }
        if !c.cmd && !c.shift && !c.alt && KEYS.contains(&k) {
            return Some("the function key panel");
        }
        if c.cmd && matches!(k, C | V | X) {
            return Some("the system clipboard");
        }
        if k == Escape || c.alt && k == F4 {
            return Some("window controls");
        }
        if self.editor {
            return match (c.cmd, k) {
                (true, Z | Y) => Some("Undo / Redo"),
                (true, S) => Some("Save Image"),
                (true, Num1 | Num0) => Some("Zoom"),
                (false, P | Backslash) => Some("Before / after"),
                (false, Z) => Some("Native detail"),
                (false, G) => Some("Grid"),
                (false, J) => Some("Clipping"),
                (false, A) => Some("Straighten"),
                (false, C) => Some("Crop"),
                (false, W) => Some("White balance"),
                (false, L) => Some("Loupe"),
                (false, O) if !c.shift && !c.alt => Some("Mask overlay"),
                (false, Enter) => Some("Done"),
                (false, H | B | V | Num1 | Num2 | ArrowRight | ArrowLeft | ArrowUp | ArrowDown) => {
                    Some("Straighten controls")
                }
                _ if zoom => Some("Zoom"),
                _ => None,
            };
        }
        if self.bridge
            && let Some(action) = BridgeAction::find(c)
        {
            return Some(match action {
                BridgeAction::Stack { .. } => "Stack display",
                BridgeAction::Rotate(_) => "Rotate selection",
                BridgeAction::Workspace(_) => "Workspace",
                BridgeAction::Maximize => "Maximize panel",
            });
        }
        if k == F1 || c.cmd && k == K {
            return Some("Preferences or shortcuts");
        }
        if c.shift && k == F10 {
            return Some("the image menu");
        }
        if c.alt {
            return match k {
                I if c.cmd && c.shift => Some("File Info"),
                A if c.cmd => Some("Clear filters"),
                Delete if !c.cmd => Some("Reject"),
                _ if c.cmd && digit && k != Num0 => Some("Rating or label filter"),
                _ => None,
            };
        }
        if !c.cmd && !c.alt && c.shift && k == P {
            return Some("Pin review reference");
        }
        if digit && !c.shift && !c.cmd {
            return Some("a rating or colour label");
        }
        if zoom {
            return Some("Zoom or thumbnail size");
        }
        match (c.cmd, k) {
            (true, L) => Some("Slideshow"),
            (true, S) => Some("Export"),
            (true, O) => Some("Open folder"),
            (true, F) => Some("Find"),
            (_, Tab) => Some("Panel or tab navigation"),
            (true, Backslash) => Some("Workspace"),
            (true, ArrowUp) => Some("Parent folder"),
            (true, A) => Some("Selection"),
            (true, G) => Some("Stack"),
            (true, R) => Some("Camera Raw or batch rename"),
            (true, B) => Some("Review mode"),
            (true, Z) => Some("Undo"),
            (true, Quote | Period | Comma) => Some("Adjust rating"),
            (false, F11 | Space) => Some("Full screen"),
            (false, Z) => Some("Native detail"),
            (false, P | U | X) if !c.shift => Some("Pick, unflag or reject"),
            (false, W) => Some("Toggle Working Set"),
            (false, F5) => Some("Refresh"),
            (false, ArrowUp | ArrowDown | ArrowLeft | ArrowRight | Home | End) => {
                Some("Photo navigation")
            }
            (false, V) if !c.shift => Some("Purple label"),
            _ => None,
        }
    }
    pub(super) fn reserved(&self, chord: &Chord) -> bool {
        matches!(
            self.built_in(chord),
            Some("the function key panel" | "the system clipboard" | "window controls")
        )
    }
}
#[test]
fn chained_remaps_preserve_both_actions_on_reset() {
    let mut b = Bindings::default();
    let cmd = |k| Chord::new(k, egui::Modifiers::COMMAND);
    b.assign(cmd(Key::R), cmd(Key::J)).unwrap();
    b.assign(cmd(Key::O), cmd(Key::R)).unwrap();
    assert!(b.assign(cmd(Key::R), cmd(Key::R)).is_err());
    assert_eq!(b.maps.len(), 2);
    b.assign(cmd(Key::O), cmd(Key::O)).unwrap();
    b.assign(cmd(Key::R), cmd(Key::R)).unwrap();
    assert!(b.maps.is_empty());
}
#[test]
fn detects_builtins_by_context() {
    let mut b = Bindings::default();
    let cmd = |k| Chord::new(k, egui::Modifiers::COMMAND);
    let bare = |k| Chord::new(k, egui::Modifiers::NONE);
    assert!(b.assign(cmd(Key::O), cmd(Key::R)).is_err());
    assert!(b.assign(cmd(Key::S), cmd(Key::Num1)).is_ok());
    b.assign(cmd(Key::S), cmd(Key::S)).unwrap();
    assert!(b.assign(cmd(Key::S), bare(Key::F2)).is_err());
    b.editor = true;
    assert!(b.assign(bare(Key::C), bare(Key::W)).is_err());
    assert!(b.assign(bare(Key::W), cmd(Key::S)).is_err());
    assert!(b.assign(bare(Key::W), cmd(Key::R)).is_ok());
}
#[test]
fn remap_routes_only_the_new_chord_and_updates_hints() {
    let mut keys = Keys::default();
    let ctx = egui::Context::default();
    let ctrl = egui::Modifiers::COMMAND | egui::Modifiers::CTRL;
    let none = egui::Modifiers::NONE;
    keys.bindings
        .assign(Chord::new(Key::R, ctrl), Chord::new(Key::J, none))
        .unwrap();
    keys.bindings.editor = true;
    keys.bindings
        .assign(Chord::new(Key::W, none), Chord::new(Key::M, ctrl))
        .unwrap();
    keys.publish(&ctx);
    assert_eq!(hint(&ctx, false, "Ctrl+R"), "J");
    assert_eq!(hint(&ctx, true, "Ctrl+R"), "Ctrl+R");
    assert_eq!(
        tool_hint(&ctx, "White balance   W"),
        "White balance   Ctrl+M"
    );
    for (editor, physical, mods, expected, cmd) in [
        (false, Key::J, none, Some(Key::R), true),
        (false, Key::R, ctrl, None, true),
        (true, Key::M, ctrl, Some(Key::W), false),
        (true, Key::J, none, Some(Key::J), false),
    ] {
        let _ = ctx.run(
            egui::RawInput {
                modifiers: mods,
                events: vec![egui::Event::Key {
                    key: physical,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: mods,
                }],
                ..Default::default()
            },
            |ctx| {
                keys.bindings.apply(ctx, editor);
                ctx.input(|i| {
                    assert_eq!(i.modifiers.command, cmd);
                    assert_eq!(
                        i.events.iter().find_map(|e| {
                            if let egui::Event::Key {
                                key, pressed: true, ..
                            } = e
                            {
                                Some(*key)
                            } else {
                                None
                            }
                        }),
                        expected
                    );
                });
            },
        );
    }
}
