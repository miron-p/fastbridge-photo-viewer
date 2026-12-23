use super::*;
use egui::{Event, Modifiers, PointerButton};
fn gesture(section: usize, regional: bool, channel: usize, one_frame: bool) -> Recipe {
    let mut s = Controls::default();
    s.open(section);
    s.drawing = true;
    s.channel = channel;
    s.regional = regional;
    let ctx = egui::Context::default();
    let mut r = Recipe::default();
    let src = Linear::from_pixel(100, 100, image::Rgb([18000, 9000, 5000]));
    let mut frame = |events| {
        let _ = ctx.run(
            egui::RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400., 400.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let (area, hit) = ui.allocate_exact_size(
                            ui.available_size(),
                            egui::Sense::click_and_drag(),
                        );
                        canvas(ui, &hit, area, &mut r, &mut s, [100, 100], Some(&src));
                    });
            },
        );
    };
    let event = |y, pressed| Event::PointerButton {
        pos: pos2(200., y),
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(vec![Event::PointerMoved(pos2(200., 200.))]);
    if one_frame {
        frame(vec![
            event(200., true),
            Event::PointerMoved(pos2(200., 170.)),
            event(170., false),
        ]);
    } else {
        frame(vec![event(200., true)]);
        frame(vec![Event::PointerMoved(pos2(200., 190.))]);
        frame(vec![
            Event::PointerMoved(pos2(200., 170.)),
            event(170., false),
        ]);
    }
    r
}
#[test]
fn picker_drag_uses_release_and_preserves_input() {
    for fast in [false, true] {
        for channel in 0..4 {
            let r = gesture(0, false, channel, fast);
            let pts = r.advanced.points(channel);
            assert_eq!(pts.len(), 3);
            assert_eq!(pts[1].y, pts[1].x + 30);
        }
        let r = gesture(0, true, 0, fast);
        assert!(r.advanced.regions.amount.contains(&30));
        let r = gesture(1, false, 0, fast);
        assert!(r.advanced.mixer.iter().any(|b| b.contains(&20)));
    }
}
