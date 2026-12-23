use super::*;
pub(super) struct Brushes {
    tips: [[u8; 3]; 3],
    paint: usize,
}
impl Default for Brushes {
    fn default() -> Self {
        Self {
            tips: [[6, 50, 100], [2, 18, 70], [5, 30, 100]],
            paint: 0,
        }
    }
}
impl Brushes {
    pub(super) fn tip(&self, erase: bool) -> [u8; 3] {
        self.tips[if erase { 2 } else { self.paint }]
    }
}
pub(super) fn modes(ui: &mut Ui, s: &mut Controls) {
    for (i, name) in ["A", "B", "Erase"].into_iter().enumerate() {
        if ui
            .selectable_label(
                if s.erase {
                    i == 2
                } else {
                    s.brushes.paint == i
                },
                name,
            )
            .on_hover_text(["Brush A", "Brush B", "Erase strokes (hold Alt or Option)"][i])
            .clicked()
        {
            s.erase = i == 2;
            if !s.erase {
                s.brushes.paint = i;
            }
            s.drawing = true;
            s.overlay_hidden = false;
        }
    }
}
pub(super) fn sliders(ui: &mut Ui, s: &mut Controls) {
    let idx = if s.erase { 2 } else { s.brushes.paint };
    let [radius, feather, flow] = &mut s.brushes.tips[idx];
    slider(ui, "Size", radius, 1..=50, 6);
    slider(ui, "Feather", feather, 0..=100, 50);
    slider(ui, "Flow", flow, 0..=100, 100);
}
// Draw brush swatches with the same smooth falloff as the mask renderer.
pub(super) fn presets(ui: &mut Ui, s: &mut Controls) {
    ui.horizontal_wrapped(|ui| {
        for (title, r, f, flow) in [
            ("Fine", 2, 18, 100),
            ("Soft", 8, 92, 55),
            ("Hard", 5, 0, 100),
            ("Wash", 16, 75, 25),
        ] {
            let active = s.brushes.tip(s.erase) == [r, f, flow];
            let (rect, res) = ui.allocate_exact_size(vec2(48., 54.), egui::Sense::click());
            let style = ui.style().interact_selectable(&res, active);
            let ink = style.fg_stroke.color;
            let p = ui.painter();
            p.rect_filled(rect, 5., style.bg_fill);
            let center = rect.center_top() + vec2(0., 18.);
            let radius = 7. + (r as f32).sqrt() * 1.7;
            for i in (1..=16).rev() {
                let t = i as f32 / 16.;
                let a = smooth((1.05 - t) / (f as f32 * 0.01).max(0.01));
                p.circle_filled(
                    center,
                    radius * t,
                    ink.gamma_multiply(a * (flow as f32 * 0.004 + 0.12)),
                );
            }
            p.text(
                rect.center_bottom() - vec2(0., 4.),
                egui::Align2::CENTER_BOTTOM,
                title,
                egui::TextStyle::Small.resolve(ui.style()),
                ink,
            );
            if res
                .on_hover_text(format!("Radius {r}%   Feather {f}%   Flow {flow}%"))
                .clicked()
            {
                let idx = if s.erase { 2 } else { s.brushes.paint };
                s.brushes.tips[idx] = [r, f, flow];
                s.drawing = true;
                s.overlay_hidden = false;
            }
        }
    });
}
pub(super) fn tools(ui: &mut Ui, m: &mut Mask, s: &mut Controls) {
    ui.horizontal_wrapped(|ui| {
        ui.menu_button("Tips", |ui| {
            ui.set_min_width(220.);
            presets(ui, s);
            ui.separator();
            ui.checkbox(&mut s.pen_pressure, "Pen pressure")
                .on_hover_text("Control brush size with pen pressure");
            ui.checkbox(&mut s.loupe, "Contact loupe");
        });
        if ui
            .selectable_label(!m.select.connected && !s.edge_aware, "Free")
            .clicked()
        {
            m.select.connected = false;
            s.edge_aware = false;
        }
        if ui
            .selectable_label(!m.select.connected && s.edge_aware, "Sample")
            .on_hover_text("New strokes follow their starting color")
            .clicked()
        {
            m.select.connected = false;
            s.edge_aware = true;
        }
        if ui
            .selectable_label(m.select.connected, "Connected")
            .on_hover_text("Follow neighboring colors inside each stroke")
            .clicked()
        {
            m.select.connected = true;
            s.edge_aware = false;
        }
    });
}
pub(super) fn magnify(
    painter: &egui::Painter,
    src: &Linear,
    at: Vec2,
    pos: egui::Pos2,
    area: Rect,
) {
    let c = area.clamp(
        pos + vec2(
            if pos.x + 150. > area.right() {
                -94.
            } else {
                94.
            },
            if pos.y - 146. < area.top() { 90. } else { -90. },
        ),
    );
    let dim = vec2(src.width() as f32, src.height() as f32);
    for y in -12..=12 {
        for x in -12..=12 {
            let d = vec2(x as f32, y as f32);
            if d.length_sq() > 144. {
                continue;
            }
            let [r, g, b] = source_color(src, at + d / dim).map(|v| (v * 255.) as u8);
            painter.rect_filled(
                Rect::from_center_size(c + d * 4., Vec2::splat(4.2)),
                0.,
                C::from_rgb(r, g, b),
            );
        }
    }
    painter.circle_stroke(c, 49., (3., C::BLACK));
    painter.circle_stroke(c, 50., (1., C::WHITE));
    painter.circle_stroke(c, 4., (2., C::BLACK));
    painter.circle_stroke(c, 5., (1., C::WHITE));
}

#[test]
fn brush_erase_does_not_change_active_paint_tip() {
    let mut tips = Brushes::default();
    tips.paint = 1;
    tips.tips[2] = [12, 100, 35];
    assert_eq!(tips.tip(true), [12, 100, 35]);
    assert_eq!(tips.tip(false), [2, 18, 70]);
    tips.paint = 0;
    assert_eq!(tips.tip(false), [6, 50, 100]);
}
