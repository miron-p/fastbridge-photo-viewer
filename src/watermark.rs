use super::*;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Watermark {
    pub(super) enabled: bool,
    pub(super) picture: bool,
    path: PathBuf,
    text: String,
    width: u32,
    alpha: u32,
    position: u32,
    black: bool,
}
impl Default for Watermark {
    fn default() -> Self {
        Self {
            enabled: false,
            picture: false,
            path: PathBuf::new(),
            text: "© ".into(),
            width: 25,
            alpha: 70,
            position: 8,
            black: false,
        }
    }
}
pub(super) fn lettering(
    text: &str,
    width: u32,
    height: u32,
    black: bool,
) -> Result<image::RgbaImage> {
    let fonts = egui::FontDefinitions::default();
    let primary = &fonts.families[&egui::FontFamily::Proportional][0];
    let font = FontArc::try_from_vec(fonts.font_data[primary].font.to_vec()).map_err(err)?;
    let text = text.trim();
    if text.is_empty() {
        return Err("Enter watermark text".into());
    }
    let unit = font.as_scaled(PxScale::from(1.));
    let advance = text
        .chars()
        .map(|c| unit.h_advance(unit.glyph_id(c)))
        .sum::<f32>()
        .max(0.1);
    let scale = (width as f32 / advance).min(height as f32).max(1.);
    let scaled = font.as_scaled(PxScale::from(scale));
    let mut canvas = image::RgbaImage::new(
        ((scale * advance).ceil() as u32).clamp(1, width),
        scale.ceil() as u32,
    );
    let mut x = 0.;
    let color = if black { 0 } else { 255 };
    for c in text.chars() {
        let id = scaled.glyph_id(c);
        let glyph = id.with_scale_and_position(scale, ab_glyph::point(x, scaled.ascent()));
        if let Some(g) = font.outline_glyph(glyph) {
            let b = g.px_bounds();
            g.draw(|dx, dy, a| {
                let x = (b.min.x as i32 + dx as i32) as u32;
                let y = (b.min.y as i32 + dy as i32) as u32;
                if let Some(p) = canvas.get_pixel_mut_checked(x, y) {
                    *p = image::Rgba([color, color, color, (a * 255.) as u8]);
                }
            });
        }
        x += scaled.h_advance(id);
    }
    Ok(canvas)
}
impl Watermark {
    pub(super) fn ui(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.enabled, "Watermark exported images");
        if !self.enabled {
            return;
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.picture, false, "Text");
            ui.selectable_value(&mut self.picture, true, "Image");
        });
        if self.picture {
            if ui.button("Choose logo…").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("Logo", &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
            {
                self.path = p;
            }
            ui.label(self.path.display().to_string());
        } else {
            ui.add(egui::TextEdit::singleline(&mut self.text).char_limit(180));
            ui.checkbox(&mut self.black, "Black lettering");
        }
        ui.add(egui::Slider::new(&mut self.width, 1..=90).text("Width %"));
        ui.add(egui::Slider::new(&mut self.alpha, 1..=100).text("Opacity %"));
        for y in 0..3 {
            ui.horizontal(|ui| {
                for x in 0..3 {
                    ui.selectable_value(
                        &mut self.position,
                        y * 3 + x,
                        ["↖", "↑", "↗", "←", "•", "→", "↙", "↓", "↘"][(y * 3 + x) as usize],
                    );
                }
            });
        }
    }
    pub(super) fn apply(&self, img: &mut Linear) -> Result<()> {
        if !self.enabled {
            return Ok(());
        }
        let (w, h) = img.dimensions();
        let width = (w * self.width.clamp(1, 90) / 100).clamp(1, 4096);
        let height = (h * 9 / 10).clamp(1, 4096);
        let overlay = if self.picture {
            let mut reader = image::ImageReader::open(&self.path)
                .map_err(err)?
                .with_guessed_format()
                .map_err(err)?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(4096);
            limits.max_image_height = Some(4096);
            limits.max_alloc = Some(80 << 20);
            reader.limits(limits);
            reader
                .decode()
                .map_err(err)?
                .resize(width, height, image::imageops::FilterType::Triangle)
                .into_rgba8()
        } else {
            lettering(&self.text, width, height, self.black)?
        };
        let offset = |total: u32, part: u32, pos: u32| {
            let free = total.saturating_sub(part);
            let pad = (total / 40).min(free);
            match pos {
                0 => pad,
                1 => free / 2,
                _ => free - pad,
            }
        };
        let left = offset(w, overlay.width(), self.position % 3);
        let top = offset(h, overlay.height(), self.position / 3);
        for (x, y, p) in overlay.enumerate_pixels() {
            let a = p[3] as u32 * self.alpha.min(100);
            let q = img.get_pixel_mut(left + x, top + y);
            for k in 0..3 {
                q[k] = ((q[k] as u32 * (25500 - a) + p[k] as u32 * 257 * a + 12750) / 25500) as u16;
            }
        }
        Ok(())
    }
}
#[test]
fn overlay_pixels() {
    let mut image = Linear::new(600, 400);
    let mut mark = Watermark::default();
    mark.apply(&mut image).unwrap();
    assert!(image.as_raw().iter().all(|v| *v == 0));
    mark.enabled = true;
    mark.text = "Example".into();
    mark.apply(&mut image).unwrap();
    assert!(image.as_raw().iter().any(|v| *v > 0));
    assert_eq!(image[(0, 0)].0, [0; 3]);
}
