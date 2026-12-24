use super::*;

impl Kind {
    pub(super) fn tonal(self) -> bool {
        self == Self::Luminance
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Samples {
    count: u8,
    rgb: [[u8; 3]; 5],
}
impl Samples {
    pub(super) fn single(rgb: [u8; 3]) -> Self {
        Self {
            count: 1,
            rgb: [rgb, [0; 3], [0; 3], [0; 3], [0; 3]],
        }
    }
    pub(super) fn single_rgb(&self) -> Option<[u8; 3]> {
        (self.count == 1).then_some(self.rgb[0])
    }
    pub(super) fn valid(self) -> bool {
        (1..=5).contains(&self.count)
    }
    pub(super) fn distance(&self, c: [f32; 3]) -> f32 {
        // Keep hue, brightness and neutral samples distinguishable.
        self.rgb[..self.count as usize]
            .iter()
            .map(|sample| {
                let [r, g, b] = std::array::from_fn(|i| c[i] - sample[i] as f32 / 255.);
                r * r + g * g + b * b
            })
            .fold(f32::INFINITY, f32::min)
            .sqrt()
            * 100.
    }
}

pub(super) fn coverage(band: [u8; 4], v: f32) -> f32 {
    let [a, b, c, d] = band.map(f32::from);
    if v < b {
        smooth((v - a) / (b - a).max(0.001))
    } else if v > c {
        smooth((d - v) / (d - c).max(0.001))
    } else {
        1.
    }
}

// Bound sampling work independently of sensor resolution and zoom.
pub(super) fn sample(
    m: &mut Mask,
    rect: Rect,
    append: bool,
    mut read: impl FnMut(egui::Pos2) -> [f32; 3],
) {
    let n = if rect.size().max_elem() < 3. { 1 } else { 16 };
    let mut lo = 100f32;
    let mut hi = 0f32;
    let mut sum = [0.; 3];
    for y in 0..n {
        for x in 0..n {
            let c = read(rect.min + rect.size() * vec2(x as f32 + 0.5, y as f32 + 0.5) / n as f32);
            let v = luma(c) * 100.;
            lo = lo.min(v);
            hi = hi.max(v);
            for i in 0..3 {
                sum[i] += c[i];
            }
        }
    }
    if m.kind.tonal() {
        let a = (lo.round() as u8).saturating_sub(5);
        let b = (hi.round() as u8 + 5).min(100);
        m.band = Some([a.saturating_sub(25), a, b, (b + 25).min(100)]);
    } else {
        let mut colors = m.colors.filter(|_| append).unwrap_or(Samples {
            count: 0,
            rgb: [[0; 3]; 5],
        });
        if colors.count < 5 {
            colors.rgb[colors.count as usize] =
                sum.map(|v| (v * 255. / (n * n) as f32).round() as u8);
            colors.count += 1;
            m.colors = Some(colors);
        }
    }
}

fn tonal_strip(ui: &mut Ui, m: &mut Mask, mask_id: u64) {
    let c = m.center as f32;
    let r = m.range as f32;
    let inner = r * (1. - m.feather as f32 * 0.01);
    let mut stops = m.band.unwrap_or_else(|| {
        [c - r, c - inner, c + inner, c + r].map(|v| v.round().clamp(0., 100.) as u8)
    });
    let (area, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), 58.),
        egui::Sense::click_and_drag(),
    );
    let bar = area.shrink2(vec2(10., 17.));
    let x = |v: u8| bar.left() + bar.width() * v as f32 / 100.;
    let pt = |i: usize| {
        pos2(
            x(stops[i]),
            if i == 0 || i == 3 {
                bar.bottom() + 4.
            } else {
                bar.top() - 4.
            },
        )
    };
    let id = response.id.with("handle");
    let target = response.interact_pointer_pos().map(|pos| {
        let at = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
        (0..4)
            .min_by(|&a, &b| pt(a).distance_sq(at).total_cmp(&pt(b).distance_sq(at)))
            .unwrap()
    });
    if target.is_some_and(|i| {
        crate::camera::slider_reset(ui, &response, &format!("mask {mask_id} tonal handle {i}"))
    }) {
        m.band = Some([0, 0, 100, 100]);
    } else if let Some(pos) = response.interact_pointer_pos() {
        if response.drag_started() || response.clicked() {
            ui.data_mut(|d| d.insert_temp(id, target.unwrap()));
        }
        if (response.dragged() || response.clicked() || response.drag_stopped())
            && let Some(i) = ui.data(|d| d.get_temp::<usize>(id))
        {
            let v = ((pos.x - bar.left()) / bar.width() * 100.).round() as u8;
            let left = if i == 0 { 0 } else { stops[i - 1] };
            let right = if i == 3 { 100 } else { stops[i + 1] };
            stops[i] = v.clamp(left, right);
            m.band = Some(stops);
        }
    }
    let p = ui.painter();
    for i in 0..100u8 {
        let v = i as f32 + 0.5;
        let gray = (v * 2.55) as u8;
        let rect = Rect::from_min_max(pos2(x(i), bar.top()), pos2(x(i + 1) + 0.5, bar.bottom()));
        p.rect_filled(rect, 0., C::from_gray(gray));
        p.rect_filled(
            rect,
            0.,
            C::from_black_alpha((170. * (1. - coverage(stops, v))) as u8),
        );
    }
    for (i, &v) in stops.iter().enumerate() {
        let outer = i == 0 || i == 3;
        let y = if outer {
            bar.bottom() + 4.
        } else {
            bar.top() - 4.
        };
        p.vline(x(v), bar.y_range(), (1., crate::accent()));
        p.circle(
            pos2(x(v), y),
            5.,
            if outer { crate::accent() } else { C::WHITE },
            (1., C::BLACK),
        );
    }
    response.on_hover_text("Top handles set the selected tones. Bottom handles soften the edges. Double-click for all tones.");
    ui.horizontal(|ui| {
        for (i, name) in ["Fade in", "Low", "High", "Fade out"].iter().enumerate() {
            let min = if i == 0 { 0 } else { stops[i - 1] };
            let max = if i == 3 { 100 } else { stops[i + 1] };
            if ui
                .add(egui::DragValue::new(&mut stops[i]).range(min..=max))
                .on_hover_text(*name)
                .changed()
            {
                m.band = Some(stops);
            }
        }
    });
}

pub(super) fn panel(ui: &mut Ui, m: &mut Mask, s: &mut Controls) {
    let old = (m.colors, m.band, m.center, m.range);
    if m.kind.tonal() {
        tonal_strip(ui, m, s.mask_id);
        if ui
            .checkbox(&mut s.range_map, "Show luminance map")
            .changed()
        {
            s.drawing = true;
            s.overlay_hidden = false;
            if s.range_map && matches!(s.overlay, 2 | 3) {
                s.overlay = 0;
            }
        }
    } else {
        if let Some(mut colors) = m.colors {
            ui.horizontal_wrapped(|ui| {
                for i in 0..colors.count as usize {
                    let [r, g, b] = colors.rgb[i];
                    let (rect, res) = ui.allocate_exact_size(vec2(30., 28.), egui::Sense::click());
                    ui.painter().circle(
                        rect.center(),
                        10.,
                        C::from_rgb(r, g, b),
                        (1., ui.visuals().text_color()),
                    );
                    if res
                        .on_hover_text("Click to remove. Shift-click the photo to add a color.")
                        .clicked()
                        && colors.count > 1
                    {
                        colors.rgb[i..].rotate_left(1);
                        colors.count -= 1;
                        colors.rgb[colors.count as usize] = [0; 3];
                        m.colors = Some(colors);
                        break;
                    }
                }
            });
        } else {
            slider(ui, "Hue", &mut m.center, 0..=360, 0);
        }
        slider(ui, "Refine", &mut m.range, 1..=100, 25);
    }
    if old != (m.colors, m.band, m.center, m.range) {
        s.overlay_hidden = false;
        s.drawing = true;
    }
}

#[test]
fn nearby_tonal_handles_do_not_share_double_click_reset() {
    let ctx = egui::Context::default();
    let mut m = Mask {
        kind: Kind::Luminance,
        band: Some([48, 49, 51, 52]),
        ..Default::default()
    };
    let mut frame = |time, p, pressed: Option<bool>| {
        let mut events = vec![egui::Event::PointerMoved(p)];
        if let Some(pressed) = pressed {
            events.push(egui::Event::PointerButton {
                pos: p,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: Default::default(),
            });
        }
        let _ = ctx.run(
            egui::RawInput {
                time: Some(time),
                events,
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(200., 200.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| tonal_strip(ui, &mut m, 42));
            },
        );
        m.band.unwrap()
    };
    let first = pos2(98.69, 21.);
    let second = pos2(101.31, 21.);
    frame(0., first, None);
    frame(0.1, first, Some(true));
    frame(0.13, first, Some(false));
    frame(0.18, second, Some(true));
    assert_ne!(frame(0.21, second, Some(false)), [0, 0, 100, 100]);
    frame(1.0, second, Some(true));
    frame(1.03, second, Some(false));
    frame(1.08, second, Some(true));
    assert_eq!(frame(1.11, second, Some(false)), [0, 0, 100, 100]);
}
#[test]
fn range_samples_preserve_soft_edges_and_color_choices() {
    let mut m = Mask {
        kind: Kind::Luminance,
        ..Default::default()
    };
    let rect = Rect::from_min_size(pos2(0., 0.), vec2(80., 60.));
    sample(&mut m, rect, false, |p| {
        if p.x < 40. { [0.4; 3] } else { [0.7; 3] }
    });
    assert_eq!(m.band, Some([10, 35, 75, 100]));
    let w = |m: &Mask, c| m.weight(Vec2::ZERO, Vec2::splat(1.), c);
    assert_eq!(w(&m, [0.5; 3]), 1.);
    assert_eq!(w(&m, [0.; 3]), 0.);
    assert!((w(&m, [0.225; 3]) - 0.5).abs() < 0.001);
    m.invert = true;
    assert_eq!(w(&m, [0.5; 3]), 0.);
    m = Mask {
        kind: Kind::Color,
        ..Default::default()
    };
    sample(&mut m, rect, false, |_| [1., 0., 0.]);
    sample(&mut m, rect, true, |_| [0.5; 3]);
    assert_eq!(w(&m, [1., 0., 0.]), 1.);
    assert_eq!(w(&m, [0.5; 3]), 1.);
    assert_eq!(w(&m, [0., 0., 1.]), 0.);
    assert_eq!(
        serde_json::from_str::<Mask>(&serde_json::to_string(&m).unwrap()).unwrap(),
        m
    );
}
