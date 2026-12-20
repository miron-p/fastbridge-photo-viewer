//! A monotone display transform shared by the GPU, export and CPU preview.
use super::{Recipe, transfer};
use std::borrow::Cow;

// Operate after the display transform so that saturated linear shadows do
// not abruptly clip individual channels. Keep in sync with adjust.wgsl.
pub(super) fn vibrance(rgb: [u16; 3], vib: f32) -> [u16; 3] {
    let c = rgb.map(|x| x as f32 / 65535.);
    let [r, g, b] = c;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let hi = r.max(g).max(b);
    let lo = r.min(g).min(b);
    let spread = hi - lo;
    let weight = (1. - spread) * (1. - spread);
    let scale = (1. + vib * weight).max(0.);
    c.map(|v| ((y + (v - y) * scale).clamp(0., 1.) * 65535.).round() as u16)
}

#[cfg(test)]
mod comparison;
impl Recipe {
    pub(crate) fn without_mapped_tone(mut self) -> Self {
        if self.soft_tone {
            self.exposure = 0.;
            self.contrast = 0.;
            self.highlights = 0.;
            self.shadows = 0.;
            self.whites = 0.;
            self.blacks = 0.;
        }
        self
    }
}
// Exposure moves interior tones in log-odds space. The end points remain
// stable, and the contrast pivot stays near middle gray. The other controls
// use broad, overlapping basis functions with independent toe and shoulder.
fn response(r: Recipe, x: f32, exposure: f32) -> f32 {
    let t = x / (x + (1. - x) * exposure);
    let b = 1. - t;
    let contrast = r.contrast * 0.022 * t * b * (t - 0.47);
    let low = if r.shadows > 0. {
        0.003 * t.sqrt() * b * b
    } else {
        0.011 * t * b.powi(5)
    };
    let black = if r.blacks > 0. {
        0.0075 * t * b * b * (1. - 0.65 * t)
    } else {
        0.0018 * b * b * (12. * t).min(1.)
    };
    let high = 0.00055 * t + 0.009 * t.powi(5) * b;
    let white = if r.whites > 0. {
        0.0034 * t * t * (1. - t.powi(6))
    } else {
        0.0025 * t * t * (1. - t.powi(5))
    };
    (t + contrast + r.shadows * low + r.blacks * black + r.highlights * high + r.whites * white)
        .clamp(0., 1.)
}
pub(crate) fn mapping(r: Recipe) -> (Recipe, Cow<'static, [u16]>) {
    let params = r.clone().without_mapped_tone();
    if params == r {
        return (params, Cow::Borrowed(transfer()));
    }
    let ev = (-1.18 * r.exposure).exp2();
    let mut last = 0;
    let table = transfer()
        .iter()
        .map(|&v| {
            let y = response(r.clone(), v as f32 / 65535., ev);
            last = last.max((y * 65535.).round() as u16);
            last
        })
        .collect();
    (params, Cow::Owned(table))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_response_is_unchanged_and_new_response_is_ordered() {
        let old: Recipe = serde_json::from_str(r#"{"contrast":50}"#).unwrap();
        assert!(!old.soft_tone);
        assert_eq!(mapping(old.clone()).0, old);
        assert_eq!(mapping(Recipe::default()).1.as_ref(), transfer());
        for ev in [-5., -1., 1., 5.] {
            let r = Recipe {
                exposure: ev,
                contrast: 75.,
                shadows: 90.,
                highlights: -95.,
                ..Default::default()
            };
            let (_, v) = mapping(r);
            assert!(v.windows(2).all(|p| p[0] <= p[1]));
            assert_eq!(v[0], 0);
        }
    }
    #[test]
    fn light_reference() {
        // Center samples from our neutral TIFF ramp exported through Bridge 2027.
        let reference = [
            (
                "exposure",
                1.,
                [
                    0, 30, 59, 83, 107, 131, 154, 172, 188, 202, 214, 226, 235, 244, 250, 255,
                ],
            ),
            (
                "exposure",
                -1.,
                [
                    0, 10, 19, 29, 40, 52, 64, 76, 88, 102, 117, 135, 156, 180, 209, 255,
                ],
            ),
            (
                "contrast",
                50.,
                [
                    0, 8, 22, 38, 56, 75, 96, 118, 141, 162, 182, 199, 216, 231, 244, 255,
                ],
            ),
            (
                "contrast",
                -50.,
                [
                    0, 26, 46, 63, 79, 94, 107, 120, 133, 145, 160, 176, 193, 211, 232, 255,
                ],
            ),
            (
                "shadows",
                50.,
                [
                    0, 35, 55, 71, 86, 101, 115, 130, 142, 157, 174, 190, 206, 223, 239, 255,
                ],
            ),
            (
                "shadows",
                -50.,
                [
                    0, 7, 21, 35, 53, 71, 90, 109, 130, 149, 166, 184, 202, 220, 238, 255,
                ],
            ),
            (
                "highlights",
                -50.,
                [
                    0, 16, 33, 49, 66, 82, 99, 115, 132, 147, 160, 175, 190, 205, 224, 250,
                ],
            ),
            (
                "highlights",
                50.,
                [
                    0, 17, 35, 52, 70, 88, 106, 123, 141, 160, 180, 199, 218, 235, 250, 255,
                ],
            ),
            (
                "whites",
                50.,
                [
                    0, 17, 35, 52, 71, 90, 109, 129, 148, 167, 186, 205, 223, 239, 253, 255,
                ],
            ),
            (
                "whites",
                -50.,
                [
                    0, 17, 34, 50, 67, 82, 98, 113, 128, 144, 160, 175, 191, 208, 228, 255,
                ],
            ),
            (
                "blacks",
                -50.,
                [
                    0, 0, 16, 35, 55, 74, 93, 111, 129, 148, 166, 184, 202, 220, 238, 255,
                ],
            ),
            (
                "blacks",
                50.,
                [
                    0, 22, 42, 61, 79, 96, 113, 130, 145, 160, 175, 191, 207, 223, 238, 255,
                ],
            ),
        ];
        let ramp = super::super::Linear::from_fn(16, 1, |x, _| {
            let t = x as f32 / 15.;
            let l = if t < 0.04045 {
                t / 12.92
            } else {
                ((t + 0.055) / 1.055).powf(2.4)
            };
            image::Rgb([(l * 65535.).round() as u16; 3])
        });
        let mut totals = [0.; 2];
        for (key, value, expected) in reference {
            let errors = [false, true].map(|soft| {
                let r = serde_json::from_value(serde_json::json!({(key):value,"soft_tone":soft}))
                    .unwrap();
                let out = super::super::render(&ramp, r, 16);
                out.pixels()
                    .zip(expected)
                    .map(|(p, y)| ((p[0] as f32 / 257.).round() - y as f32).abs())
                    .sum::<f32>()
                    / 16.
            });
            println!("chart {key} {value} {errors:?}");
            for k in 0..2 {
                totals[k] += errors[k];
            }
        }
        println!("mean {:?}", totals.map(|v| v / 12.));
        assert!(totals[1] < totals[0] * 0.55);
    }
    #[test]
    fn compare_local_exports() {
        let Some(dir) = std::env::var_os("GRAINSTRIDE_REFERENCE").map(std::path::PathBuf::from)
        else {
            return;
        };
        let src =
            crate::decode::linear(&dir.join("PhotoNeutral.NEF"), &Default::default()).unwrap();
        let base = super::super::render(&src, Recipe::default(), 1024);
        let jpg = |name: &str| {
            image::open(dir.join(format!("Photo{name}.jpg")))
                .unwrap()
                .resize_exact(
                    base.width(),
                    base.height(),
                    image::imageops::FilterType::Triangle,
                )
                .into_rgb8()
        };
        let neutral = jpg("Neutral");
        for (name, key, value) in [
            ("EvUp", "exposure", 1.),
            ("Contrast", "contrast", 50.),
            ("Highlights", "highlights", -50.),
            ("Shadows", "shadows", 50.),
        ] {
            let target = jpg(name);
            let errs = [false, true].map(|soft| {
                let r = serde_json::from_value(serde_json::json!({(key):value,"soft_tone":soft}))
                    .unwrap();
                let out = super::super::render(&src, r, 1024);
                let mut err = 0.;
                let mut count = 0;
                for y in (16..base.height() - 16).step_by(32) {
                    for x in (16..base.width() - 16).step_by(32) {
                        let mut d = 0.;
                        for j in y - 12..y + 12 {
                            for i in x - 12..x + 12 {
                                for (k, w) in [0.2126, 0.7152, 0.0722].into_iter().enumerate() {
                                    d += w
                                        * ((out[(i, j)][k] as f64 - base[(i, j)][k] as f64) / 257.
                                            - (target[(i, j)][k] as f64
                                                - neutral[(i, j)][k] as f64));
                                }
                            }
                        }
                        err += d.abs() / 576.;
                        count += 1;
                    }
                }
                err / count as f64
            });
            println!("NEF {name} {errs:?}");
        }
    }
}
