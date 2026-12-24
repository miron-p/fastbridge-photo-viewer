//! A sampled colour correction after curves and the eight-band mixer.
//! The picker stores the sampled colour rather than a screen coordinate.
use super::*;
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PointColor {
    rgb: [u8; 3],
    hue: i16,
    sat: i8,
    light: i8,
    range: u8,
    variance: u8,
}
impl PointColor {
    pub fn from_rgb(sample: [f32; 3]) -> Self {
        Self {
            rgb: sample.map(|v| (v * 255.).round() as u8),
            hue: 0,
            sat: 0,
            light: 0,
            range: 32,
            variance: 65,
        }
    }
    pub(super) fn resample(&mut self, sample: [f32; 3]) {
        self.rgb = Self::from_rgb(sample).rgb;
    }
    pub fn valid(&self) -> bool {
        self.hue.unsigned_abs() <= 180
            && self.sat.unsigned_abs() <= 100
            && self.light.unsigned_abs() <= 100
            && (1..=180).contains(&self.range)
            && (1..=100).contains(&self.variance)
    }
    pub fn active(&self) -> bool {
        self.hue != 0 || self.sat != 0 || self.light != 0
    }
    fn original(&self) -> [f32; 3] {
        self.rgb.map(|n| n as f32 / 255.)
    }
    pub fn center(&self) -> [f32; 3] {
        hsl(self.original())
    }
    pub(super) fn weight(&self, [h, s, l]: [f32; 3], center: [f32; 3]) -> f32 {
        let delta = (h - center[0]).abs();
        let hue = delta.min(360. - delta) / self.range as f32;
        let width = self.variance as f32 * 0.01;
        let d = hue * hue + ((s - center[1]).powi(2) + (l - center[2]).powi(2)) / (width * width);
        if d >= 1. || s < 1e-5 {
            return 0.;
        }
        smooth(1. - d) * smooth(s / 0.04)
    }
    pub fn apply(&self, c: [f32; 3], center: [f32; 3]) -> [f32; 3] {
        let [h, s, l] = hsl(c);
        let weight = self.weight([h, s, l], center);
        if weight == 0. {
            return c;
        }
        let saturation = if self.sat >= 0 { 1. - s } else { s };
        let brightness = if self.light >= 0 { 1. - l } else { l };
        rgb(
            h + self.hue as f32 * weight,
            (s + saturation * self.sat as f32 * 0.01 * weight).clamp(0., 1.),
            (l + brightness * self.light as f32 * 0.01 * weight).clamp(0., 1.),
        )
    }
    fn set_xy(&mut self, uv: Vec2) {
        self.hue = ((uv.x - 0.5) * 360.).round().clamp(-180., 180.) as i16;
        self.sat = ((0.5 - uv.y) * 200.).round().clamp(-100., 100.) as i8;
    }
    fn draw(&mut self, ui: &mut Ui, sample: usize) {
        let original = self.original();
        let center = self.center();
        let color = |rgb: [f32; 3]| {
            let [r, g, b] = rgb.map(|v| (v * 255.).round() as u8);
            C::from_rgb(r, g, b)
        };
        ui.horizontal(|ui| {
            let w = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
            for (name, c) in [
                ("Sample", original),
                ("Result", self.apply(original, center)),
            ] {
                let (rect, response) = ui.allocate_exact_size(vec2(w, 28.), egui::Sense::hover());
                let [r, g, b] = c.map(|v| (v * 255.).round() as u8);
                response.on_hover_text(format!("RGB {r}  {g}  {b}"));
                ui.painter().rect_filled(rect, 3., color(c));
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    name,
                    egui::FontId::proportional(12.),
                    if luma(c) > 0.55 { C::BLACK } else { C::WHITE },
                );
            }
        });
        let (r, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), 92.),
            egui::Sense::click_and_drag(),
        );
        if let Some(pos) = response.interact_pointer_pos() {
            if crate::camera::slider_reset(ui, &response, &format!("point color sample {sample}")) {
                self.hue = 0;
                self.sat = 0;
            } else if response.clicked() || response.dragged() || response.drag_stopped() {
                self.set_xy((pos - r.min) / r.size());
            }
        }
        let painter = ui.painter();
        if ui.is_rect_visible(r) {
            let mut mesh = egui::Mesh::default();
            for j in 0..=2 {
                for i in 0..=36 {
                    let uv = vec2(i as f32 / 36., j as f32 / 2.);
                    let mut trial = *self;
                    trial.set_xy(uv);
                    mesh.colored_vertex(
                        r.min + r.size() * uv,
                        color(trial.apply(original, center)),
                    );
                    if i < 36 && j < 2 {
                        let k = j * 37 + i;
                        mesh.add_triangle(k, k + 1, k + 37);
                        mesh.add_triangle(k + 1, k + 38, k + 37);
                    }
                }
            }
            painter.add(egui::Shape::mesh(mesh));
            painter.hline(r.x_range(), r.center().y, (1., C::from_white_alpha(120)));
            painter.vline(r.center().x, r.y_range(), (1., C::from_white_alpha(120)));
            let pos = r.center() + r.size() * vec2(self.hue as f32 / 360., -self.sat as f32 / 200.);
            painter.circle_stroke(pos, 5., (3., C::BLACK));
            painter.circle_stroke(pos, 5., (1.5, C::WHITE));
        }
        response.on_hover_text(
            "Drag horizontally for hue and vertically for saturation. Double-click to reset both.",
        );
        slider(ui, "Hue °", &mut self.hue, -180..=180, 0);
        slider(ui, "Saturation", &mut self.sat, -100..=100, 0);
        slider(ui, "Brightness", &mut self.light, -100..=100, 0);
        slider(ui, "Range °", &mut self.range, 1..=180, 32);
        slider(ui, "Variance", &mut self.variance, 1..=100, 65);
    }
}
pub(super) const LIMIT: usize = 8;
pub(super) fn pick(a: &mut Advanced, s: &mut Controls, color: [f32; 3]) {
    if s.replace_sample
        && let Some(p) = a
            .point_color
            .iter_mut()
            .chain(&mut a.point_samples)
            .nth(s.sample)
    {
        p.resample(color);
    } else if a.point_color.is_none() {
        a.point_color = Some(PointColor::from_rgb(color));
        s.sample = 0;
    } else if a.point_samples.len() + 1 < LIMIT {
        a.point_samples.push(PointColor::from_rgb(color));
        s.sample = a.point_samples.len();
    }
    s.replace_sample = false;
}
fn remove(a: &mut Advanced, s: &mut Controls) {
    if s.sample == 0 {
        a.point_color = if a.point_samples.is_empty() {
            None
        } else {
            Some(a.point_samples.remove(0))
        };
    } else {
        a.point_samples.remove(s.sample - 1);
    }
    s.sample = s.sample.min(a.point_samples.len());
    s.drawing = a.point_color.is_none();
    s.replace_sample = false;
    s.target_start = None;
    if s.drawing {
        s.show_range = false;
    }
}
pub(super) fn ui(ui: &mut Ui, s: &mut Controls, a: &mut Advanced) {
    s.sample = s.sample.min(a.point_samples.len());
    let count = a.point_samples.len() + usize::from(a.point_color.is_some());
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                count < LIMIT,
                egui::Button::new("+ Sample").selected(s.drawing && !s.replace_sample),
            )
            .on_hover_text("Pick up to eight colors on the photo")
            .clicked()
        {
            s.drawing = !s.drawing || s.replace_sample;
            s.replace_sample = false;
        }
        if count > 0
            && ui
                .selectable_label(s.drawing && s.replace_sample, "Resample")
                .on_hover_text("Replace the selected color and keep its adjustments")
                .clicked()
        {
            s.drawing = !s.drawing || !s.replace_sample;
            s.replace_sample = s.drawing;
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        for (i, p) in a.point_color.iter().chain(&a.point_samples).enumerate() {
            let [r, g, b] = p.rgb;
            let response = ui.add(
                egui::Button::new("")
                    .min_size(vec2(25., 25.))
                    .fill(C::from_rgb(r, g, b)),
            );
            if i == s.sample {
                ui.painter().line_segment(
                    [response.rect.left_bottom(), response.rect.right_bottom()],
                    (3., crate::fg()),
                );
            }
            if response
                .on_hover_text(format!("Sample {}   RGB {r} {g} {b}", i + 1))
                .clicked()
            {
                s.sample = i;
                s.drawing = false;
                s.replace_sample = false;
            }
        }
    });
    if let Some(point) = a
        .point_color
        .iter_mut()
        .chain(&mut a.point_samples)
        .nth(s.sample)
    {
        point.draw(ui, s.sample);
        ui.checkbox(&mut s.show_range, "Visualize Range")
            .on_hover_text(
                "Outside colors turn gray. Hold Alt/Option over the panel for a temporary preview.",
            );
        let alt = ui.input(|i| i.modifiers.alt) && ui.ui_contains_pointer();
        if alt {
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("mixer-range"), s.sample as u8));
        }
        if s.show_range {
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("point-range"), s.sample as u8));
        }
        let clear = ui
            .horizontal_wrapped(|ui| {
                if ui.button("Reset").clicked() {
                    *point = PointColor::from_rgb(point.original());
                }
                ui.button("Remove sample").clicked()
            })
            .inner;
        if clear {
            remove(a, s);
        }
    } else {
        ui.small("Click a color in the photo.");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample_limits_and_preserves_unrelated_colours() {
        let mut p = PointColor::from_rgb([1., 0., 0.]);
        p.set_xy(vec2(0.75, 0.75));
        assert_eq!((p.hue, p.sat), (90, -50));
        assert!(p.valid());
        let near = rgb(359., 1., 0.5);
        assert!(p.apply(near, p.center())[1] > 0.5);
        for c in [[0., 1., 0.], [0.2; 3]] {
            assert_eq!(p.apply(c, p.center()), c);
        }
        p.set_xy(vec2(2., -3.));
        assert_eq!((p.hue, p.sat), (180, 100));
    }
    #[test]
    fn resampling_keeps_the_adjustment_and_range() {
        let mut p = PointColor::from_rgb([1., 0., 0.]);
        p.set_xy(vec2(0.6, 0.25));
        p.range = 17;
        p.light = 23;
        p.resample([0., 1., 0.]);
        assert_eq!(p.rgb, [0, 255, 0]);
        assert_eq!((p.hue, p.sat, p.range, p.light), (36, 50, 17, 23));
    }
    #[test]
    fn capacity_and_hsl_preview() {
        let mut a = Advanced::default();
        let mut s = Controls::default();
        for _ in 0..LIMIT + 1 {
            pick(&mut a, &mut s, [1., 0., 0.]);
        }
        assert_eq!(a.point_samples.len() + 1, LIMIT);
        assert!(super::super::valid(&a));
        s.replace_sample = true;
        pick(&mut a, &mut s, [0., 1., 0.]);
        assert_eq!(a.point_samples.last().unwrap().rgb, [0, 255, 0]);
        let mut preview = Recipe::default();
        preview.advanced.visualize = Some(8);
        let mut img = Linear::from_fn(2, 1, |x, _| {
            image::Rgb(if x == 0 { [65535, 0, 0] } else { [0, 0, 65535] })
        });
        apply(&mut img, preview, 1., [0, 0, 2, 1], [2, 1], [2, 1]);
        assert_eq!(img[(0, 0)][0], 65535);
        assert_eq!(img[(1, 0)][0], img[(1, 0)][2]);
    }
    #[test]
    fn multiple_samples_and_range_are_independent() {
        let mut a = Advanced::default();
        let mut s = Controls::default();
        pick(&mut a, &mut s, [1., 0., 0.]);
        pick(&mut a, &mut s, [0., 0., 1.]);
        a.point_samples[0].hue = 120;
        let saved = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<Advanced>(&saved).unwrap(), a);
        assert_eq!(Compact::from(a.clone()).expand(), a);
        let mut img = Linear::from_fn(2, 1, |x, _| {
            image::Rgb(if x == 0 { [65535, 0, 0] } else { [0, 0, 65535] })
        });
        let mut clean = img.clone();
        apply(
            &mut clean,
            Recipe {
                advanced: a.clone(),
                ..Default::default()
            },
            1.,
            [0, 0, 2, 1],
            [2, 1],
            [2, 1],
        );
        assert_eq!(clean[(1, 0)][0], 65535);
        a.visualize = Some(0);
        assert_eq!(serde_json::to_string(&a).unwrap(), saved);
        apply(
            &mut img,
            Recipe {
                advanced: a.clone(),
                ..Default::default()
            },
            1.,
            [0, 0, 2, 1],
            [2, 1],
            [2, 1],
        );
        assert_eq!(img[(0, 0)][0], 65535);
        assert_eq!(img[(1, 0)][0], img[(1, 0)][2]);
        s.sample = 0;
        remove(&mut a, &mut s);
        assert_eq!(a.point_color.unwrap().hue, 120);
        assert!(a.point_samples.is_empty());
    }
    #[test]
    fn sampled_adjustment_is_transferred_with_mixer() {
        let mut p = PointColor::from_rgb([0., 0., 1.]);
        p.hue = 120;
        let mut a = Advanced {
            point_color: Some(p),
            ..Default::default()
        };
        let mut target = Advanced::default();
        let mut flags = [false; 13];
        target.transfer(&a, flags);
        assert!(neutral(&target));
        flags[5] = true;
        target.transfer(&a, flags);
        assert_eq!(a, target);
        assert_eq!(Compact::from(a.clone()).expand(), a);
        let mut pixels = Linear::from_pixel(1, 1, image::Rgb([0, 0, 65535]));
        let r = Recipe {
            advanced: target,
            ..Default::default()
        };
        apply(&mut pixels, r, 1., [0, 0, 1, 1], [1, 1], [1, 1]);
        assert_eq!(pixels[(0, 0)].0, [65535, 0, 0]);
        reset(&mut a, 1);
        assert!(neutral(&a));
    }
}
