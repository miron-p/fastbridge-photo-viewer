use super::*;
// Keep camera-dependent interpretation out of the byte-level parser.
#[derive(Default, Debug, PartialEq)]
pub(super) struct Camera {
    fields: BTreeMap<String, f32>,
    mode: Option<String>,
    pub crop: Option<[f32; 4]>,
    pub temperature: Option<f32>,
    pub tint: Option<f32>,
    pub summary: Vec<String>,
}
impl Camera {
    pub(super) fn rotated(&self) -> bool {
        self.fields.get("CropAngle").is_some_and(|&a| a != 0.)
    }
    pub fn accept(&mut self, field: &str, value: &str) -> Result<()> {
        if field == "WhiteBalance" {
            if self.mode.replace(value.into()).is_some_and(|s| s != value) {
                return Err("Conflicting white balance".into());
            }
            return Ok(());
        }
        let v = if field == "HasCrop" {
            match value.to_ascii_lowercase().as_str() {
                "1" | "true" => 1.,
                "0" | "false" => 0.,
                _ => return Err("Invalid HasCrop".into()),
            }
        } else {
            value
                .parse::<f32>()
                .map_err(|_| format!("Invalid {field}"))?
        };
        if !v.is_finite()
            || self
                .fields
                .insert(field.into(), v)
                .is_some_and(|old| old != v)
        {
            return Err(format!("Invalid or conflicting {field}"));
        }
        Ok(())
    }
    pub fn resolve(&mut self, path: &Path, report: &mut BTreeSet<String>) {
        let get = |key: &str| self.fields.get(key).copied();
        let as_shot = self
            .mode
            .as_ref()
            .is_some_and(|s| s.eq_ignore_ascii_case("As Shot"));
        let target = get("Temperature").filter(|_| !as_shot);
        let tint = get("Tint").filter(|_| !as_shot);
        let crop = get("HasCrop").map_or_else(
            || self.fields.keys().any(|k| k.starts_with("Crop")),
            |v| v == 1.,
        );
        let dng_pair = target
            .zip(tint)
            .filter(|_| crate::decode::extension(path) == "dng");
        let header = if crop || (target.is_some() && dng_pair.is_none()) {
            crate::decode::migration_header(path)
        } else {
            None
        };
        if let Some((k, t)) = dng_pair {
            if let Some(white) = crate::decode::as_shot::DngWhite::read(path)
                && let Some((base, cast)) = white.anchor()
                && let Some((temperature, tint)) = white.adjustment(k, t)
            {
                self.temperature = Some(temperature);
                self.tint = Some(tint);
                self.summary.push(format!(
                    "Approximate DNG WB {base:.0} K / {cast:+.1} → {k:.0} K / {t:+.1}"
                ));
            } else {
                report.insert(format!("Temperature {k} K and Tint {t:+} without a supported DNG matrix or outside adjustment range"));
            }
        } else if let Some(k) = target {
            if let Some((_, Some(base))) = header
                && (2000.0..=25000.).contains(&k)
            {
                let rel = (1e6 / base - 1e6 / k) * 0.36;
                if rel.abs() <= 100. {
                    self.temperature = Some(rel);
                    self.summary
                        .push(format!("Estimated WB {base:.0} K → {k:.0} K"));
                } else {
                    report.insert(format!("Temperature {k} K outside adjustment range"));
                }
            } else {
                report.insert(format!("Temperature {k} K without usable camera reference"));
            }
        } else if !as_shot && let Some(s) = &self.mode {
            report.insert(format!(
                "White balance {}",
                s.chars().take(50).collect::<String>()
            ));
        }
        if let Some(t) = tint
            && dng_pair.is_none()
        {
            report.insert(format!(
                "Tint {t:+} without a calibrated DNG temperature pair"
            ));
        }
        if crop {
            let bounds = ["CropLeft", "CropTop", "CropRight", "CropBottom"].map(get);
            if get("CropAngle").unwrap_or(0.) != 0. || !matches!(header, Some((0, _))) {
                report.insert("Crop with rotation or unknown orientation".into());
            } else if let [Some(l), Some(t), Some(r), Some(b)] = bounds
                && l >= 0.
                && t >= 0.
                && r <= 1.
                && b <= 1.
                && r - l >= 0.01
                && b - t >= 0.01
            {
                self.crop = Some([l, t, 1. - r, 1. - b]);
                self.summary.push(format!(
                    "Approximate crop ({l:.3}, {t:.3}) to ({r:.3}, {b:.3})"
                ));
            } else {
                report.insert("Incomplete or out-of-range crop".into());
            }
        }
    }
}
#[test]
fn raw_header_and_camera_edits() {
    let mut anchors = 0;
    let mut landscape = 0;
    for file in crate::decode::files(Path::new("samples")).unwrap() {
        let (flip, k) = crate::decode::migration_header(&file).unwrap();
        let mut s=parse(&super::tests::packet("c:HasCrop='True' c:CropLeft='0.1' c:CropTop='0.2' c:CropRight='0.9' c:CropBottom='0.75' c:Temperature='5000' c:WhiteBalance='Custom'","")).unwrap();
        s.camera.resolve(&file, &mut s.report);
        let r = s.recipe().unwrap();
        if flip == 0 {
            assert!((r.crop[2] - 0.1).abs() < 0.0001 && r.crop[3] == 0.25);
            landscape += 1;
        } else {
            assert_eq!(r.crop, [0.; 4]);
        }
        if let Some(k) = k {
            assert!((r.temperature - (1e6 / k - 200.) * 0.36).abs() < 0.01);
            anchors += 1;
        }
    }
    assert!(anchors >= 3 && landscape > 0);
}
#[test]
fn as_shot_and_rotated_crops_are_protected() {
    let mut s = parse(&super::tests::packet(
        "c:WhiteBalance='As Shot' c:Temperature='3100' c:HasCrop='True' c:CropAngle='1.5'",
        "",
    ))
    .unwrap();
    s.camera
        .resolve(Path::new("samples/Canon EOS 350D.CR2"), &mut s.report);
    assert_eq!(s.recipe().unwrap(), Recipe::default());
    assert!(s.report.iter().any(|v| v.contains("rotation")));
}
#[test]
fn dng_white_balance_preserves_exposure_and_as_shot() {
    let path = Path::new("samples/Pentax K-7.DNG");
    let white = crate::decode::as_shot::DngWhite::read(path).unwrap();
    let (k, t) = white.anchor().unwrap();
    assert!((k - 2990.).abs() < 10. && (t - 30.6).abs() < 0.5);
    let delta = white.adjustment(k as f32, t as f32).unwrap();
    assert!(delta.0.abs() < 0.03 && delta.1.abs() < 0.03);
    let resolve = |fields: &str| {
        let mut s = parse(&super::tests::packet(fields, "")).unwrap();
        s.camera.resolve(path, &mut s.report);
        (s.recipe().unwrap(), s.report)
    };
    let (r, report) =
        resolve("c:WhiteBalance='Custom' c:Temperature='3200' c:Tint='+40' c:Exposure2012='-0.48'");
    assert!(report.is_empty() && r.temperature > 10. && r.tint > 2.);
    assert_eq!(r.exposure, -0.48);
    let (r, report) = resolve(
        "c:WhiteBalance='As Shot' c:Temperature='3200' c:Tint='+40' c:Exposure2012='-0.48'",
    );
    assert_eq!((r.temperature, r.tint, r.exposure), (0., 0., -0.48));
    assert!(report.is_empty());
    for fields in [
        "c:Tint='12'",
        "c:Temperature='6000' c:Tint='135'",
        "c:Temperature='1000' c:Tint='20'",
    ] {
        let (r, report) = resolve(fields);
        assert_eq!(r, Recipe::default());
        assert!(report.iter().any(|message| message.contains("Tint")));
    }
    let invalid = super::tests::packet("c:Tint='20'", "<c:Tint>30</c:Tint>");
    assert!(parse(&invalid).is_err());
    assert!(parse(&super::tests::packet("c:Tint='NaN'", "")).is_err());
}

#[test]
fn aerial_dng_white_points() {
    let Some(root) = std::env::var_os("GRAINSTRIDE_DNG_TEST") else {
        return;
    };
    for id in 1..=6 {
        let path = Path::new(&root).join(format!("DNG_{id:02}.DNG"));
        let white = crate::decode::as_shot::DngWhite::read(&path);
        let (expected, cast) = match id {
            4 => (5600., 5.),
            5 => (4850., 8.),
            _ => {
                assert!(white.is_none());
                continue;
            }
        };
        let white = white.unwrap();
        let (k, t) = white.anchor().unwrap();
        println!("DNG {id:02} matrix WB {k:.1} K {t:+.2}");
        assert!((k - expected).abs() < 25. && (t - cast).abs() < 1.);
        let (temperature, tint) = white.adjustment(expected as f32, cast as f32).unwrap();
        assert!(temperature.abs() < 1. && tint.abs() < 1.);
        assert!(white.adjustment(k as f32, t as f32 + 20.).unwrap().1 > 6.);
        assert!(white.adjustment(k as f32, t as f32 - 20.).unwrap().1 < -6.);
    }
}
