//! Estimate the camera's white point from metadata, independent of subject colour.
#[derive(Clone, Debug)]
pub(crate) struct Reading {
    pub kelvin: f32,
    pub method: &'static str,
    pub table: Option<Table>,
}

// Each point holds Kelvin and the two independent gain ratios, expressed
// in the same log units as the existing linear renderer. No exposure gain.
#[derive(Clone, Debug)]
pub(crate) struct Table {
    points: Vec<[f32; 3]>,
    pub fluorescent: Option<(f32, f32)>,
}
impl Table {
    fn read(wb: &[f32], rows: &[f32]) -> Option<Self> {
        let shot = ratio(wb)?;
        let green = |r: f32, g: f32, b: f32| 0.5 * ((r / g).log2() + (b / g).log2());
        let cast = green(wb[0], wb[1], wb[2]);
        let mut points = Vec::new();
        for &[k, r, g, b] in rows.as_chunks::<4>().0 {
            if !(2000.0..=25000.).contains(&k) {
                continue;
            }
            let temp = 75. * (ratio(&[r, g, b])? - shot);
            let tint = 90. * (green(r, g, b) - cast);
            if !tint.is_finite() || tint.abs() > 100. {
                return None;
            }
            points.push([k, temp, tint]);
        }
        // LibRaw's Olympus Oly_wb_list2 mixes three fluorescent presets
        // into the continuous temperature sequence. Retain the measured
        // white-fluorescent setting only for the explicit preset.
        let olympus = points.iter().map(|p| p[0]).eq([
            3000., 3300., 3600., 3900., 4000., 4300., 4500., 4800., 5300., 6000., 6600., 7500.,
        ]);
        let fluorescent = if olympus {
            let [_, temp, tint] = points[4];
            points.retain(|p| ![4000., 4500., 6600.].contains(&p[0]));
            (temp.abs() <= 100.).then_some((temp, tint))
        } else {
            None
        };
        points.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
        points.dedup();
        if points.len() < 2
            || points
                .windows(2)
                .any(|p| p[0][0] >= p[1][0] || p[0][1] + 0.001 >= p[1][1])
        {
            return None;
        }
        let t = Self {
            points,
            fluorescent,
        };
        t.kelvin(0.)?;
        Some(t)
    }
    pub fn kelvin(&self, temp: f32) -> Option<f32> {
        self.points.windows(2).find_map(|pair| {
            let [[k0, a, _], [k1, b, _]] = [pair[0], pair[1]];
            if !(a..=b).contains(&temp) {
                return None;
            }
            let f = (temp - a) / (b - a);
            Some(1. / ((1. - f) / k0 + f / k1))
        })
    }
    pub fn range(&self) -> Option<(f32, f32)> {
        let low = self.kelvin(self.points.first()?[1].max(-100.))?;
        let high = self.kelvin(self.points.last()?[1].min(100.))?;
        Some((low.ceil(), high.floor()))
    }
    pub fn adjustment(&self, k: f32) -> Option<(f32, f32)> {
        self.points.windows(2).find_map(|pair| {
            let [[k0, a, c], [k1, b, d]] = [pair[0], pair[1]];
            if !(k0..=k1).contains(&k) {
                return None;
            }
            let f = (1. / k - 1. / k0) / (1. / k1 - 1. / k0);
            let t = a + f * (b - a);
            (t.abs() <= 100.).then_some((t, c + f * (d - c)))
        })
    }
}

fn ratio(rgb: &[f32]) -> Option<f32> {
    if rgb.iter().any(|&v| !v.is_finite() || v <= 0.) {
        return None;
    }
    let v = (rgb[0] / rgb[2]).log2();
    (v.is_finite() && v.abs() < 5.).then_some(v)
}
pub(super) fn estimate(values: &[f32; 15 + 64 * 4]) -> Option<Reading> {
    let wb = &values[..3];
    ratio(wb)?;
    if let Some(table) = Table::read(wb, &values[15..]) {
        return Some(Reading {
            kelvin: table.kelvin(0.)?,
            method: "camera WB table",
            table: Some(table),
        });
    }
    // A neutral reflector under the as-shot light, processed with LibRaw's
    // original daylight gains instead, gives a camera-space illuminant.
    let daylight = &values[3..6];
    ratio(daylight)?;
    let camera: [f32; 3] = std::array::from_fn(|i| daylight[i] / wb[i]);
    let [r, g, b] = std::array::from_fn(|i| {
        (0..3)
            .map(|j| values[6 + i * 3 + j] * camera[j])
            .sum::<f32>()
    });
    let x = 0.4124564 * r + 0.3575761 * g + 0.1804375 * b;
    let y = 0.2126729 * r + 0.7151522 * g + 0.072175 * b;
    let z = 0.0193339 * r + 0.119192 * g + 0.9503041 * b;
    if [x, y, z].iter().any(|&v| !v.is_finite() || v <= 0.) {
        return None;
    }
    let (x, y) = (x / (x + y + z), y / (x + y + z));
    // McCamy approximation near the daylight / blackbody locus. Reject
    // implausible chromaticities rather than displaying a clamped endpoint.
    if !(0.26..=0.53).contains(&x) || !(0.26..=0.47).contains(&y) {
        return None;
    }
    let n = (x - 0.3320) / (y - 0.1858);
    let k = ((-449. * n + 3525.) * n - 6823.3) * n + 5520.33;
    (2000.0..=10500.).contains(&k).then_some(Reading {
        kelvin: k,
        method: "as-shot gains + daylight matrix",
        table: None,
    })
}
// A custom XMP tint is an absolute white point, whereas the editor gains
// are relative to the camera neutral that the decoder has already applied.
// The migration scan and Colour panel share this metadata-only lookup.
pub(crate) struct DngWhite {
    neutral: [f64; 3],
    warm: [f64; 9],
    daylight: [f64; 9],
}

fn rationals<const N: usize>(value: tiff::decoder::ifd::Value) -> Option<[f64; N]> {
    use tiff::decoder::ifd::Value;
    let Value::List(items) = value else {
        return None;
    };
    if items.len() != N {
        return None;
    }
    let mut out = [0.; N];
    for (dst, item) in out.iter_mut().zip(items) {
        *dst = match item {
            Value::Rational(n, d) if d != 0 => f64::from(n) / f64::from(d),
            Value::SRational(n, d) if d != 0 => f64::from(n) / f64::from(d),
            _ => return None,
        };
        if dst.abs() > 16. {
            return None;
        }
    }
    Some(out)
}

// Approximate the blackbody locus in CIE 1960 uv, where the normal
// direction represents a green/magenta displacement.
fn locus(k: f64) -> [f64; 2] {
    let t = 1000. / k;
    let x = if k <= 4000. {
        ((-0.2661239 * t - 0.2343580) * t + 0.8776956) * t + 0.179910
    } else {
        ((-3.0258469 * t + 2.1070379) * t + 0.2226347) * t + 0.240390
    };
    let y = if k <= 4000. {
        ((-0.9549476 * x - 1.37418593) * x + 2.09137015) * x - 0.16748867
    } else {
        ((3.081758 * x - 5.8733867) * x + 3.75112997) * x - 0.37001483
    };
    let d = -2. * x + 12. * y + 3.;
    [4. * x / d, 6. * y / d]
}
fn normal(k: f64) -> [f64; 2] {
    let [a, b] = locus(k - 10.);
    let [c, d] = locus(k + 10.);
    let len = (a - c).hypot(b - d);
    [(d - b) / len, (a - c) / len]
}
impl DngWhite {
    pub fn read(path: &std::path::Path) -> Option<Self> {
        use tiff::{decoder::Decoder, tags::Tag};
        if super::extension(path) != "dng" {
            return None;
        }
        let reader = std::io::BufReader::new(std::fs::File::open(path).ok()?);
        let mut limits = tiff::decoder::Limits::default();
        limits.ifd_value_size = 1 << 20;
        let mut d = Decoder::new(reader).ok()?.with_limits(limits);
        if d.get_tag_u32(Tag::Unknown(50778)).ok()? != 17
            || d.get_tag_u32(Tag::Unknown(50779)).ok()? != 21
        {
            return None;
        }
        // Avoid silently bypassing additional calibration transforms, a
        // rendered AsShotWhiteXY, or more than two calibration illuminants.
        for id in [50723, 50724, 50725, 50726, 50729, 52529] {
            if d.find_tag(Tag::Unknown(id)).ok()?.is_some() {
                return None;
            }
        }
        if let Some(balance) = d.find_tag(Tag::Unknown(50727)).ok()?
            && rationals::<3>(balance)? != [1.; 3]
        {
            return None;
        }
        let neutral = rationals::<3>(d.get_tag(Tag::Unknown(50728)).ok()?)?;
        if neutral.iter().any(|&v| v <= 0.) {
            return None;
        }
        Some(Self {
            neutral,
            warm: rationals(d.get_tag(Tag::Unknown(50721)).ok()?)?,
            daylight: rationals(d.get_tag(Tag::Unknown(50722)).ok()?)?,
        })
    }
    fn matrix(&self, k: f64) -> [f64; 9] {
        let weight = ((1. / k - 1. / 6500.) / (1. / 2856. - 1. / 6500.)).clamp(0., 1.);
        std::array::from_fn(|i| weight * self.warm[i] + (1. - weight) * self.daylight[i])
    }
    pub fn anchor(&self) -> Option<(f64, f64)> {
        let mut k = 5000.;
        let [r, s, t] = self.neutral;
        for _ in 0..16 {
            // Solve ColorMatrix * XYZ = AsShotNeutral. The determinant
            // cancels on conversion to chromaticity.
            let [a, b, c, d, e, f, g, h, i] = self.matrix(k);
            let det = a * (e * i - f * h) + b * (f * g - d * i) + c * (d * h - e * g);
            if det.abs() < 1e-6 {
                return None;
            }
            let x = (e * i - f * h) * r + (c * h - b * i) * s + (b * f - c * e) * t;
            let y = (f * g - d * i) * r + (a * i - c * g) * s + (c * d - a * f) * t;
            let z = (d * h - e * g) * r + (b * g - a * h) * s + (a * e - b * d) * t;
            if [x, y, z].iter().any(|v| v * det <= 0.) {
                return None;
            }
            let total = x + 15. * y + 3. * z;
            let (u, v) = (4. * x / total, 6. * y / total);
            let distance = |kelvin| {
                let [p, q] = locus(kelvin);
                (p - u).powi(2) + (q - v).powi(2)
            };
            let (mut low, mut high) = (2400., 10200.);
            for _ in 0..28 {
                let step = (high - low) / 3.;
                if distance(low + step) < distance(high - step) {
                    high -= step
                } else {
                    low += step
                }
            }
            let prior = k;
            k = (low + high) * 0.5;
            if (k - prior).abs() < 0.5 {
                let [p, q] = locus(k);
                let [nx, ny] = normal(k);
                let tint = 3000. * ((u - p) * nx + (v - q) * ny);
                return ((2500.0..=10000.).contains(&k) && tint.abs() <= 80.).then_some((k, tint));
            }
        }
        None
    }
    pub fn target(&self, temperature: f32, tint: f32) -> Option<(f32, f32)> {
        // Undo the stored gains to recover the effective camera neutral.
        // Reject out-of-range solutions and poorly conditioned inversions.
        let warm = (f64::from(temperature) / 150.).exp2();
        let magenta = (f64::from(tint) / 180.).exp2();
        let [r, g, b] = self.neutral;
        let effective = Self {
            neutral: [r / (warm * magenta), g * magenta, b * warm / magenta],
            warm: self.warm,
            daylight: self.daylight,
        };
        let (k, t) = effective.anchor()?;
        let (k, t) = (k as f32, t as f32);
        let (a, b) = self.adjustment(k, t)?;
        ((a - temperature).abs() < 0.1 && (b - tint).abs() < 0.1).then_some((k, t))
    }
    pub fn adjustment(&self, k: f32, tint: f32) -> Option<(f32, f32)> {
        if !(2500.0..=10000.).contains(&k) || !(-80.0..=80.).contains(&tint) {
            return None;
        }
        let k = f64::from(k);
        let [u, v] = locus(k);
        let [nx, ny] = normal(k);
        let (u, v) = (
            u + nx * f64::from(tint) / 3000.,
            v + ny * f64::from(tint) / 3000.,
        );
        // XYZ up to a common scale. Project into this camera's channels.
        let xyz = [3. * u, 2. * v, 4. - u - 10. * v];
        let matrix = self.matrix(k);
        let [red, green, blue]: [f64; 3] = std::array::from_fn(|i| {
            self.neutral[i] / (0..3).map(|j| matrix[3 * i + j] * xyz[j]).sum::<f64>()
        });
        if [red, green, blue]
            .iter()
            .any(|&v| !v.is_finite() || v <= 0.)
        {
            return None;
        }
        // Solve for Grainstride's opposing red/blue and green/magenta
        // gains independently of the global exposure multiplier.
        let temp = 75. * (red / blue).log2();
        let tint = 90. * ((red * blue).sqrt() / green).log2();
        (temp.abs() <= 100. && tint.abs() <= 100.).then_some((temp as f32, tint as f32))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dng_calibration_rejects_bad_rationals_and_singular_matrices() {
        use tiff::decoder::ifd::Value;
        assert!(rationals::<1>(Value::List(vec![Value::Rational(1, 0)])).is_none());
        assert!(rationals::<3>(Value::List(vec![Value::Rational(1, 1)])).is_none());
        let invalid = DngWhite {
            neutral: [1.; 3],
            warm: [1.; 9],
            daylight: [1.; 9],
        };
        assert!(invalid.anchor().is_none());
        assert!(invalid.adjustment(f32::NAN, 1.).is_none());
    }
    #[test]
    fn daylight_metadata_and_missing_values() {
        let mut v = [0.; 15 + 64 * 4];
        assert!(estimate(&v).is_none());
        v[..6].copy_from_slice(&[2., 1., 1.5, 2., 1., 1.5]);
        for i in [6, 10, 14] {
            v[i] = 1.;
        }
        let result = estimate(&v).unwrap();
        assert!((result.kelvin - 6500.).abs() < 25.);
        v[0] = f32::NAN;
        assert!(estimate(&v).is_none());
    }
    #[test]
    fn table_interpolation_and_scale_invariance() {
        let mut v = [0.; 15 + 64 * 4];
        v[..3].copy_from_slice(&[8., 4., 8.]);
        v[15..23].copy_from_slice(&[6000., 2., 1., 1., 3000., 1., 1., 2.]);
        assert!((estimate(&v).unwrap().kelvin - 4000.).abs() < 1.);
        let table = estimate(&v).unwrap().table.unwrap();
        let (min, max) = table.range().unwrap();
        assert!((min - 3000.).abs() <= 1. && (max - 6000.).abs() <= 1.);
        let (low, _) = table.adjustment(3000.).unwrap();
        let (high, g) = table.adjustment(6000.).unwrap();
        assert!(low < 0. && high > 0.);
        assert!((table.adjustment(4000.).unwrap().0).abs() < 0.001);
        let warm = (high / 150.).exp2();
        let magenta = (g / 180.).exp2();
        // The 6000 K camera multipliers relative to as-shot should leave
        // R/G unchanged (2 → 2) and halve B/G (2 → 1).
        assert!((warm * magenta * magenta - 1.).abs() < 1e-5);
        assert!((magenta * magenta / warm - 0.5).abs() < 1e-5);
        for k in [3000., 3750., 4200., 5100., 6000.] {
            let (t, _) = table.adjustment(k).unwrap();
            assert!((table.kelvin(t).unwrap() - k).abs() < 0.01);
        }
        assert!(table.adjustment(2400.).is_none());
        assert!(table.adjustment(7100.).is_none());
        v[23..27].copy_from_slice(&[4000., 4., 1., 1.]);
        assert!(estimate(&v).is_none());
        v[23..27].copy_from_slice(&[6000., 3., 1., 1.]);
        assert!(estimate(&v).is_none());
        v[23..27].copy_from_slice(&[5000., 2., 0., 1.]);
        assert!(estimate(&v).is_none());
    }
    #[test]
    fn bundled_raw_metadata() {
        let mut count = 0;
        for file in [
            "Canon EOS 350D.CR2",
            "Nikon D40X.NEF",
            "Sony ILCE-7SM2.ARW",
            "Pentax K-7.DNG",
            "Olympus E-P3.ORF",
        ] {
            let path = std::path::Path::new("samples").join(file);
            let mut white = None;
            let source = super::super::editor_source(
                &path,
                &Default::default(),
                Default::default(),
                Some(&mut white),
            )
            .unwrap();
            drop(source);
            println!("WHITE {file} {white:?}");
            if let Some(reading) = white {
                assert!((2000.0..=25000.).contains(&reading.kelvin));
                if let Some(table) = &reading.table {
                    // Keep the measured as-shot anchor fixed. Predict each
                    // interior calibration from its two neighbours.
                    let mut sum = [0f32; 2];
                    let mut count = 0;
                    for triple in table.points.windows(3) {
                        let [k, measured, _] = triple[1];
                        let relative = (1e6 / reading.kelvin - 1e6 / k) * 0.36;
                        let adjacent = Table {
                            points: vec![triple[0], triple[2]],
                            fluorescent: None,
                        };
                        if let Some((predicted, _)) = adjacent.adjustment(k)
                            && relative.abs() <= 100.
                            && measured.abs() <= 100.
                        {
                            count += 1;
                            sum[0] += (measured - relative).abs() / 75.;
                            sum[1] += (measured - predicted).abs() / 75.;
                        }
                    }
                    if count > 0 {
                        let [old, new] = sum.map(|s| s / count as f32);
                        println!(
                            "CAMERA_CHECK {file} {count} interior points R/B stops MAE {old:.4} → {new:.4}"
                        );
                    }
                    if file == "Olympus E-P3.ORF"
                        && let Some((_, tint)) = table.fluorescent
                    {
                        assert!(tint > 12.);
                        for k in [4000., 4500., 6600.] {
                            assert!(table.adjustment(k).unwrap().1.abs() < 4.);
                        }
                    }
                    for &[k, t, g] in &table.points {
                        if let Some((a, b)) = table.adjustment(k) {
                            assert!((a - t).abs() < 0.001 && (b - g).abs() < 0.001);
                            assert!((table.kelvin(t).unwrap() - k).abs() < 0.01);
                        }
                    }
                    if let Some((t, g)) = table.adjustment(5500.) {
                        let relative = (1e6 / reading.kelvin - 1e6 / 5500.) * 0.36;
                        println!(
                            "CAMERA_TABLE {file} 5500K R/B gain {:.4} vs relative {:.4}, tint {g:.2}",
                            (t / 75.).exp2(),
                            (relative / 75.).exp2()
                        );
                    }
                }
                count += 1;
            }
        }
        assert!(
            count > 0,
            "No camera reported usable white balance metadata."
        );
    }
}
