use super::*;
use egui::{Event, Modifiers, PointerButton, pos2};
fn key(pressed: bool) -> Event {
    Event::Key {
        key: Key::Space,
        physical_key: None,
        pressed,
        modifiers: Modifiers::NONE,
        repeat: false,
    }
}
fn button(x: f32, y: f32, pressed: bool) -> Event {
    Event::PointerButton {
        pos: pos2(x, y),
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}
fn movement(x: f32, y: f32) -> Event {
    Event::PointerMoved(pos2(x, y))
}
#[test]
fn panning_preserves_the_active_repair_tool() {
    for native in [true, false] {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "pan",
            egui::ColorImage::new([2, 2], C::WHITE),
            Default::default(),
        );
        let mut state = State {
            native,
            zoom: 2.,
            ..Default::default()
        };
        state.advanced_ui.open(5);
        let mut recipe = Recipe::default();
        let mut frame = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600., 400.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            state.canvas(
                                ui,
                                Canvas {
                                    texture: &texture,
                                    dims: [1200, 800],
                                    grid: false,
                                    detail: None,
                                    recipe: &mut recipe,
                                    source: [1200, 800],
                                    original: None,
                                    loupe_size: 128,
                                    before: false,
                                },
                            );
                        });
                },
            );
            assert!(state.advanced_ui.drawing());
            (state.pan, recipe == Recipe::default(), state.native)
        };
        frame(vec![]);
        frame(vec![
            key(true),
            movement(250., 180.),
            button(250., 180., true),
        ]);
        let (p, clean, _) = frame(vec![movement(290., 200.)]);
        assert!(clean && p.x > 0. && p.y > 0., "{p:?}");
        frame(vec![key(false), movement(310., 210.)]);
        assert!(frame(vec![button(310., 210., false)]).1);
        let finger = |id, x, phase| Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(id),
            phase,
            pos: pos2(x, 200.),
            force: None,
        };
        use egui::TouchPhase::{End, Move, Start};
        let before = frame(vec![
            movement(200., 200.),
            button(200., 200., true),
            finger(1, 200., Start),
            finger(2, 350., Start),
        ])
        .0;
        let (after, clean, still_native) = frame(vec![
            movement(225., 200.),
            finger(1, 225., Move),
            finger(2, 375., Move),
        ]);
        assert!(
            clean && after.x > before.x && still_native == native,
            "{before:?} {after:?} {still_native}"
        );
        assert!(
            frame(vec![
                button(225., 200., false),
                finger(1, 225., End),
                finger(2, 375., End)
            ])
            .1
        );
        frame(vec![movement(500., 391.), button(500., 391., true)]);
        let (p, clean, _) = frame(vec![movement(540., 391.)]);
        assert!(clean && p.x < 0., "bar {p:?}, clean {clean}");
        assert!(frame(vec![button(540., 391., false)]).1);
        frame(vec![movement(591., 300.), button(591., 300., true)]);
        let (p, clean, _) = frame(vec![movement(591., 335.)]);
        assert!(clean && p.y < 0.);
        assert!(frame(vec![button(591., 335., false)]).1);
        let middle = |x, pressed| Event::PointerButton {
            pos: pos2(x, 200.),
            button: PointerButton::Middle,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![movement(200., 200.), middle(200., true)]);
        let (next, clean, _) = frame(vec![movement(230., 200.)]);
        assert!(clean && next.x > p.x);
        assert!(frame(vec![middle(230., false)]).1);
        frame(vec![movement(220., 150.), button(220., 150., true)]);
        assert!(!frame(vec![button(220., 150., false)]).1);
    }
}
