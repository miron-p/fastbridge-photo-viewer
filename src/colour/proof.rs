//! Preview only. Keep browser caches, sample values and export pixels unproofed.
use super::*;
use crate::egui;
use moxcms::{RenderingIntent, Transform8BitExecutor, TransformOptions};
use std::sync::Arc;
#[derive(Clone)]
struct Profile {
    fingerprint: u64,
    send: Arc<Transform8BitExecutor>,
    back: Arc<Transform8BitExecutor>,
    channels: usize,
    paper: [f32; 3],
}
impl Profile {
    fn new(profile: &ColorProfile, intent: RenderingIntent) -> Result<Self> {
        let (layout, channels) = match profile.color_space {
            DataColorSpace::Rgb => (Layout::Rgb, 3),
            DataColorSpace::Cmyk => (Layout::Rgba, 4),
            _ => return Err("Use an RGB or CMYK printer profile.".into()),
        };
        let options = TransformOptions {
            rendering_intent: intent,
            ..Default::default()
        };
        let rgb = ColorProfile::new_srgb();
        let send = rgb
            .create_transform_8bit(Layout::Rgb, profile, layout, options)
            .map_err(err)?;
        let back = profile
            .create_transform_8bit(
                layout,
                &rgb,
                Layout::Rgb,
                TransformOptions {
                    rendering_intent: RenderingIntent::RelativeColorimetric,
                    ..options
                },
            )
            .map_err(err)?;
        let paper = profile
            .media_white_point
            .map(|w| {
                let (x, y, z) = (w.x as f32, w.y as f32, w.z as f32);
                // D50-relative XYZ to linear sRGB.
                [
                    3.133856 * x - 1.616867 * y - 0.490615 * z,
                    -0.978768 * x + 1.916142 * y + 0.033454 * z,
                    0.071945 * x - 0.228991 * y + 1.405243 * z,
                ]
                .map(|v| v.clamp(0., 1.))
            })
            .unwrap_or([1.; 3]);
        Ok(Self {
            fingerprint: 0,
            send,
            back,
            channels,
            paper,
        })
    }
    fn read(path: &std::path::Path, intent: RenderingIntent) -> Result<Self> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(err)?
            .take(16_777_217)
            .read_to_end(&mut bytes)
            .map_err(err)?;
        if bytes.len() > 16_777_216 {
            return Err("ICC exceeds 16 MiB.".into());
        }
        let mut profile = Self::new(&ColorProfile::new_from_slice(&bytes).map_err(err)?, intent)?;
        profile.fingerprint = bytes.iter().fold(0xcbf29ce484222325u64, |v, b| {
            (v ^ *b as u64).wrapping_mul(0x100000001b3)
        });
        Ok(profile)
    }
    fn render(
        &self,
        img: &egui::ColorImage,
        paper: bool,
        warning: bool,
    ) -> Result<egui::ColorImage> {
        let mut target = img.clone();
        let mut rgb = [0u8; 3072];
        let mut device = [0u8; 4096];
        let scale = if paper {
            self.paper.map(|v| v.powf(1. / 2.2))
        } else {
            [1.; 3]
        };
        for block in target.pixels.chunks_mut(1024) {
            let rgb = &mut rgb[..block.len() * 3];
            let out = &mut device[..block.len() * self.channels];
            for (p, triple) in block.iter().zip(rgb.as_chunks_mut::<3>().0) {
                triple.copy_from_slice(&p.to_array()[..3]);
            }
            self.send.transform(rgb, out).map_err(err)?;
            self.back.transform(out, rgb).map_err(err)?;
            for (p, triple) in block.iter_mut().zip(rgb.as_chunks::<3>().0) {
                if warning
                    && p.to_array()
                        .iter()
                        .zip(triple)
                        .any(|(&a, &b)| a.abs_diff(b) > 10)
                {
                    *p = egui::Color32::from_rgb(255, 0, 220);
                } else {
                    let channel = |i: usize| (triple[i] as f32 * scale[i]).round() as u8;
                    *p = egui::Color32::from_rgb(channel(0), channel(1), channel(2));
                }
            }
        }
        Ok(target)
    }
}
#[derive(Clone, Default)]
pub(crate) struct Proof {
    profile: Option<Profile>,
    path: std::path::PathBuf,
    intent: usize,
    warning: bool,
    enabled: bool,
    paper: bool,
    message: String,
}
const INTENTS: [(&str, RenderingIntent); 3] = [
    (
        "Relative colorimetric",
        RenderingIntent::RelativeColorimetric,
    ),
    ("Perceptual", RenderingIntent::Perceptual),
    ("Saturation", RenderingIntent::Saturation),
];
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub(crate) struct Paper {
    pub name: String,
    pub(crate) fingerprint: u64,
    intent: usize,
    paper: bool,
    warning: bool,
}
impl Proof {
    pub(crate) fn paper(&self) -> Option<Paper> {
        if !self.enabled {
            return None;
        }
        Some(Paper {
            name: self.path.file_name()?.to_string_lossy().into_owned(),
            fingerprint: self.profile.as_ref()?.fingerprint,
            intent: self.intent,
            paper: self.paper,
            warning: self.warning,
        })
    }
    // Never open a path supplied in a portable file.
    pub(crate) fn restore(&mut self, p: &Paper) -> Result<()> {
        let intent = INTENTS
            .get(p.intent)
            .ok_or("Unsupported rendering intent")?
            .1;
        let profile = Profile::read(&self.path, intent)
            .map_err(|_| format!("Select {} in Proof first.", p.name))?;
        if profile.fingerprint != p.fingerprint {
            return Err(format!(
                "Printer profile differs. Select the original {}.",
                p.name
            ));
        }
        self.intent = p.intent;
        self.enabled = true;
        self.paper = p.paper;
        self.warning = p.warning;
        self.profile = Some(profile);
        Ok(())
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut dirty = false;
        ui.menu_button(if self.enabled { "Proof •" } else { "Proof" }, |ui| {
            dirty |= self.controls(ui);
        });
        dirty
    }
    pub(crate) fn nested_ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut dirty = false;
        egui::CollapsingHeader::new(if self.enabled { "Proof •" } else { "Proof" })
            .id_salt("nested-proof")
            .show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("nested-proof-controls")
                    .max_height(200.).show(ui, |ui| { dirty |= self.controls(ui); });
            });
        dirty
    }
    fn controls(&mut self, ui: &mut egui::Ui) -> bool {
        let mut dirty = false;
            if ui.button("Select printer ICC…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Printer ICC", &["icc", "icm"])
                    .pick_file()
            {
                match Profile::read(&path, INTENTS[self.intent].1) {
                    Ok(profile) => {
                        self.path = path;
                        self.profile = Some(profile);
                        self.enabled = true;
                        self.message.clear();
                        dirty = true;
                    }
                    Err(e) => self.message = e,
                }
            }
            if self.profile.is_some() {
                ui.label(self.path.file_name().unwrap_or_default().to_string_lossy());
                ui.separator();
                ui.label("Rendering intent");
                for (idx, (label, intent)) in INTENTS.into_iter().enumerate() {
                    if ui.radio(self.intent == idx, label).clicked() && idx != self.intent {
                        match Profile::read(&self.path, intent) {
                            Ok(profile) => {
                                self.profile = Some(profile);
                                self.intent = idx;
                                self.message.clear();
                                dirty = true;
                            }
                            Err(e) => self.message = e,
                        }
                    }
                }
                ui.separator();
                dirty |= ui.checkbox(&mut self.enabled, "Soft proof").changed();
                dirty |= ui
                    .checkbox(&mut self.paper, "Estimate paper colour")
                    .changed();
                dirty |= ui.checkbox(&mut self.warning, "Gamut warning").changed();
                ui.small("Magenta marks an RGB round-trip shift over 10 levels. Preview only.");
            }
            if !self.message.is_empty() {
                ui.small(&self.message);
            }
        dirty
    }
    pub fn render(&mut self, img: &egui::ColorImage) -> Option<egui::ColorImage> {
        if !self.enabled {
            return None;
        }
        match self.profile.as_ref()?.render(img, self.paper, self.warning) {
            Ok(img) => Some(img),
            Err(e) => {
                self.message = e;
                self.enabled = false;
                None
            }
        }
    }
}
#[test]
fn srgb_roundtrip() {
    let src = egui::ColorImage {
        size: [2, 1],
        pixels: vec![egui::Color32::BLACK, egui::Color32::WHITE],
    };
    let op = Profile::new(&ColorProfile::new_srgb(), INTENTS[0].1).unwrap();
    let dst = op.render(&src, false, true).unwrap();
    assert_eq!(src.pixels, dst.pixels);
}

#[test]
#[ignore = "Run proof-reference.py with Ubuntu libgs-common profiles first"]
fn printer_reference() {
    let base = std::path::Path::new("target/icc/usr/share/color/icc/ghostscript");
    let bytes = std::fs::read(base.join("chart.rgb")).unwrap();
    let src = egui::ColorImage::from_rgb([bytes.len() / 3, 1], &bytes);
    let mut worst = 0f64;
    for name in ["a98", "default_cmyk"] {
        for (_, intent) in INTENTS {
            let op = Profile::read(&base.join(format!("{name}.icc")), intent).unwrap();
            let proof = op.render(&src, false, false).unwrap();
            let reference =
                std::fs::read(base.join(format!("{name}-{}.rgb", intent as u32))).unwrap();
            assert_eq!(reference.len(), proof.pixels.len() * 3);
            let mut deltas: Vec<_> = proof
                .pixels
                .iter()
                .flat_map(|p| [p.r(), p.g(), p.b()])
                .zip(reference)
                .map(|(a, b)| a.abs_diff(b))
                .collect();
            deltas.sort_unstable();
            let mae = deltas.iter().map(|&x| x as f64).sum::<f64>() / deltas.len() as f64;
            eprintln!(
                "PROOF {name} {intent:?} MAE {mae:.3}, p95 {}, max {}",
                deltas[deltas.len() * 95 / 100],
                deltas.last().unwrap()
            );
            worst = worst.max(mae);
        }
    }
    assert!(worst < 3.0);
    assert_eq!(
        src,
        egui::ColorImage::from_rgb([bytes.len() / 3, 1], &bytes)
    );
}
