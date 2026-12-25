//! Local tone and detail. Spatial taps read the immutable source so a tile
//! and a full-frame export have identical support at their borders.
use super::*;
use crate::camera::eyes::{Eyes, Part, Target};
#[derive(Default, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Local {
    pub linear: bool,
    #[serde(skip_serializing_if = "is_zero")]
    reduction: u8,
    sliders: [i8; 5],
    curve: [i16; 9],
}
fn is_zero(v: &u8) -> bool {
    *v == 0
}
impl Local {
    pub(super) fn set_export_amount(&mut self, amount: u8) {
        self.reduction = 100 - amount.min(100);
    }
    pub(super) fn export_amount(&self) -> Option<u8> {
        (!self.linear && self.sliders == [0; 5] && self.curve == [0; 9])
            .then_some(100 - self.reduction)
    }
    pub fn amount(&self) -> f32 {
        1. - self.reduction as f32 * 0.01
    }
    pub fn amount_slider(&mut self, ui: &mut Ui) {
        let mut amount = 100 - self.reduction;
        slider(ui, "Amount %", &mut amount, 0..=100, 100);
        self.reduction = 100 - amount;
    }
    pub fn empty(&self) -> bool {
        *self == Self::default()
    }
    pub fn valid(&self) -> bool {
        self.reduction <= 100
            && self.sliders.iter().all(|v| v.unsigned_abs() <= 100)
            && self
                .curve
                .iter()
                .enumerate()
                .all(|(i, &v)| (0..=256).contains(&(v as i32 + 32 * i as i32)))
    }
    fn curve_panel(&mut self, ui: &mut Ui, mask_id: u64) {
        let (r, res) = ui.allocate_exact_size(
            vec2(ui.available_width(), 120.),
            egui::Sense::click_and_drag(),
        );
        if let Some(p) = res.interact_pointer_pos() {
            let i = ((p.x - r.left()) * 8. / r.width()).round().clamp(0., 8.) as usize;
            self.curve[i] = if crate::camera::slider_reset(
                ui,
                &res,
                &format!("mask {mask_id} curve point {i}"),
            ) {
                0
            } else {
                ((r.bottom() - p.y) * 256. / r.height())
                    .round()
                    .clamp(0., 256.) as i16
                    - i as i16 * 32
            };
        }
        ui.painter().rect_filled(r, 3., C::from_gray(34));
        ui.painter()
            .line_segment([r.left_bottom(), r.right_top()], (1., C::GRAY));
        let pos = |x: f32| {
            pos2(
                r.left() + x * r.width(),
                r.bottom() - curve(&self.curve, x) * r.height(),
            )
        };
        ui.painter().add(egui::Shape::line(
            (0..=128).map(|i| pos(i as f32 / 128.)).collect(),
            (1.5, C::LIGHT_BLUE),
        ));
        for i in 0..=8 {
            ui.painter().circle_filled(pos(i as f32 / 8.), 3., C::WHITE);
        }
        if ui.button("Reset local curve").clicked() {
            self.curve = [0; 9];
        }
    }
    pub fn apply(&self, c: &mut [f32; 3], w: f32, p: Vec2, src: Option<&Linear>) {
        let [texture, clarity, haze, sharp, noise] = self.sliders.map(|v| v as f32 * 0.01);
        if let Some(src) = src
            && (texture != 0. || clarity != 0. || sharp != 0. || noise != 0.)
        {
            let center = source_color(src, p);
            let step = vec2(1. / src.width() as f32, 1. / src.height() as f32);
            for (radius, gain) in [(1., sharp), (3., texture * 0.7), (12., clarity * 0.65)] {
                if gain == 0. && (radius != 1. || noise == 0.) {
                    continue;
                }
                let mut delta = [0.; 3];
                for direction in [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y] {
                    let neighbor = source_color(src, p + direction * step * radius);
                    for i in 0..3 {
                        delta[i] += (center[i] - neighbor[i]) * 0.25;
                    }
                }
                let detail = luma(delta);
                let denoise = if radius == 1. {
                    noise / (1. + (detail * 18.).powi(2))
                } else {
                    0.
                };
                for i in 0..3 {
                    c[i] += w * (detail * gain - delta[i] * denoise);
                }
            }
        }
        if haze != 0. {
            let veil = haze * c[0].min(c[1]).min(c[2]).clamp(0., 0.85) * 0.7;
            for v in c.iter_mut() {
                *v += w * ((*v - veil) / (1. - veil) - *v);
            }
        }
        if self.curve != [0; 9] {
            for v in c.iter_mut() {
                *v += w * (curve(&self.curve, v.clamp(0., 1.)) - *v);
            }
        }
    }
}
pub(crate) fn linear(a: &Advanced) -> bool {
    a.groups.is_some()
        && a.layer_refs()
            .any(|(_, m)| m.operation == 0 && !m.hidden && m.kind != Kind::Off && m.local.linear)
}
pub(crate) struct LinearMasks<'a> {
    projection: Projection,
    groups: Vec<(Vec<&'a Mask>, Vec<selection::Prepared>, [f32; 3])>,
}
impl<'a> LinearMasks<'a> {
    pub(crate) fn new(r: &'a Recipe, src: &Linear) -> Option<Self> {
        if !linear(&r.advanced) {
            return None;
        }
        let projection = Projection::new(r.clone(), [src.width(), src.height()]);
        let mut groups = Vec::new();
        for (i, (_, m)) in r.advanced.layer_refs().enumerate() {
            if !m.hidden && m.local.linear && m.operation == 0 && m.kind != Kind::Off {
                let group = overlay_group(&r.advanced, i, false);
                let fields = group
                    .iter()
                    .map(|mask| {
                        selection::Prepared::new(
                            mask,
                            &r.advanced,
                            projection.aspect(),
                            Some(src),
                            None,
                        )
                    })
                    .collect();
                let ev = (m.exposure as f32 / 100.).exp2();
                let warm = (m.light[3] as f32 / 150.).exp2();
                let tint = (m.light[4] as f32 / 180.).exp2();
                groups.push((
                    group,
                    fields,
                    [ev * warm * tint, ev / tint, ev / warm * tint],
                ));
            }
        }
        Some(Self { projection, groups })
    }
    pub(crate) fn apply(&self, src: &Linear, x: f32, y: f32, mut rgb: [f32; 3]) -> [f32; 3] {
        let p = self.projection.map(vec2(x, y));
        let c = source_color(src, p);
        for (group, fields, gains) in &self.groups {
            let w = overlay_colors(group, fields, p, self.projection.aspect(), c, c)
                * group[0].local.amount();
            for i in 0..3 {
                rgb[i] *= 1. + w * (gains[i] - 1.);
            }
        }
        rgb
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_linear_and_detail_stay_inside_and_match_tile() {
        let src = Linear::from_fn(80, 60, |x, y| {
            image::Rgb([6000 + x as u16 * 90, 7000 + y as u16 * 80, 11000])
        });
        let mut r = Recipe::default();
        let orig = develop::render(&src, r.clone(), u32::MAX);
        let mut m = Mask {
            kind: Kind::Linear,
            locked: true,
            exposure: 80,
            count: 2,
            ..Default::default()
        };
        m.points[0] = pack(vec2(0.1, 0.5));
        m.points[1] = pack(vec2(0.6, 0.5));
        m.light[3] = 11;
        m.local.linear = true;
        m.local.sliders = [40, 50, 12, 30, 40];
        m.local.curve[3] = 12;
        r.advanced.replace_layers(vec![(7, m)]);
        let full = develop::render(&src, r.clone(), u32::MAX);
        assert_ne!(orig[(4, 10)], full[(4, 10)]);
        for x in 55..80 {
            for y in 0..60 {
                assert_eq!(orig[(x, y)], full[(x, y)]);
            }
        }
        let tile = develop::native_tile(&src, r, [11, 7, 40, 33]);
        assert_eq!(
            tile,
            image::imageops::crop_imm(&full, 11, 7, 40, 33).to_image()
        );
    }
    #[test]
    fn invalid_local_curves_are_rejected() {
        let mut a = Local::default();
        a.curve[8] = 5;
        assert!(!a.valid());
    }
}

#[test]
fn amount_zero_preserves_texture_with_linear_and_display_adjustments() {
    let src = Linear::from_pixel(32, 32, image::Rgb([18000, 23000, 31000]));
    let baseline = develop::render(&src, Recipe::default(), u32::MAX);
    for linear in [false, true] {
        let mut r = Recipe::default();
        let mut m = Mask {
            kind: Kind::Linear,
            locked: true,
            count: 2,
            exposure: 100,
            ..Default::default()
        };
        m.set_anchor(0, vec2(0., 0.));
        m.set_anchor(1, vec2(1., 0.));
        m.local.linear = linear;
        m.local.reduction = 100;
        r.advanced.replace_layers(vec![(1, m)]);
        assert_eq!(develop::render(&src, r.clone(), u32::MAX), baseline);
        r.advanced.mask_mut(0).local.reduction = 0;
        assert_ne!(develop::render(&src, r, u32::MAX), baseline);
    }
}

fn clear(m: &mut Mask, part: Part) {
    match part {
        Part::Layer => m.hidden = true,
        Part::Tone => {
            m.exposure = 0;
            m.light[..3].fill(0);
        }
        Part::Color => {
            m.saturation = 0;
            m.light[3..].fill(0);
        }
        Part::Effects => m.local.sliders[..3].fill(0),
        Part::Detail => m.local.sliders[3..].fill(0),
        Part::Curve => m.local.curve.fill(0),
    }
}
pub(crate) fn bypass_local(a: &mut Advanced, id: u64, part: Part) {
    let pos = a.layer_refs().position(|(key, _)| key == id);
    if let Some(i) = pos {
        clear(a.mask_mut(i), part);
    }
}
pub(super) fn panel(ui: &mut Ui, m: &mut Mask, id: u64, eyes: &mut Eyes) {
    for (part, label) in [
        (Part::Tone, "Light"),
        (Part::Color, "Color"),
        (Part::Effects, "Effects"),
        (Part::Detail, "Detail"),
        (Part::Curve, "Curve"),
    ] {
        let active = match part {
            Part::Tone => m.exposure != 0 || m.light[..3] != [0; 3],
            Part::Color => m.saturation != 0 || m.light[3..] != [0; 2],
            Part::Effects => m.local.sliders[..3] != [0; 3],
            Part::Detail => m.local.sliders[3..] != [0; 2],
            Part::Curve => m.local.curve != [0; 9],
            Part::Layer => false,
        };
        let key = ui.make_persistent_id(("local-section", id, label));
        let mut open = ui
            .data(|d| d.get_temp::<bool>(key))
            .unwrap_or(matches!(part, Part::Tone) || active);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - ui.spacing().item_spacing.x - 22.).max(40.);
            let (row, response) = ui.allocate_exact_size(vec2(width, 22.), egui::Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
            });
            if response.clicked() {
                open = !open;
                ui.data_mut(|d| d.insert_temp(key, open));
            }
            if ui.is_rect_visible(row) {
                let style = ui.style().interact(&response);
                if response.hovered() || response.has_focus() {
                    ui.painter().rect_filled(row, 3., style.weak_bg_fill);
                }
                let color = style.fg_stroke.color;
                let centre = row.left_center() + vec2(9., 0.);
                let dir = if open { vec2(0., 1.) } else { vec2(1., 0.) };
                let tip = centre + dir * 2.;
                for side in [-1., 1.] {
                    let end = centre - dir * 2. + dir.rot90() * (4. * side);
                    ui.painter().line_segment([tip, end], (1.5, color));
                }
                if active {
                    ui.painter().circle_filled(row.right_center() - vec2(6., 0.), 3., crate::accent());
                }
                ui.painter().text(
                    row.left_center() + vec2(21., 0.),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::TextStyle::Button.resolve(ui.style()),
                    color,
                );
            }
            if eyes.button(ui, Target::Local(id, part), active, true) {
                clear(m, part);
            }
        });
        if !open {
            continue;
        }
        ui.push_id(label, |ui| match part {
            Part::Tone => {
                let mut ev = m.exposure as f32 * 0.01;
                slider(ui, "Exposure", &mut ev, -3.0..=3., 0.);
                m.exposure = (ev * 100.).round() as i16;
                for (name, v) in ["Contrast", "Highlights", "Shadows"]
                    .into_iter()
                    .zip(&mut m.light[..3])
                {
                    slider(ui, name, v, -100..=100, 0);
                }
                ui.checkbox(&mut m.local.linear,"Linear light")
                    .on_hover_text("Apply exposure and white balance before tone mapping using source-based coverage. CPU preview.");
            }
            Part::Color => {
                for (name, v) in ["Temperature", "Tint"].into_iter().zip(&mut m.light[3..]) {
                    slider(ui, name, v, -100..=100, 0);
                }
                slider(ui, "Saturation", &mut m.saturation, -100..=100, 0);
            }
            Part::Effects => {
                for (name, v) in ["Texture", "Clarity", "Dehaze"]
                    .into_iter()
                    .zip(&mut m.local.sliders[..3])
                {
                    slider(ui, name, v, -100..=100, 0);
                }
            }
            Part::Detail => {
                slider(ui, "Sharpness", &mut m.local.sliders[3], -100..=100, 0);
                slider(ui, "Noise reduction", &mut m.local.sliders[4], 0..=100, 0);
            }
            Part::Curve => m.local.curve_panel(ui, id),
            Part::Layer => {}
        });
    }
}
#[test]
fn nearby_local_curve_points_do_not_share_reset() {
    let ctx = egui::Context::default();
    let mut local = Local::default();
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
                egui::CentralPanel::default().show(ctx, |ui| {
                    local.curve_panel(ui, 42);
                });
            },
        );
        local.curve[3]
    };
    let first = pos2(65., 68.);
    let second = pos2(66., 68.);
    frame(0., first, None);
    frame(0.1, first, Some(true));
    frame(0.13, first, Some(false));
    frame(0.18, second, Some(true));
    assert_eq!(frame(0.21, second, Some(false)), 32);
    frame(1.0, second, Some(true));
    frame(1.03, second, Some(false));
    frame(1.08, second, Some(true));
    assert_eq!(frame(1.11, second, Some(false)), 0);
}
#[test]
fn bypass_uses_stable_mask_ids_without_mutating_sources() {
    let mut a = Advanced::default();
    let mut m = Mask::default();
    m.kind = Kind::Brush;
    m.exposure = 100;
    m.light = [1, 2, 3, 4, 5];
    m.saturation = 50;
    a.replace_layers(vec![(47, m), (63, m)]);
    let mut preview = a.clone();
    bypass_local(&mut preview, 63, Part::Tone);
    assert_eq!(preview.mask_at(1).light, [0, 0, 0, 4, 5]);
    assert_eq!(preview.mask_at(1).saturation, 50);
    assert_eq!(preview.mask_at(0), &m);
    assert_eq!(a.mask_at(1), &m);
    bypass_local(&mut preview, 47, Part::Layer);
    assert!(preview.mask_at(0).hidden && !a.mask_at(0).hidden);
}

#[test]
fn narrow_local_tone_header_toggles_without_changing_the_mask() {
    let ctx = egui::Context::default();
    let mut m = Mask {
        kind: Kind::Linear,
        exposure: 35,
        ..Default::default()
    };
    let before = m;
    let mut eyes = Eyes::default();
    let mut draw = |events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(285., 512.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| panel(ui, &mut m, 17, &mut eyes));
            },
        )
    };
    let text = |out: &egui::FullOutput, label: &str| {
        out.shapes.iter().find_map(|s| {
            if let egui::Shape::Text(t) = &s.shape
                && t.galley.text() == label
            {
                let rect = Rect::from_min_size(t.pos, t.galley.size());
                assert!(s.clip_rect.contains_rect(rect));
                return Some(rect);
            }
            None
        })
    };
    draw(vec![]);
    for open in [true, false, true] {
        let out = draw(vec![]);
        assert_eq!(text(&out, "Exposure").is_some(), open);
        let pos = text(&out, "Light").unwrap().left_center() - vec2(12., 0.);
        draw(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            draw(vec![egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: Default::default(),
            }]);
        }
    }
    assert_eq!(m, before);
    assert!(eyes.target.is_none());
}
