use super::*;
#[test]
fn brush_frame_updates() {
    let bench = std::env::var_os("FASTBRIDGE_BRUSH_BENCH").is_some();
    for layers in [1, 2] {
        let ctx = egui::Context::default();
        let mut r = Recipe::default();
        let mut controls = Controls {
            drawing: true,
            section: 4,
            mask_id: 1,
            ..Default::default()
        };
        for (i, m) in r.advanced.masks.iter_mut().take(layers).enumerate() {
            m.kind = Kind::Brush;
            m.operation = if i == 0 { 0 } else { 1 };
            m.radius = 4;
            for k in 0..8 {
                let pos = |j| {
                    pack(vec2(
                        0.1 + 0.1 * k as f32 + 0.006 * j as f32,
                        0.12 + 0.21 * (k % 4) as f32 + 0.01 * j as f32,
                    ))
                };
                assert!(m.begin(pos(0), k % 3 == 2));
                for j in 1..8 {
                    m.append_point(pos(j), 0);
                }
            }
        }
        let mut times = Vec::new();
        let n = if bench { 100 } else { 3 };
        for j in 0..=n + 1 {
            let pos = pos2(60. + (j as f32 * 6.), 210. + (j as f32 * 0.16).sin() * 60.);
            let mut input = egui::RawInput::default();
            input.events.push(egui::Event::PointerMoved(pos));
            if j == 1 || j == n + 1 {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: j == 1,
                    modifiers: Default::default(),
                });
            }
            let start = std::time::Instant::now();
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(720., 480.), egui::Sense::click_and_drag());
                    canvas(
                        ui,
                        &response,
                        rect,
                        &mut r,
                        &mut controls,
                        [6000, 4000],
                        None,
                    );
                });
            });
            let ms = start.elapsed().as_secs_f64() * 1000.;
            let id = controls.matte.as_ref().unwrap().1.id();
            let tex = &out
                .textures_delta
                .set
                .iter()
                .find(|(k, _)| *k == id)
                .unwrap()
                .1
                .image;
            let live = j > 0 && j <= n;
            assert_eq!(tex.size()[0], if live { 144 } else { 512 });
            if live {
                times.push(ms);
            }
            if j == n + 1 && bench {
                times.sort_by(f64::total_cmp);
                eprintln!(
                    "layers={layers} median={:.3} p95={:.3} release={ms:.3} ms",
                    times[49], times[94]
                );
            }
        }
        assert_eq!(r.advanced.masks[0].strokes(), 9);
        assert!(!controls.painting);
    }
}
