use super::*;

fn exercise(src: &Linear, label: &str, texture: bool) {
    let ctx = egui::Context::default();
    let mut r = Recipe::default();
    r.advanced.masks[0] = Mask {
        kind: Kind::Foreground,
        locked: true,
        radius: 2,
        ..Default::default()
    };
    r.advanced.masks[0].select.texture = texture;
    let mut c = Controls {
        drawing: true,
        section: 4,
        mask_id: 1,
        ..Default::default()
    };
    let image = Rect::from_min_size(pos2(38., 32.), vec2(540., 360.));
    let mut times = Vec::new();
    let mut releases = Vec::new();
    let mut uploads = 0;
    let mut frame =
        |uv: Vec2, pressed: Option<bool>, alt: bool, r: &mut Recipe, c: &mut Controls| {
            let pos = image.min + uv * image.size();
            let mut input = egui::RawInput::default();
            input.modifiers.alt = alt;
            input.events.push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = pressed {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: input.modifiers,
                });
            }
            let start = std::time::Instant::now();
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (_, response) =
                        ui.allocate_exact_size(vec2(620., 420.), egui::Sense::click_and_drag());
                    canvas(
                        ui,
                        &response,
                        image,
                        r,
                        c,
                        [src.width(), src.height()],
                        Some(src),
                    );
                });
            });
            let ms = start.elapsed().as_secs_f64() * 1000.;
            let id = c.matte.as_ref().unwrap().1.id();
            if r.advanced.masks[0].count > 2 {
                let overlay = out
                    .shapes
                    .iter()
                    .position(|v| matches!(&v.shape,egui::Shape::Mesh(mesh) if mesh.texture_id==id))
                    .unwrap();
                let pin = out
                    .shapes
                    .iter()
                    .position(
                        |v| matches!(&v.shape,egui::Shape::Circle(circle) if circle.radius==7.),
                    )
                    .unwrap();
                assert!(overlay < pin, "mask tint must stay under the mark signs");
            }
            if !out.textures_delta.set.iter().any(|(k, _)| *k == id) {
                return;
            }
            uploads += 1;
            if pressed == Some(false) {
                let tex = &out
                    .textures_delta
                    .set
                    .iter()
                    .find(|(k, _)| *k == id)
                    .unwrap()
                    .1
                    .image;
                assert_eq!(tex.size()[0], 512);
                releases.push(ms);
            } else if c.mask_press.is_some() {
                times.push(ms);
            }
        };
    frame(Vec2::splat(0.5), None, false, &mut r, &mut c);
    let mut drag = |from: Vec2, to: Vec2, mode: usize, alt: bool| {
        c.guide = mode;
        frame(from, Some(true), alt, &mut r, &mut c);
        frame((from + to) * 0.5, None, alt, &mut r, &mut c);
        frame(to, Some(false), alt, &mut r, &mut c);
        assert!(c.guide_origin.is_none() && !c.painting);
        r.advanced.masks[0]
    };
    let a = Vec2::splat(0.15);
    let b = Vec2::splat(0.85);
    let boxed = drag(a, b, 0, false);
    assert_eq!(boxed.count, 2);
    assert_eq!(boxed.points[..2], [pack(a), pack(b)]);
    let keep = vec2(0.4, 0.5);
    let remove = vec2(0.7, 0.45);
    let painted = drag(keep, keep + vec2(0.05, 0.), 1, false);
    assert_eq!(painted.starts[2], 2);
    let both = drag(remove, remove + vec2(0., 0.07), 1, true);
    assert_eq!(both.starts[painted.count as usize], -2);
    let moved = drag(vec2(a.x, b.y), vec2(0.1, 0.91), 0, false);
    assert_eq!(moved.points[0], pack(vec2(b.x, a.y)));
    // Round-tripping through screen coordinates can straddle a 16-bit half-step.
    assert!((point(moved.points[1]) - vec2(0.1, 0.91)).abs().max_elem() <= 1. / 65535.);
    assert_eq!(moved.points[2..], both.points[2..]);
    assert_eq!(moved.starts, both.starts);
    let replacement = drag(vec2(0.25, 0.3), vec2(0.8, 0.75), 0, false);
    assert_eq!(replacement.points[2..], both.points[2..]);
    assert_eq!(replacement.starts, both.starts);
    assert_ne!(replacement.points[..2], moved.points[..2]);
    let tapped = drag(a, a, 0, false);
    assert!(tapped == replacement);
    assert_eq!(releases.len(), 5);
    assert_eq!(uploads, 13); // initial, three box moves & releases, two three-frame marks
    let field = selection::prepare(&tapped, Some(src)).unwrap();
    assert_eq!(field.sample(keep), 1.);
    assert_eq!(field.sample(remove), 0.);
    times.sort_by(f64::total_cmp);
    releases.sort_by(f64::total_cmp);
    eprintln!(
        "{label} texture={texture} live max {:.2} ms, release median {:.2} ms, max {:.2} ms",
        times.last().unwrap(),
        releases[2],
        releases.last().unwrap()
    );
}

#[test]
fn foreground_handles_and_marks() {
    exercise(&Linear::new(192, 128), "flat", false);
}

#[test]
#[ignore = "local public camera fixtures"]
fn foreground_camera_frames() {
    let mut paths = crate::decode::files(std::path::Path::new("samples")).unwrap();
    paths.sort();
    assert_eq!(paths.len(), 5);
    for path in paths {
        let src =
            crate::decode::linear_recipe(&path, &Default::default(), Recipe::default()).unwrap();
        for texture in [false, true] {
            exercise(&src, path.file_name().unwrap().to_str().unwrap(), texture);
        }
    }
}
