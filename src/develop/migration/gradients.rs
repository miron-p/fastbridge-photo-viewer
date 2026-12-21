use super::*;
use controls::Gradient;
use roxmltree::Node;
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const GROUP: &str = "MaskGroupBasedCorrections";
const LINEAR: &str = "GradientBasedCorrections";
const RADIAL: &str = "CircularGradientBasedCorrections";
const PAINT: &str = "PaintBasedCorrections";

#[derive(Default, Debug, PartialEq)]
pub(super) struct Layers {
    source: Option<String>,
    details: usize,
    pending: Vec<(String, Gradient, Option<f32>)>,
    pub ready: Vec<Gradient>,
}
pub(super) fn container(n: Node<'_, '_>) -> bool {
    matches!(n.tag_name().name(), GROUP | LINEAR | RADIAL | PAINT)
}
fn only<'a, 'b>(n: Node<'a, 'b>, ns: &str, key: &str) -> Option<Node<'a, 'b>> {
    let mut items = n.children().filter(Node::is_element);
    let first = items.next()?;
    (items.next().is_none() && first.has_tag_name((ns, key))).then_some(first)
}
fn flag(v: &str) -> Option<bool> {
    match v {
        "1" | "True" | "true" => Some(true),
        "0" | "False" | "false" => Some(false),
        _ => None,
    }
}
fn number(v: &str) -> Option<f32> {
    v.parse::<f32>().ok().filter(|v| v.is_finite())
}
fn short(value: &str) -> String {
    value
        .chars()
        .take(48)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
fn label(item: Node<'_, '_>, index: usize) -> String {
    let mut name = format!("Correction #{index:02}");
    let find = |field| {
        item.descendants()
            .find_map(|n| n.attribute((CRS, field)))
            .map(short)
    };
    if let Some(title) = find("CorrectionName") {
        name.push_str(&format!(" “{title}”"));
    }
    if let Some(title) = find("MaskName") {
        name.push_str(&format!(" / “{title}”"));
    }
    if let Some(kind) = item
        .descendants()
        .filter_map(|n| n.attribute((CRS, "What")))
        .find(|v| v.starts_with("Mask/"))
    {
        name.push_str(&format!(" ({})", short(kind)));
    }
    name
}
fn parse_layer(item: Node<'_, '_>, group: &str) -> Result<(Gradient, Option<f32>)> {
    if !item.has_tag_name((RDF, "li")) {
        return Err("invalid list entry".into());
    }
    let c = if let Some(desc) = only(item, RDF, "Description") {
        if item.attributes().any(|a| a.namespace() == Some(CRS)) {
            return Err("conflicting correction attributes".into());
        }
        desc
    } else {
        item
    };
    if c.attribute((CRS, "What")) != Some("Correction") {
        return Err("unknown correction type".into());
    }
    let mut exposure = 0;
    let mut saturation = 0;
    let mut light = [0; 5];
    for a in c.attributes().filter(|a| a.namespace() == Some(CRS)) {
        let v = a.value();
        let numeric = || number(v).ok_or_else(|| format!("invalid {}", short(a.name())));
        match a.name() {
            "What" | "CorrectionName" | "CorrectionSyncID" => (),
            "CorrectionActive" if flag(v) == Some(true) => (),
            "CorrectionActive" => return Err("inactive or invalid correction".into()),
            "CorrectionAmount" if numeric()? == 1. => (),
            "CorrectionAmount" => return Err("correction amount must be 100%".into()),
            "LocalCurveRefineSaturation" if numeric()? == 100. => (),
            "LocalExposure2012" if numeric()?.abs() <= 0.75 => {
                exposure = (numeric()? * 400.).round() as i16
            }
            "LocalExposure2012" => return Err("exposure exceeds ±3 EV".into()),
            key if key.starts_with("Local") => {
                let x = numeric()?;
                if x.abs() > 1. {
                    return Err(format!("{} exceeds slider range", short(key)));
                }
                let val = (x * 100.).round() as i8;
                match key {
                    "LocalSaturation" => saturation = val,
                    "LocalContrast2012" => light[0] = val,
                    "LocalHighlights2012" => light[1] = val,
                    "LocalShadows2012" => light[2] = val,
                    "LocalTemperature" => light[3] = val,
                    "LocalTint" => light[4] = val,
                    _ if x == 0. => (),
                    _ => return Err(format!("unsupported effect {}", short(key))),
                }
            }
            _ => return Err(format!("unsupported correction field {}", short(a.name()))),
        }
    }
    if exposure == 0 && saturation == 0 && light == [0; 5] {
        return Err("no effective adjustment".into());
    }
    let masks =
        only(c, CRS, "CorrectionMasks").ok_or("missing mask list or nested correction data")?;
    let component = only(
        only(masks, RDF, "Seq").ok_or("invalid mask list")?,
        RDF,
        "li",
    )
    .ok_or("combined or missing mask components")?;
    let m = if let Some(desc) = only(component, RDF, "Description") {
        if component.attributes().any(|a| a.namespace() == Some(CRS)) {
            return Err("conflicting mask attributes".into());
        }
        desc
    } else {
        component
    };
    if m.children().any(|n| n.is_element()) {
        return Err("nested or painted mask".into());
    }
    let attr = |k| m.attribute((CRS, k)).ok_or_else(|| format!("missing {k}"));
    let num = |k| number(attr(k)?).ok_or_else(|| format!("invalid {k}"));
    let radial = match attr("What")? {
        "Mask/Gradient" if group != RADIAL => false,
        "Mask/CircularGradient" if group != LINEAR => true,
        _ => return Err("unsupported mask type or mismatched correction list".into()),
    };
    if num("MaskValue")? != 1. {
        return Err("mask strength must be 100%".into());
    }
    let mut invert = false;
    for a in m.attributes().filter(|a| a.namespace() == Some(CRS)) {
        match a.name() {
            "What" | "MaskName" | "MaskSyncID" | "MaskValue" => (),
            "MaskActive" if flag(a.value()) == Some(true) => (),
            "MaskActive" => return Err("inactive or invalid mask".into()),
            "MaskBlendMode" if number(a.value()) == Some(0.) => (),
            "MaskBlendMode" => return Err("unsupported mask blend mode".into()),
            "MaskInverted" => invert = flag(a.value()).ok_or("invalid inversion")?,
            "FullX" | "FullY" | "ZeroX" | "ZeroY" if !radial => (),
            "Left" | "Right" | "Top" | "Bottom" | "Version" | "Feather" | "Flipped" | "Angle"
            | "Midpoint" | "Roundness"
                if radial => {}
            _ => return Err(format!("unsupported mask field {}", short(a.name()))),
        }
    }
    let coord = |key| {
        num(key).and_then(|v| {
            if (-8.0..=9.).contains(&v) {
                Ok(v)
            } else {
                Err(format!("{key} outside the supported gradient range"))
            }
        })
    };
    let (points, ratio, feather) = if radial {
        for (field, expected) in [
            ("Angle", 0.),
            ("Midpoint", 50.),
            ("Roundness", 0.),
            ("Version", 2.),
        ] {
            if num(field)? != expected {
                return Err(format!("unsupported radial {field}"));
            }
        }
        invert ^= !flag(attr("Flipped")?).ok_or("invalid radial direction")?;
        let (l, r, t, b) = (
            coord("Left")?,
            coord("Right")?,
            coord("Top")?,
            coord("Bottom")?,
        );
        if r - l < 0.002 || b - t < 0.002 {
            return Err("empty or reversed radial bounds".into());
        }
        let y = (t + b) * 0.5;
        let f = num("Feather")?;
        if !(0.0..=100.).contains(&f) {
            return Err("feather outside 0–100".into());
        }
        (
            [[(l + r) * 0.5, y], [r, y]],
            Some((b - t) / (r - l)),
            f.round() as u8,
        )
    } else {
        let full = [coord("FullX")?, coord("FullY")?];
        let zero = [coord("ZeroX")?, coord("ZeroY")?];
        if (full[0] - zero[0]).hypot(full[1] - zero[1]) < 0.001 {
            return Err("gradient endpoints coincide".into());
        }
        ([full, zero], None, 100)
    };
    Ok((
        Gradient {
            points,
            axis: None,
            invert,
            feather,
            exposure,
            saturation,
            light,
        },
        ratio,
    ))
}

fn aspect(path: &Path) -> Option<f32> {
    use exif::{In, Tag};
    let mut file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let ex = exif::Reader::new().read_from_container(&mut file).ok()?;
    let dim = |tag| {
        ex.get_field(tag, In::PRIMARY)?
            .value
            .get_uint(0)
            .filter(|v| *v > 0)
    };
    Some(dim(Tag::PixelYDimension)? as f32 / dim(Tag::PixelXDimension)? as f32)
}
impl Layers {
    pub fn read(&mut self, node: Node<'_, '_>, report: &mut BTreeSet<String>) {
        let key = node.tag_name().name();
        // Legacy paint lists have no transferable components. Reporting them
        // must never turn a brush into a gradient or displace a valid list.
        let mixed = key != PAINT && self.source.replace(key.into()).is_some();
        if mixed {
            for (name, _, _) in self.pending.drain(..) {
                report.insert(format!("{name} — repeated or mixed correction lists"));
            }
            report.insert("Repeated or mixed correction lists".into());
        }
        let Some(seq) = only(node, RDF, "Seq") else {
            report.insert(format!("{key} unsupported structure"));
            return;
        };
        let mut skipped = 0;
        for (index, item) in seq.children().filter(Node::is_element).enumerate() {
            let result = if key == PAINT {
                Err("legacy painted mask is unsupported".into())
            } else if mixed {
                Err("repeated or mixed correction lists".into())
            } else if self.pending.len() >= controls::MAX_GRADIENTS {
                Err(format!(
                    "limit of {} gradients reached",
                    controls::MAX_GRADIENTS
                ))
            } else {
                parse_layer(item, key)
            };
            match result {
                Ok((layer, ratio)) => self.pending.push((label(item, index + 1), layer, ratio)),
                Err(reason) => {
                    if self.details < 32 {
                        report.insert(format!("{key} · {} — {reason}", label(item, index + 1)));
                        self.details += 1;
                    } else {
                        skipped += 1;
                    }
                }
            }
        }
        if skipped > 0 {
            report.insert(format!(
                "{key} — {skipped} more skipped corrections beyond detail limit"
            ));
        }
    }
    pub fn resolve(
        &mut self,
        path: &Path,
        camera: &mut geometry::Camera,
        report: &mut BTreeSet<String>,
    ) {
        if self.pending.is_empty() {
            return;
        }
        if camera.rotated()
            || report
                .iter()
                .any(|s| s.starts_with("Perspective") || s.starts_with("Upright"))
            || !matches!(crate::decode::migration_header(path), Some((0, _)))
        {
            for (name, _, _) in self.pending.drain(..) {
                report.insert(format!(
                    "{name} — rotation, transform or unknown orientation"
                ));
            }
            return;
        }
        let frame = if self.pending.iter().any(|(_, _, r)| r.is_some()) {
            aspect(path)
        } else {
            None
        };
        self.finish(frame, &mut camera.summary, report);
    }
    fn finish(
        &mut self,
        frame: Option<f32>,
        summary: &mut Vec<String>,
        report: &mut BTreeSet<String>,
    ) {
        for (name, mut layer, ratio) in self.pending.drain(..) {
            let label = if let Some(raw) = ratio {
                let Some(axis) = frame
                    .map(|h_w| h_w * raw * 100.)
                    .filter(|r| (5.0..=200.).contains(r))
                else {
                    report.insert(format!(
                        "{name} — radial gradient missing dimensions or unsupported aspect"
                    ));
                    continue;
                };
                layer.axis = Some(axis.round() as u8);
                "radial"
            } else {
                "linear"
            };
            let [contrast, high, low, temp, tint] = layer.light;
            summary.push(format!("{name} — approximate {label} gradient, {:+.2} EV, saturation {:+}, contrast {contrast:+}, highlights {high:+}, shadows {low:+}, temperature {temp:+}, tint {tint:+}, inverted {}",layer.exposure as f32/100.,layer.saturation,layer.invert));
            self.ready.push(layer);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const R: &str = "c:What='Mask/CircularGradient' c:MaskValue='1' c:Top='0.25' c:Bottom='0.75' c:Left='0.25' c:Right='0.75' c:Feather='64' c:Flipped='true' c:Version='2' c:Angle='0' c:Roundness='0' c:Midpoint='50'";
    const L: &str = "c:What='Mask/Gradient' c:MaskValue='1' c:MaskBlendMode='0' c:FullX='0.2' c:FullY='0.1' c:ZeroX='0.2' c:ZeroY='0.9'";
    fn source(shape: &str) -> String {
        crate::develop::migration::tests::packet(
            "",
            &format!(
                "<c:MaskGroupBasedCorrections><rdf:Seq><rdf:li><rdf:Description c:What='Correction' c:CorrectionActive='true' c:CorrectionAmount='1' c:LocalExposure2012='0.25' c:LocalShadows2012='-0.1'><c:CorrectionMasks><rdf:Seq><rdf:li {shape}/></rdf:Seq></c:CorrectionMasks></rdf:Description></rdf:li></rdf:Seq></c:MaskGroupBasedCorrections>"
            ),
        )
    }
    fn resolve(xml: &str, frame: Option<f32>) -> Settings {
        let mut s = parse(xml).unwrap();
        s.gradients
            .finish(frame, &mut s.camera.summary, &mut s.report);
        s
    }
    #[test]
    fn signed_gradient_import_keeps_bounded_coordinates() {
        let s = resolve(&source(&L.replace("FullY='0.1'", "FullY='-0.125'")), None);
        assert_eq!(s.gradients.ready[0].points[0][1], -0.125);
        assert!(s.recipe().is_ok());
        let bad = resolve(&source(&L.replace("FullY='0.1'", "FullY='-99'")), None);
        assert!(bad.gradients.ready.is_empty());
    }
    #[test]
    fn local_gradients_never_overwrite_global_sliders() {
        let s = resolve(&source(L), None);
        assert!(s.report.is_empty() && s.camera.summary[0].contains("linear"));
        let m = &s.gradients.ready[0];
        assert_eq!(
            (m.exposure, m.light, m.points),
            (100, [0, 0, -10, 0, 0], [[0.2, 0.1], [0.2, 0.9]])
        );
        let r = s.recipe().unwrap();
        assert_eq!(r.exposure, 0.);
        assert_ne!(r.advanced, Recipe::default().advanced);
        let s = resolve(&source(R), Some(2. / 3.));
        let m = &s.gradients.ready[0];
        assert_eq!((m.invert, m.axis, m.feather), (false, Some(67), 64));
        assert!(s.recipe().is_ok());
        let s = resolve(&source(&R.replace("true", "false")), Some(1.));
        assert!(s.gradients.ready[0].invert);
    }
    #[test]
    fn individual_mask_names_reasons_and_limits() {
        let xml = source(L);
        let entry = xml
            .split_once("<rdf:Seq>")
            .unwrap()
            .1
            .rsplit_once("</rdf:Seq>")
            .unwrap()
            .0;
        let named = entry
            .replace(
                "c:What='Correction'",
                "c:What='Correction' c:CorrectionName='Distant sky'",
            )
            .replace("Mask/Gradient'", "Mask/Brush' c:MaskName='Clouds'");
        let inactive = entry.replace("Active='true'", "Active='false'");
        let effect = entry.replace("LocalShadows2012", "LocalTexture");
        let s = resolve(
            &xml.replace(entry, &format!("{named}{entry}{inactive}{effect}")),
            None,
        );
        assert_eq!(s.gradients.ready.len(), 1);
        assert!(s.camera.summary[0].contains("#02"));
        let omissions = s.report.iter().collect::<Vec<_>>();
        assert_eq!(omissions.len(), 3);
        assert!(
            [
                "#01",
                "Distant sky",
                "Mask/Brush",
                "Clouds",
                "unsupported mask type"
            ]
            .iter()
            .all(|term| omissions[0].contains(term))
        );
        assert!(omissions[1].contains("#03") && omissions[1].contains("inactive"));
        assert!(omissions[2].contains("#04") && omissions[2].contains("LocalTexture"));
        let many = resolve(&xml.replace(entry, &inactive.repeat(39)), None);
        assert_eq!(many.report.len(), 33);
        assert!(many.report.iter().any(|r| r.contains("7 more skipped")));
        let excess = resolve(&xml.replace(entry, &entry.repeat(7)), None);
        assert_eq!(excess.gradients.ready.len(), 6);
        let paint = resolve(&xml.replace(GROUP, PAINT), None);
        assert!(paint.gradients.ready.is_empty());
        assert!(
            paint
                .report
                .iter()
                .any(|r| r.contains("#01") && r.contains("legacy painted mask"))
        );
        assert!(
            excess
                .report
                .iter()
                .any(|r| r.contains("#07") && r.contains("limit of 6"))
        );
    }
    #[test]
    fn reject_ambiguous_malformed_or_unsupported_masks() {
        for xml in [
            source(&R.replace("Version='2'", "Version='1'")),
            source(&R.replace("Angle='0'", "Angle='15'")),
            source(&L.replace("0.9", "NaN")),
            source(&L.replace("0.9", "0.1")),
            source(&L.replace("Mode='0'", "Mode='2'")),
            source(L).replace("Active='true'", "Active='false'"),
            source(L).replace("0.25", "0.85"),
            source(L).replace("LocalShadows2012", "LocalTexture"),
            source(L).replace(
                "</rdf:Seq></c:CorrectionMasks>",
                "<rdf:li/></rdf:Seq></c:CorrectionMasks>",
            ),
            source(L).replace("xmlns:c=", "c:AlreadyApplied='True' xmlns:c="),
            source(R),
        ] {
            let s = resolve(&xml, None);
            assert!(!s.report.is_empty());
            assert_eq!(s.recipe().unwrap(), Recipe::default());
        }
    }
}
