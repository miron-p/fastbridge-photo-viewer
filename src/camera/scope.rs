//! A small, display-referred vectorscope. The source is the same unproofed
//! sRGB preview as the histogram, before warning overlays or screen transforms.
use super::*;
const N: usize = 97;
const LIMIT: usize = 8192;
const EXTENT: f32 = 1.24;
const COLORS: [(&str, [u8; 3]); 6] = [
    ("R", [255, 0, 0]),
    ("M", [255, 0, 255]),
    ("B", [0, 0, 255]),
    ("C", [0, 255, 255]),
    ("G", [0, 255, 0]),
    ("Y", [255, 255, 0]),
];

#[derive(Default, Copy, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum Mode {
    #[default]
    Histogram,
    Scope,
    Both,
}
// Rec. 709 luma coefficients on gamma-encoded samples. Positive Cr points up.
fn chroma([r, g, b]: [u8; 3]) -> Vec2 {
    let [r, g, b] = [r, g, b].map(|x| x as f32 / 255.);
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    vec2((b - y) / 0.9278, (y - r) / 0.7874)
}
fn bin(c: [u8; 3]) -> usize {
    let p = chroma(c) / EXTENT;
    let coord = |x: f32| ((x.clamp(-1., 1.) + 1.) * 0.5 * (N - 1) as f32).round() as usize;
    coord(p.y) * N + coord(p.x)
}
fn raster(total: usize, mut pixel: impl FnMut(usize) -> [u8; 3]) -> egui::ColorImage {
    let mut bins = vec![[0u32; 4]; N * N];
    let count = total.min(LIMIT);
    // One deterministic sample per interval. A small jitter avoids recurring
    // columns in evenly sized previews and keeps an unchanged image stable.
    for i in 0..count {
        let start = i * total / count;
        let width = (i + 1) * total / count - start;
        let rgb =
            pixel(start + (i as u32).wrapping_mul(2654435761).rotate_left(13) as usize % width);
        let b = &mut bins[bin(rgb)];
        b[0] += 1;
        for (sum, c) in b[1..].iter_mut().zip(rgb) {
            *sum += u32::from(c);
        }
    }
    let peak = bins.iter().map(|b| b[0]).max().unwrap_or(1).max(1);
    let scale = 1. / (peak as f32).ln_1p();
    let mut image = egui::ColorImage::new([N, N], C::TRANSPARENT);
    for (out, [n, r, g, b]) in image.pixels.iter_mut().zip(bins) {
        if n == 0 {
            continue;
        }
        let intensity = 0.45 + 0.55 * (n as f32).ln_1p() * scale;
        let channel = |sum: u32| ((100. + 155. * sum as f32 / (255. * n as f32)) * intensity) as u8;
        *out = C::from_rgb(channel(r), channel(g), channel(b));
    }
    image
}
pub(crate) fn texture(
    ctx: &egui::Context,
    display: &egui::ColorImage,
    clean: Option<&image::RgbaImage>,
) -> egui::TextureHandle {
    let pixels = source_plot(display, clean);
    ctx.load_texture("Develop vectorscope", pixels, egui::TextureOptions::NEAREST)
}
fn source_plot(display: &egui::ColorImage, clean: Option<&image::RgbaImage>) -> egui::ColorImage {
    if let Some(source) = clean {
        let bytes = source.as_raw();
        raster(bytes.len() / 4, |i| {
            [bytes[4 * i], bytes[4 * i + 1], bytes[4 * i + 2]]
        })
    } else {
        raster(display.pixels.len(), |i| {
            let p = display.pixels[i];
            [p.r(), p.g(), p.b()]
        })
    }
}
fn draw(ui: &mut Ui, r: Rect, plot: &egui::TextureHandle, skin: bool) {
    let p = ui.painter_at(r);
    p.rect_filled(r, 3., C::from_rgb(25, 27, 30));
    let center = r.center();
    let radius = (r.height().min(r.width()) * 0.5 - 11.).max(20.);
    let grid = C::from_gray(74);
    for k in [0.25, 0.5, 0.75] {
        p.circle_stroke(center, radius * k, (0.8, grid));
    }
    let axis = |v: Vec2| center + v * radius;
    for v in [Vec2::X, Vec2::Y] {
        p.line_segment([axis(-v), axis(v)], (0.75, grid));
    }
    // Trace a hue ring whose saturated primaries line up with the targets.
    for i in 0..6 {
        let a = COLORS[i].1;
        let b = COLORS[(i + 1) % 6].1;
        let mut from = axis(chroma(a).normalized());
        for j in 1..=12 {
            let [r, g, b] =
                std::array::from_fn(|k| ((a[k] as u16 * (12 - j) + b[k] as u16 * j) / 12) as u8);
            let to = axis(chroma([r, g, b]).normalized());
            p.line_segment([from, to], (1.7, C::from_rgb(r, g, b)));
            from = to;
        }
    }
    if skin {
        let toward = chroma([222, 158, 125]).normalized();
        p.line_segment([center, axis(toward)], (1.25, C::from_rgb(241, 186, 149)));
    }
    let size = 2. * radius * N as f32 / (N - 1) as f32;
    p.image(
        plot.id(),
        Rect::from_center_size(center, Vec2::splat(size)),
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        C::WHITE,
    );
    for (label, rgb) in COLORS {
        let point = chroma(rgb);
        let [red, green, blue] = rgb.map(|v| v.max(95));
        let color = C::from_rgb(red, green, blue);
        p.rect_stroke(
            Rect::from_center_size(axis(point / EXTENT), Vec2::splat(6.)),
            1.,
            (1., color),
            egui::StrokeKind::Inside,
        );
        p.text(
            center + point.normalized() * (radius + 7.),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(10.),
            color,
        );
    }
    p.text(
        r.left_bottom() + vec2(4., -3.),
        egui::Align2::LEFT_BOTTOM,
        "sRGB",
        egui::FontId::proportional(10.),
        C::LIGHT_GRAY,
    );
}
fn scope_height(available: f32, both: bool) -> f32 {
    (available - if both { 192. } else { 170. }).clamp(0., if both { 174. } else { 206. })
}
impl develop::Editor {
    pub(super) fn scope_menu(&mut self, ui: &mut Ui) {
        let menu = ui.menu_button("Scopes", |ui| {
            ui.set_width(290.);
            ui.set_max_height(385.);
            ui.spacing_mut().item_spacing.y = 3.;
            self.chart_controls(ui, true);
        });
        if menu.inner.is_none() {
            self.state.scope = None;
        }
        menu.response
            .on_hover_text("Histogram, clipping warnings and vectorscope");
    }

    pub(super) fn charts(&mut self, ui: &mut Ui) {
        self.chart_controls(ui, false);
    }

    fn chart_controls(&mut self, ui: &mut Ui, popup: bool) {
        let view = &mut self.state.view;
        if !view.histogram || ui.available_height() < 225. {
            self.state.scope = None;
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.spacing_mut().button_padding.x = 3.;
            let labels = [
                (Mode::Histogram, "Histogram"),
                (Mode::Scope, "Vectorscope"),
                (Mode::Both, "Both"),
            ];
            if popup {
                for (mode, label) in labels {
                    ui.selectable_value(&mut view.scope, mode, label);
                }
            } else {
                let title = labels.iter().find(|(m, _)| *m == view.scope).unwrap().1;
                egui::ComboBox::from_id_salt("scope mode")
                    .selected_text(title)
                    .width(138.)
                    .show_ui(ui, |ui| {
                        for (mode, label) in labels {
                            ui.selectable_value(&mut view.scope, mode, label);
                        }
                    })
                    .response
                    .on_hover_text("Histogram, vectorscope or both");
            }
            if view.scope != Mode::Histogram {
                ui.toggle_value(&mut view.skin, "Skin")
                    .on_hover_text("Fixed warm hue reference only. No subject analysis.");
            }
        });
        let mode = view.scope;
        let skin = view.skin;
        if mode != Mode::Scope {
            self.clipping_buttons(ui);
        }
        if mode == Mode::Histogram {
            self.state.scope = None;
            return;
        }
        let height = scope_height(ui.available_height(), mode == Mode::Both);
        if height < 82. {
            self.state.scope = None;
            ui.small("Expand the window to see the scope.");
            return;
        }
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        if !ui.is_rect_visible(r) {
            self.state.scope = None;
            return;
        }
        if self.state.scope.is_none() {
            self.state.scope = self.scope_texture(ui.ctx());
        }
        if let Some(texture) = &self.state.scope {
            draw(ui, r, texture, skin);
            response.on_hover_text("sRGB vectorscope · Centre is neutral. Angle shows hue, distance shows chroma. Boxes mark fully saturated RGB and CMY. Uses the edited preview before proofing, warnings and temporary panel bypass.");
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neutral_and_opposite_targets() {
        for n in 0..=255 {
            assert_eq!(bin([n; 3]), N * N / 2);
        }
        for (_, rgb) in COLORS {
            let point = chroma(rgb);
            assert!(point.length() < EXTENT && point.length() > 0.99);
            assert!((point + chroma(rgb.map(|v| 255 - v))).length() < 0.00001);
        }
        assert!(chroma([255, 0, 0]).y < 0. && chroma([0, 0, 255]).x > 0.);
    }
    #[test]
    fn sample_work_is_bounded_and_stable() {
        for total in [0, 1, 87, 8192, 9000, 4096 * 4096] {
            let mut visits = 0;
            let image = raster(total, |i| {
                visits += 1;
                assert!(i < total);
                [255, 0, 0]
            });
            assert_eq!(visits, total.min(LIMIT));
            if total > 0 {
                assert_ne!(image.pixels[bin([255, 0, 0])], C::TRANSPARENT);
            }
        }
    }
    #[test]
    fn clipping_warning_colors_never_replace_clean_pixels() {
        let warning = egui::ColorImage::new([1, 1], C::RED);
        let clean = image::RgbaImage::from_pixel(1, 1, image::Rgba([120, 120, 120, 255]));
        let neutral = source_plot(&warning, Some(&clean));
        assert_eq!(neutral.pixels[bin([255, 0, 0])], C::TRANSPARENT);
        assert_ne!(neutral.pixels[bin([120; 3])], C::TRANSPARENT);
        let regular = source_plot(&warning, None);
        assert_ne!(regular.pixels[bin([255, 0, 0])], C::TRANSPARENT);
    }
    #[test]
    fn short_panel_scope_menu_handles_clipping_and_mode_changes() {
        let ctx = egui::Context::default();
        let path = std::env::temp_dir().join(format!(
            "fb-scope-{}-{}.jpg",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        image::RgbImage::new(16, 16).save(&path).unwrap();
        let mut editor = develop::Editor::new(
            path.clone(),
            ctx.clone(),
            None,
            vec![],
            &Default::default(),
            &Default::default(),
        )
        .unwrap();
        editor.state.view.histogram = true;
        editor.state.view.scope = Mode::Histogram;
        editor.clipping = [false; 2];
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(760., 420.));
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.add_space(120.);
                        ui.horizontal(|ui| {
                            ui.add_space(595.);
                            editor.scope_menu(ui);
                        });
                    });
                },
            )
        };
        for target in ["Scopes", "left", "right", "Both"] {
            for _ in 0..4 {
                frame(vec![]);
            }
            let output = frame(vec![]);
            let mut hits = output.shapes.iter().filter_map(|s| {
                let r = match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == target => {
                        Rect::from_min_size(t.pos, t.galley.size())
                    }
                    egui::Shape::Rect(r)
                        if matches!(target, "left" | "right")
                            && r.rect.size() == vec2(22., 20.) =>
                    {
                        r.rect
                    }
                    _ => return None,
                };
                assert!(
                    screen.contains_rect(r) && s.clip_rect.contains(r.center()),
                    "{target} {r:?}"
                );
                Some(r.center())
            });
            // Each clipping triangle has both a fill and a stroke at the same position.
            let pos = if target == "right" {
                hits.next_back()
            } else {
                hits.next()
            }
            .unwrap_or_else(|| panic!("Missing {target}"));
            frame(vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                frame(vec![egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Default::default(),
                }]);
            }
        }
        std::fs::remove_file(path).unwrap();
        assert_eq!(editor.clipping, [true, true]);
        assert!(editor.state.view.scope == Mode::Both);
    }
    #[test]
    fn short_panels_keep_room_for_tools() {
        assert_eq!(scope_height(190., true), 0.);
        for available in [280., 430., 650.] {
            for both in [true, false] {
                assert!(available - scope_height(available, both) >= 170.);
            }
        }
    }
}
