//! Only intercept the root window while editing. Never pass dialog keys to the canvas.
use super::*;
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub(super) enum Prompt {
    #[default]
    Closed,
    Ask,
    Quit,
    QuitAfterExit,
}
impl Prompt {
    fn intercept(&mut self, ctx: &egui::Context, busy: bool) -> bool {
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if !busy && *self == Self::Closed {
                *self = Self::Ask;
            }
        }
        matches!(self, Self::Ask | Self::Quit)
    }
}
impl develop::Editor {
    pub(crate) fn can_transfer_settings(&self) -> bool {
        self.can_edit_shared() && !self.before
    }
    pub(crate) fn can_edit_shared(&self) -> bool {
        self.texture.is_some()
            && self.state.close_prompt == Prompt::Closed
            && self.single_paste.is_none()
            && !self.exporting
            && !self.finishing
            && !self.saved
            && !self.roll.close
            && !self.roll.done
            && self.state.framing.is_none()
            && !self.output.visible()
            && !self.output.busy()
            && !self.sync.active()
            && !self.state.dragging
            && !self.state.advanced_ui.mask_drag_active()
            && self.state.touch_start.is_none()
    }
    pub(crate) fn quit_after_close(&self) -> bool {
        self.state.close_prompt == Prompt::QuitAfterExit
    }
    pub(crate) fn guard_window_close(&mut self, ctx: &egui::Context) -> bool {
        // A failed save must never arm a later, unrelated editor exit.
        if self.quit_after_close() && !self.saved && !self.roll.done && !self.roll.close {
            self.state.close_prompt = Prompt::Closed;
        }
        if !self
            .state
            .close_prompt
            .intercept(ctx, self.finishing || self.exporting || self.output.busy())
        {
            return false;
        }
        self.roll.pending_page = None;
        if self.state.cancel_mask_drag(&mut self.recipe) {
            self.state.touch_start = None;
            self.state.interrupted_mask = true;
        }
        let previous = self.state.close_prompt;
        let quitting = previous == Prompt::Quit;
        let blocked = if self.output.visible() {
            Some("Close Save Options before leaving Develop.")
        } else if self.state.framing.is_some() {
            Some("Apply or cancel the current framing tool first.")
        } else if self.named.branch.is_some() && !self.named.separate {
            Some("Finish or cancel the virtual copy first.")
        } else if self.single_paste.is_some() {
            Some("Finish or cancel the settings review first.")
        } else {
            None
        };
        let dirty = self
            .roll
            .drafts
            .values()
            .filter(|d| d.recipe != d.initial)
            .count()
            + usize::from(self.recipe != self.initial);
        let mut choice = None;
        // Pause the filmstrip and all edit shortcuts, including Enter and Escape.
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(bg()))
            .show(ctx, |ui| {
                if !self.state.interrupted_mask
                    && let Some(t) = &self.texture
                {
                    ui.centered_and_justified(|ui| {
                        ui.add(
                            egui::Image::new(t)
                                .max_size(ui.available_size())
                                .maintain_aspect_ratio(true),
                        );
                    });
                }
            });
        let response = egui::Modal::new("camera_close_confirm".into()).show(ctx, |ui| {
            ui.set_width(410.);
            ui.heading(if self.named.separate {
                "Close version window?"
            } else if quitting {
                "Quit FastBridge?"
            } else {
                "Leave Develop?"
            });
            ui.add_space(5.);
            if self.state.interrupted_mask {
                ui.label(
                    "The unfinished mask stroke was cancelled. Earlier edits are still available.",
                );
            }
            if let Some(message) = blocked {
                ui.label(message);
            } else if self.named.separate {
                ui.label(self.named.editing_name().unwrap_or_default());
                ui.small("This only closes the selected version.");
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(self.texture.is_some(), egui::Button::new("Save version"))
                        .clicked()
                    {
                        choice = Some(true);
                    }
                    if ui.button("Discard version changes").clicked() {
                        choice = Some(false);
                    }
                });
            } else {
                ui.label(if quitting {
                    "This closes the entire application."
                } else {
                    "Return to the browser or keep editing."
                });
                if dirty > 0 {
                    ui.strong(format!("Photos with unsaved edits: {dirty}"));
                }
                if self.sync.active() {
                    ui.label(format!(
                        "Done also applies reviewed settings to {} photos.",
                        self.sync.approved()
                    ));
                }
                ui.add_space(8.);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            self.texture.is_some(),
                            egui::Button::new(if quitting {
                                "Save and quit"
                            } else {
                                "Done and return"
                            }),
                        )
                        .clicked()
                    {
                        choice = Some(true);
                    }
                    if ui
                        .button(match (quitting, dirty > 0 || self.sync.active()) {
                            (true, true) => "Discard and quit",
                            (true, false) => "Quit FastBridge",
                            (false, true) => "Discard and return",
                            (false, false) => "Return without saving",
                        })
                        .clicked()
                    {
                        choice = Some(false);
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Keep editing").clicked() {
                    self.state.close_prompt = Prompt::Closed;
                }
                if ctx.viewport_id() == egui::ViewportId::ROOT
                    && blocked.is_none()
                    && ui
                        .button(if quitting {
                            "Back"
                        } else {
                            "Quit FastBridge…"
                        })
                        .clicked()
                {
                    self.state.close_prompt = if quitting { Prompt::Ask } else { Prompt::Quit };
                }
            });
        });
        if response.should_close() || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.state.close_prompt = Prompt::Closed;
        } else if let Some(save) = choice {
            self.roll.done = save;
            self.roll.close = !save;
            self.state.close_prompt = if quitting {
                Prompt::QuitAfterExit
            } else {
                Prompt::Closed
            };
        }
        if self.state.close_prompt != previous {
            if !matches!(self.state.close_prompt, Prompt::Ask | Prompt::Quit) {
                self.state.interrupted_mask = false;
            }
            ctx.request_repaint();
        }
        true
    }
}
#[test]
fn editor_close_is_vetoed_even_during_export() {
    let ctx = egui::Context::default();
    for busy in [false, true] {
        let mut prompt = Prompt::Closed;
        let mut input = egui::RawInput::default();
        input
            .viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .events
            .push(egui::ViewportEvent::Close);
        let out = ctx.run(input, |ctx| assert_eq!(prompt.intercept(ctx, busy), !busy));
        assert!(
            out.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::CancelClose))
        );
        assert_eq!(prompt, if busy { Prompt::Closed } else { Prompt::Ask });
    }
}

#[test]
#[ignore = "Run with an isolated GRAINSTRIDE_DATA_HOME and the camera samples"]
fn close_actions_preserve_drafts_until_confirmed() {
    use egui::{Event, PointerButton, Pos2, RawInput, ViewportEvent, ViewportId};
    if std::env::var_os("GRAINSTRIDE_DATA_HOME").is_none()
        || !std::path::Path::new("samples/Nikon D40X.NEF").is_file()
    {
        return;
    }
    let ctx = egui::Context::default();
    let mut editor = develop::Editor::new(
        "samples/Nikon D40X.NEF".into(),
        ctx.clone(),
        None,
        vec![],
        &Default::default(),
        &Default::default(),
    )
    .unwrap();
    editor.texture = Some(ctx.load_texture(
        "sample",
        egui::ColorImage::new([2, 2], C::BLACK),
        Default::default(),
    ));
    editor.recipe.exposure = 0.25;
    let frame = |e: &mut develop::Editor, x: bool, events: Vec<Event>| {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 600.))),
            events,
            ..Default::default()
        };
        if x {
            input
                .viewports
                .get_mut(&ViewportId::ROOT)
                .unwrap()
                .events
                .push(ViewportEvent::Close);
        }
        ctx.run(input, |ctx| {
            e.guard_window_close(ctx);
        })
    };
    let click = |e: &mut develop::Editor, text: &str| {
        let out = frame(e, false, vec![]);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {text}"));
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(e, false, vec![Event::PointerMoved(pos), button(true)]);
        frame(e, false, vec![button(false)]);
    };
    for radial in [None, Some(false), Some(true)] {
        let (state, moving, start, redo) =
            gradient_history::active_mask(&ctx, editor.texture.as_ref().unwrap(), radial);
        editor.state = state;
        editor.recipe = moving;
        editor.roll.pending_page = Some(Key::PageDown);
        assert!(!editor.can_edit_shared());
        frame(&mut editor, true, vec![]);
        assert!(editor.state.interrupted_mask);
        assert!(editor.roll.pending_page.is_none());
        assert_eq!(editor.recipe, start);
        assert!(editor.state.mask_gesture().is_none());
        assert!(editor.state.undo.is_empty());
        assert_eq!(editor.state.redo, [redo]);
        frame(
            &mut editor,
            false,
            vec![Event::PointerButton {
                pos: Pos2::new(315., 160.),
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
        );
        click(&mut editor, "Done and return");
        assert!(editor.roll.done && !editor.state.interrupted_mask);
        assert_eq!(editor.recipe, start);
        editor.roll.done = false;
    }
    editor.state = State::default();
    editor.recipe = editor.initial.clone();
    editor.recipe.exposure = 0.25;
    frame(&mut editor, true, vec![]);
    click(&mut editor, "Keep editing");
    assert_eq!(editor.state.close_prompt, Prompt::Closed);
    assert!(!editor.roll.close && !editor.roll.done);
    assert_eq!(editor.recipe.exposure, 0.25);
    frame(&mut editor, true, vec![]);
    click(&mut editor, "Done and return");
    assert!(editor.roll.done && !editor.quit_after_close());
    editor.roll.done = false;
    frame(&mut editor, true, vec![]);
    click(&mut editor, "Quit FastBridge…");
    assert_eq!(editor.state.close_prompt, Prompt::Quit);
    click(&mut editor, "Save and quit");
    assert!(editor.roll.done && editor.quit_after_close());
    editor.roll.done = false; // simulate a failed save
    frame(&mut editor, false, vec![]);
    assert!(!editor.quit_after_close());
    frame(&mut editor, true, vec![]);
    click(&mut editor, "Discard and return");
    assert!(editor.roll.close && !editor.quit_after_close() && !editor.saved);
    editor.roll.close = false;
    editor.start_test_copy("Proof", develop::Recipe::default());
    editor.named.separate = true;
    editor.texture = Some(ctx.load_texture(
        "proof",
        egui::ColorImage::new([2, 2], C::BLACK),
        Default::default(),
    ));
    frame(&mut editor, true, vec![]);
    click(&mut editor, "Keep editing");
    assert!(!editor.roll.close && !editor.roll.done);
    assert_eq!(editor.named.editing_name(), Some("Proof"));
    frame(&mut editor, true, vec![]);
    click(&mut editor, "Save version");
    assert!(editor.roll.done && !editor.quit_after_close());
    editor.roll.done = false;
    frame(&mut editor, true, vec![]);
    click(&mut editor, "Discard version changes");
    assert!(editor.roll.close && !editor.quit_after_close() && !editor.saved);
}
