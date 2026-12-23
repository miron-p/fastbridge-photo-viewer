//! Window close leaves Develop. Only an explicit application quit can exit the app.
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
        let dirty = self.edited_photos();
        if blocked.is_none() && dirty == 0 && !self.sync.active() && !self.state.interrupted_mask {
            self.finish_close_prompt(false, quitting);
            ctx.request_repaint();
            return true;
        }

        // Pause all edit shortcuts and the filmstrip while the decision is open.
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
        let mut choice = None;
        let mut cancel = false;
        let response = egui::Modal::new("camera_close_confirm".into()).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 48.).clamp(160., 390.));
            ui.spacing_mut().item_spacing.y = 10.;
            if let Some(message) = blocked {
                ui.label(message);
                cancel = ui.button("OK").clicked();
                return;
            }

            ui.heading(self.close_title(dirty, quitting));
            if self.state.interrupted_mask {
                ui.label("The unfinished stroke was cancelled.");
            }
            let sync_ready = !self.sync.active() || self.sync.approved() > 0;
            if !sync_ready {
                ui.label("Review Sync before saving.");
            } else if self.sync.active() {
                ui.label(format!(
                    "Also sync {} reviewed photos.",
                    self.sync.approved()
                ));
            } else if self.texture.is_none() {
                ui.label("A preview is needed to save. Cancel to return to Develop.");
            }

            let [save, discard, stay] =
                close_buttons(ui, quitting, sync_ready && self.texture.is_some());
            if save.clicked() {
                choice = Some(true);
            }
            // Space or a pointer can choose Discard, but never a stray Enter.
            if discard.clicked() && !ctx.input(|i| i.key_pressed(Key::Enter)) {
                choice = Some(false);
            }
            cancel = stay.clicked();
        });
        if cancel || response.should_close() || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.state.close_prompt = Prompt::Closed;
            self.state.interrupted_mask = false;
        } else if let Some(save) = choice {
            self.finish_close_prompt(save, quitting);
        }
        if self.state.close_prompt != previous {
            ctx.request_repaint();
        }
        true
    }

    fn finish_close_prompt(&mut self, save: bool, quitting: bool) {
        self.roll.done = save;
        self.roll.close = !save;
        self.state.interrupted_mask = false;
        self.state.close_prompt = if quitting {
            Prompt::QuitAfterExit
        } else {
            Prompt::Closed
        };
    }

    fn edited_photos(&self) -> usize {
        if self.named.separate {
            return usize::from(!self.copy_unchanged());
        }
        self.roll
            .drafts
            .values()
            .filter(|d| d.recipe != d.initial)
            .count()
            + usize::from(self.recipe != self.initial)
    }

    pub(crate) fn has_pending_edits(&self) -> bool {
        self.sync.active()
            || self.edited_photos() != 0
            || self.state.framing.is_some()
            || self.single_paste.is_some()
            || self.named.branch.is_some() && !self.named.separate
    }

    // The Jobs prompt has already collected consent. Commit before arming
    // scheduled quit so a save conflict cannot be mistaken for success.
    pub(crate) fn schedule_save_and_return(&mut self) -> Result<(), String> {
        if self.saved {
            return Ok(());
        }
        if self.state.framing.is_some()
            || self.state.advanced_ui.mask_drag_active()
            || self.single_paste.is_some()
            || self.named.branch.is_some()
            || self.state.dragging
            || self.state.touch_start.is_some()
        {
            return Err("Finish the current edit before quitting.".into());
        }
        if self.output.visible() || self.exporting || self.finishing {
            return Err("Finish the current dialog before quitting.".into());
        }
        self.roll.pending_page = None;
        if self.has_pending_edits() {
            self.save()?;
            self.finishing = true;
        } else {
            self.roll.close = true;
        }
        Ok(())
    }

    pub(crate) fn request_quit(&mut self) {
        if self.state.close_prompt == Prompt::Closed && !self.finishing && !self.exporting {
            self.state.close_prompt = Prompt::Quit;
        }
    }

    pub(super) fn request_leave(&mut self) {
        if self.state.close_prompt == Prompt::Closed {
            self.state.close_prompt = Prompt::Ask;
        }
    }

    fn close_title(&self, dirty: usize, quitting: bool) -> String {
        if quitting {
            return "Save changes before quitting?".into();
        }
        if let Some(label) = self.named.editing_name() {
            return format!("Save changes to “{label}”?");
        }
        if dirty > 1 {
            return format!("Save changes to {dirty} photos?");
        }
        if self.sync.active() {
            return "Save and sync changes?".into();
        }
        let photo = self
            .roll
            .drafts
            .iter()
            .find(|(_, d)| d.recipe != d.initial)
            .map_or(&self.file, |(path, _)| path);
        format!("Save changes to {}?", name(photo))
    }
}

fn close_buttons(ui: &mut Ui, quitting: bool, can_save: bool) -> [egui::Response; 3] {
    let (save, discard) = if quitting {
        ("Save and quit", "Discard and quit")
    } else {
        ("Save", "Discard")
    };
    ui.horizontal_wrapped(|ui| {
        let button = |label| egui::Button::new(Text::new(label).size(15.)).min_size(vec2(90., 36.));
        [
            ui.add_enabled(can_save, button(save)),
            ui.add(button(discard)),
            ui.add(button("Cancel")),
        ]
    })
    .inner
}

#[test]
fn close_buttons_fit_small_laptop_and_keep_cancel_available() {
    let ctx = egui::Context::default();
    for quitting in [false, true] {
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(760., 420.));
        for can_save in [true, false] {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(390.);
                    let [save, discard, cancel] = close_buttons(ui, quitting, can_save);
                    assert_eq!(save.enabled(), can_save);
                    assert!(cancel.enabled() && discard.enabled());
                    assert!(!save.rect.intersects(discard.rect));
                    assert!(!discard.rect.intersects(cancel.rect));
                    for action in [save, discard, cancel] {
                        assert!(screen.contains_rect(action.rect));
                        assert!(action.rect.height() >= 36.);
                        assert!(action.rect.right() <= ui.max_rect().left() + 390.);
                    }
                });
            });
        }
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
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760., 420.))),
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
        click(&mut editor, "Save");
        assert!(editor.roll.done && !editor.state.interrupted_mask);
        assert_eq!(editor.recipe, start);
        editor.roll.done = false;
    }
    editor.state = State::default();
    editor.recipe = editor.initial.clone();
    assert!(!editor.has_pending_edits());
    frame(&mut editor, true, vec![]);
    assert_eq!(editor.state.close_prompt, Prompt::Closed);
    assert!(editor.roll.close && !editor.roll.done && !editor.quit_after_close());
    editor.roll.close = false;
    editor.request_quit();
    frame(&mut editor, false, vec![]);
    assert!(editor.roll.close && !editor.roll.done && editor.quit_after_close());
    editor.roll.close = false;
    frame(&mut editor, false, vec![]);
    editor.recipe.exposure = 0.25;
    assert!(editor.has_pending_edits());
    frame(&mut editor, true, vec![]);
    let confirmation = frame(&mut editor, false, vec![]);
    let controls = confirmation
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(controls.contains(&"Save changes to Nikon D40X.NEF?"));
    assert!(!controls.iter().any(|label| label.contains("Quit")));
    click(&mut editor, "Cancel");
    assert_eq!(editor.state.close_prompt, Prompt::Closed);
    assert!(!editor.roll.close && !editor.roll.done);
    assert_eq!(editor.recipe.exposure, 0.25);
    frame(&mut editor, true, vec![]);
    click(&mut editor, "Save");
    assert!(editor.roll.done && !editor.quit_after_close());
    editor.roll.done = false;
    editor.request_quit();
    frame(&mut editor, false, vec![]);
    assert_eq!(editor.state.close_prompt, Prompt::Quit);
    click(&mut editor, "Save and quit");
    assert!(editor.roll.done && editor.quit_after_close());
    editor.roll.done = false; // simulate a failed save
    frame(&mut editor, false, vec![]);
    assert!(!editor.quit_after_close());
    frame(&mut editor, true, vec![]);
    click(&mut editor, "Discard");
    assert!(editor.roll.close && !editor.quit_after_close() && !editor.saved);
    editor.roll.close = false;
    editor.start_test_copy("Proof", develop::Recipe::default());
    editor.named.separate = true;
    editor.texture = Some(ctx.load_texture(
        "proof",
        egui::ColorImage::new([2, 2], C::BLACK),
        Default::default(),
    ));
    assert!(!editor.has_pending_edits());
    frame(&mut editor, true, vec![]);
    assert!(editor.roll.close && !editor.roll.done && !editor.quit_after_close());
    editor.roll.close = false;
    editor.recipe.exposure = -0.75;
    assert!(editor.has_pending_edits());
    frame(&mut editor, true, vec![]);
    click(&mut editor, "Cancel");
    assert!(!editor.roll.close && !editor.roll.done);
    assert_eq!(editor.named.editing_name(), Some("Proof"));
    frame(&mut editor, true, vec![]);
    click(&mut editor, "Save");
    assert!(editor.roll.done && !editor.quit_after_close());
    editor.roll.done = false;
    frame(&mut editor, true, vec![]);
    click(&mut editor, "Discard");
    assert!(editor.roll.close && !editor.quit_after_close() && !editor.saved);
}
