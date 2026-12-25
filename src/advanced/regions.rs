use super::*;

const LABELS: [&str; 4] = ["Shadows", "Darks", "Lights", "Highlights"];
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub(super) struct Regions {
    pub(super) amount: [i8; 4],
    split: [u8; 3],
}
impl Default for Regions {
    fn default() -> Self {
        Self {
            amount: [0; 4],
            split: [25, 50, 75],
        }
    }
}
impl Regions {
    pub fn neutral(&self) -> bool {
        *self == Self::default()
    }
    pub fn active(&self) -> bool {
        self.amount != [0; 4]
    }
    pub fn valid(&self) -> bool {
        let [a, b, c] = self.split;
        a >= 5
            && b.saturating_sub(a) >= 5
            && c.saturating_sub(b) >= 5
            && c <= 95
            && self.amount.iter().all(|v| (-100..=100).contains(v))
    }
    fn edges(self) -> [u8; 5] {
        let [a, b, c] = self.split;
        [0, a, b, c, 100]
    }
    pub(super) fn band(self, x: f32) -> usize {
        self.split.partition_point(|&v| v as f32 <= x * 100.)
    }
    // Compose four increasing maps. Smoothstep has maximum slope 1.5.
    // Capping displacement at half the shorter side keeps slope >= 0.25
    // per map, even at full strength. Both endpoints remain fixed.
    pub fn map(self, mut x: f32) -> f32 {
        let e = self.edges();
        for (i, v) in self.amount.into_iter().enumerate() {
            if v == 0 {
                continue;
            }
            let peak = (e[i] as f32 + e[i + 1] as f32) * 0.005;
            let left = (peak - e[i] as f32 * 0.01 + 0.28).min(peak);
            let right = (e[i + 1] as f32 * 0.01 - peak + 0.28).min(1. - peak);
            let t = if x < peak {
                1. - (peak - x) / left
            } else {
                1. - (x - peak) / right
            };
            if t > 0. {
                x += v as f32 * 0.005 * left.min(right) * t * t * (3. - 2. * t);
            }
        }
        x
    }
}

pub(super) fn edit(ui: &mut Ui, a: &mut Advanced, s: &mut Controls, r: Rect, response: Response) {
    let v = &mut a.regions;
    let x_at = |x: f32| ((x - r.left()) / r.width()).clamp(0., 1.);
    let at = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.bottom() - y * r.height());
    let hover = response.hover_pos().map(|p| v.band(x_at(p.x)));
    if response.drag_started() {
        if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
            let i = v.band(x_at(p.x));
            s.region_drag = Some((i, v.amount[i] as i16, p.y));
        }
    }
    if response.dragged() {
        if let (Some((i, base, y)), Some(p)) = (s.region_drag, response.interact_pointer_pos()) {
            v.amount[i] = (base as f32 + (y - p.y) * 400. / r.height())
                .round()
                .clamp(-100., 100.) as i8;
        }
    } else {
        s.region_drag = None;
    }
    if let Some(i) = hover
        && crate::camera::slider_reset(ui, &response, &format!("curve region {i}"))
    {
        v.amount[i] = 0;
    }
    response.on_hover_cursor(egui::CursorIcon::ResizeVertical);
    let mut focus = s
        .region_drag
        .map(|d| d.0)
        .or(hover)
        .or_else(|| s.sampled.filter(|&i| s.drawing && i < 4));
    let (strip, h) = ui.allocate_exact_size(
        vec2(ui.available_width(), 22.),
        egui::Sense::click_and_drag(),
    );
    let h = h.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    let y = strip.center().y;
    ui.painter().line_segment(
        [pos2(r.left(), y), pos2(r.right(), y)],
        (2., crate::muted()),
    );
    let nearest = |x: f32| {
        let t = (x_at(x) * 100.).round() as u8;
        (0..3).min_by_key(|&i| v.split[i].abs_diff(t)).unwrap()
    };
    let hover = h.hover_pos().map(|p| nearest(p.x));
    let id = h.id.with("divider");
    if h.is_pointer_button_down_on()
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        ui.data_mut(|d| {
            d.get_temp_mut_or_insert_with(id, || nearest(origin.x));
        });
    }
    let selected = ui.data(|d| d.get_temp::<usize>(id)).or(hover);
    if let Some(i) = selected {
        let e = v.edges();
        let lo = e[i] + 5;
        let hi = e[i + 2] - 5;
        if crate::camera::slider_reset(ui, &h, &format!("curve divider {i}")) {
            v.split[i] = Regions::default().split[i].clamp(lo, hi);
        } else if (h.dragged() || h.drag_stopped() || h.clicked())
            && let Some(q) = h.interact_pointer_pos()
        {
            v.split[i] = ((x_at(q.x) * 100.).round() as u8).clamp(lo, hi);
        }
        h.clone().on_hover_text(format!(
            "{} / {}  {}%",
            LABELS[i],
            LABELS[i + 1],
            v.split[i]
        ));
    }
    if !h.is_pointer_button_down_on() {
        ui.data_mut(|d| d.remove::<usize>(id));
    }
    for i in 0..3 {
        let p = pos2(at(v.split[i] as f32 / 100., 0.).x, y);
        ui.painter().circle_filled(
            p,
            5.,
            if selected == Some(i) {
                crate::accent()
            } else {
                crate::fg()
            },
        );
    }
    for i in (0..4).rev() {
        let start = ui.cursor().min;
        global_slider(ui, LABELS[i], &mut v.amount[i], -100..=100, 0);
        if ui.rect_contains_pointer(Rect::from_min_max(start, ui.min_rect().max)) {
            focus = Some(i);
        }
    }
    if let Some(i) = focus {
        let (mut lo, mut hi) = (*v, *v);
        lo.amount[i] = -100;
        hi.amount[i] = 100;
        let mut mesh = egui::Mesh::default();
        for k in 0..=128 {
            let x = k as f32 / 128.;
            for f in [lo, hi] {
                mesh.colored_vertex(at(x, f.map(x)), crate::fg().gamma_multiply(0.17));
            }
            let j = k * 2;
            if k > 0 {
                mesh.add_triangle(j - 2, j - 1, j);
                mesh.add_triangle(j, j - 1, j + 1);
            }
        }
        ui.painter().add(mesh);
        ui.painter().text(
            r.right_bottom() - vec2(5., 4.),
            egui::Align2::RIGHT_BOTTOM,
            format!("{} {:+}", LABELS[i], v.amount[i]),
            egui::FontId::proportional(13.),
            crate::fg(),
        );
    }
    ui.painter().add(egui::Shape::line(
        (0..=128)
            .map(|k| {
                let x = k as f32 / 128.;
                at(x, v.map(x))
            })
            .collect(),
        (2., crate::fg()),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adjacent_regions_do_not_share_double_click_reset() {
        let ctx = egui::Context::default();
        let mut a = Advanced::default();
        a.regions.amount = [10, 20, 30, 40];
        let mut s = Controls::default();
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
                    screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(512., 512.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let r = Rect::from_min_size(pos2(40., 40.), vec2(200., 100.));
                        let hit = ui.allocate_rect(r, egui::Sense::click_and_drag());
                        edit(ui, &mut a, &mut s, r, hit);
                    });
                },
            );
            a.regions.amount[2]
        };
        let first = pos2(139., 80.);
        let second = pos2(141., 80.);
        frame(0., first, None);
        frame(0.1, first, Some(true));
        frame(0.13, first, Some(false));
        frame(0.18, second, Some(true));
        assert_eq!(frame(0.21, second, Some(false)), 30);
        frame(1.0, second, Some(true));
        frame(1.03, second, Some(false));
        frame(1.08, second, Some(true));
        assert_eq!(frame(1.11, second, Some(false)), 0);
    }
    #[test]
    fn regional_limits_preserve_order_and_endpoints() {
        for split in [[25, 50, 75], [5, 10, 15], [85, 90, 95], [5, 50, 95]] {
            for bits in 0..16 {
                let v = Regions {
                    split,
                    amount: std::array::from_fn(|i| if bits & (1 << i) == 0 { -100 } else { 100 }),
                };
                assert!(v.valid());
                assert_eq!(v.map(0.), 0.);
                assert_eq!(v.map(1.), 1.);
                let mut last = 0.;
                for k in 1..=4096 {
                    let y = v.map(k as f32 / 4096.);
                    assert!(y > last);
                    last = y;
                }
            }
        }
    }
    #[test]
    fn regional_recipe_roundtrip() {
        let mut a = Advanced::default();
        a.regions.amount[1] = 80;
        a.regions.split[1] = 42;
        a.curves[2][4] = 9;
        assert!(a.regions.map(0.35) > 0.35);
        assert_eq!(a, indexed::Compact::from(a.clone()).expand());
        assert_eq!(
            a,
            serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap()
        );
        a.regions.split[1] = 25;
        assert!(!valid(&a));
    }
}
#[cfg(test)]
#[test]
fn regional_strip_keeps_the_same_divider_through_a_drag() {
    let ctx = egui::Context::default();
    let mut a = Advanced::default();
    let mut s = Controls::default();
    let mut frame = |x: f32, pressed: Option<bool>| {
        let pos = pos2(x, 122.);
        let mut events = vec![egui::Event::PointerMoved(pos)];
        if let Some(pressed) = pressed {
            events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(320., 450.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (r, h) =
                        ui.allocate_exact_size(vec2(240., 100.), egui::Sense::click_and_drag());
                    edit(ui, &mut a, &mut s, r, h);
                });
            },
        );
        a.regions.split
    };
    frame(128., None);
    frame(128., Some(true));
    assert_eq!(frame(152., None), [25, 60, 75]);
    assert_eq!(frame(200., None), [25, 70, 75]);
    assert_eq!(frame(176., Some(false)), [25, 70, 75]);
}
