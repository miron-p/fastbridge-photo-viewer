use super::*;
use egui::{Event, pos2};

#[test]
fn mask_drag_records_once_and_cancellation_preserves_redo() {
    for radial in [Some(false), Some(true), None] {
        enum Interrupt {
            Escape,
            Blur,
            TouchCancel,
        }
        for cancel in [
            None,
            Some(Interrupt::Escape),
            Some(Interrupt::Blur),
            Some(Interrupt::TouchCancel),
        ] {
            let ctx = egui::Context::default();
            let texture = ctx.load_texture(
                "mask",
                egui::ColorImage::new([2, 2], C::WHITE),
                Default::default(),
            );
            let mut state = State::default();
            let mut r = Recipe::default();
            state.advanced_ui.start_drag_test(&mut r, radial);
            let start = r.clone();
            let mut redo = start.clone();
            redo.exposure = 0.25;
            state.redo.push(redo.clone());
            let frame = |state: &mut State, r: &mut Recipe, events: Vec<Event>, focused| {
                let _ = ctx.run(
                    egui::RawInput {
                        events,
                        focused,
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640., 360.))),
                        ..Default::default()
                    },
                    |ctx| {
                        state.cancel_interrupted_mask_drag(ctx, r);
                        if ctx.input(|i| i.key_pressed(Key::Escape)) {
                            state.cancel_mask_drag(r);
                        }
                        let previous = r.clone();
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                state.canvas(
                                    ui,
                                    Canvas {
                                        texture: &texture,
                                        dims: [400, 400],
                                        grid: false,
                                        detail: None,
                                        recipe: r,
                                        source: [400, 400],
                                        original: None,
                                        loupe_size: 128,
                                        before: false,
                                    },
                                );
                            });
                        state.finish_edit_frame(
                            previous,
                            r,
                            ctx.input(|i| i.pointer.primary_down()),
                        );
                    },
                );
            };
            let button = |pos, pressed| Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: Default::default(),
            };
            let a = pos2(if radial.is_none() { 195. } else { 95. }, 151.);
            let b = pos2(375., 182.);
            frame(&mut state, &mut r, vec![], true);
            frame(
                &mut state,
                &mut r,
                vec![Event::PointerMoved(a), button(a, true)],
                true,
            );
            for x in [166., 230., 315.] {
                frame(
                    &mut state,
                    &mut r,
                    vec![Event::PointerMoved(pos2(x, 160.))],
                    true,
                );
            }
            assert_ne!(r, start);
            assert!(state.mask_gesture().is_some());
            assert!(state.undo.is_empty());
            let moving = r.clone();
            if let Some(interruption) = &cancel {
                if matches!(interruption, Interrupt::Escape) {
                    frame(
                        &mut state,
                        &mut r,
                        vec![Event::Key {
                            key: Key::Escape,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Default::default(),
                        }],
                        true,
                    );
                } else if matches!(interruption, Interrupt::TouchCancel) {
                    frame(
                        &mut state,
                        &mut r,
                        vec![Event::Touch {
                            device_id: egui::TouchDeviceId(1),
                            id: egui::TouchId(1),
                            phase: egui::TouchPhase::Cancel,
                            pos: b,
                            force: None,
                        }],
                        true,
                    );
                } else {
                    frame(&mut state, &mut r, vec![], false);
                }
            }
            frame(
                &mut state,
                &mut r,
                vec![Event::PointerMoved(b), button(b, false)],
                true,
            );
            assert!(!state.dragging && state.mask_drag_start.is_none());
            assert_eq!(state.mask_gesture(), None);
            if cancel.is_some() {
                assert_eq!(r, start);
                assert!(state.undo.is_empty());
                state.step(&mut r, true);
                assert_eq!(r, redo);
            } else {
                assert_ne!(r, moving);
                let final_edit = r.clone();
                assert_eq!(state.undo.len(), 1);
                assert!(state.redo.is_empty());
                state.step(&mut r, false);
                assert_eq!(r, start);
                state.step(&mut r, true);
                assert_eq!(r, final_edit);
            }
        }
    }
}
