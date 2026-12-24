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
pub(super) fn parse_layer(item: Node<'_, '_>, group: &str) -> Result<(Gradient, Option<f32>)> {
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
    let mut hidden = false;
    let mut amount = 100;
    let mut exposure = 0;
    let mut saturation = 0;
    let mut light = [0; 5];
    for a in c.attributes().filter(|a| a.namespace() == Some(CRS)) {
        let v = a.value();
        let numeric = || number(v).ok_or_else(|| format!("invalid {}", short(a.name())));
        match a.name() {
            "What" | "CorrectionName" | "CorrectionSyncID" => (),
            "CorrectionActive" => hidden = !flag(v).ok_or("invalid correction visibility")?,
            "CorrectionAmount" => {
                let value = numeric()?;
                if !(0.0..=1.0).contains(&value) { return Err("correction amount outside 0–100%".into()); }
                amount = (value * 100.).round() as u8;
            },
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
    let attr = |k| m.attribute((CRS, k)).ok_or_else(|| format!("missing {k}"));
    let num = |k| number(attr(k)?).ok_or_else(|| format!("invalid {k}"));
    let range_mask = attr("What")? == "Mask/RangeMask" && group == GROUP;
    let range_node = only(m, CRS, "CorrectionRangeMask");
    let range_description = range_node.and_then(|n| only(n, RDF, "Description")).or(range_node);
    let color_range = range_mask && range_description.and_then(|n| n.attribute((CRS, "Type"))) == Some("1");
    let luminance = range_mask && !color_range;
    let brush = if group == GROUP && attr("What")? == "Mask/Paint" {
        Some(super::brush_xml::parse(m).map_err(str::to_owned)?)
    } else if group == GROUP && attr("What")? == "Mask/Aggregate" {
        Some(super::brush_xml::aggregate(m).map_err(str::to_owned)?)
    } else { None };
    if !range_mask && brush.is_none() && m.children().any(|n| n.is_element()) { return Err("nested or painted mask".into()); }
    let radial = match attr("What")? {
        "Mask/RangeMask" if range_mask => false,
        "Mask/Paint" | "Mask/Aggregate" if brush.is_some() => false,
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
            "Radius" | "Flow" | "CenterWeight" if brush.is_some() => (),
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
    let mut band = None;
    let mut color = None;
    let (points, ratio, feather) = if color_range {
        let n = range_description.ok_or("missing color range")?;
        if n.attribute((CRS, "Version")) != Some("4") || n.attribute((CRS, "SampleType")) != Some("0") || n.attribute((CRS, "Invert")) != Some("false") { return Err("unsupported color range data".into()); }
        if n.attributes().filter(|a| a.namespace() == Some(CRS)).any(|a| !matches!(a.name(), "Version" | "Type" | "ColorAmount" | "Invert" | "SampleType" | "LuminanceDepthSampleInfo")) { return Err("unsupported color range field".into()); }
        let amount = n.attribute((CRS, "ColorAmount")).and_then(number).filter(|v| (0. ..=1.).contains(v)).ok_or("invalid color refine")?;
        let seq = only(only(n, CRS, "PointModels").ok_or("missing color sample")?, RDF, "Seq").ok_or("invalid color samples")?;
        let point = only(seq, RDF, "li").ok_or("multiple or missing color samples")?;
        let values = point.text().unwrap_or("").split_whitespace().map(number).collect::<Option<Vec<_>>>().ok_or("invalid color sample")?;
        if values.len() != 6 || values[5] != 0. || values[3..5].iter().any(|v| !(0. ..=1.).contains(v)) { return Err("unsupported color sample".into()) }
        color = Some(controls::ColorPoint { point: [values[3], values[4]], rgb: None, refine: (1. + 99. * amount).round() as u8 });
        ([[0.,0.],[1.,1.]], None, 100)
    } else if brush.is_some() {
        ([[0.,0.],[1.,1.]], None, 100)
    } else if luminance {
        let range = only(m, CRS, "CorrectionRangeMask").ok_or("missing range data")?;
        if range.children().any(|n| n.is_element()) || range.attribute((CRS, "Version")) != Some("4") || range.attribute((CRS, "Type")) != Some("2") || range.attribute((CRS, "SampleType")) != Some("0") || range.attribute((CRS, "Invert")) != Some("false") {
            return Err("unsupported luminance range data".into());
        }
        for a in range.attributes().filter(|a| a.namespace() == Some(CRS)) {
            if !matches!(a.name(), "Version" | "Type" | "SampleType" | "Invert" | "LumRange" | "LuminanceDepthSampleInfo") { return Err("unsupported luminance range field".into()); }
        }
        let values = range.attribute((CRS, "LumRange")).ok_or("missing luminance range")?.split_whitespace().map(number).collect::<Option<Vec<_>>>().ok_or("invalid luminance range")?;
        if values.len() != 4 || values.iter().any(|x| !(0. ..=1.).contains(x)) || values.windows(2).any(|p| p[0] > p[1]) { return Err("invalid luminance range".into()); }
        band = Some(std::array::from_fn(|i| (values[i] * 100.).round() as u8));
        ([[0.,0.],[1.,1.]], None, 100)
    } else if radial {
        for (field, expected) in [
            ("Midpoint", 50.),
            ("Roundness", 0.),
            ("Version", 2.),
        ] {
            if num(field)? != expected {
                return Err(format!("unsupported radial {field}"));
            }
        }
        let flipped = flag(attr("Flipped")?).ok_or("invalid radial direction")?;
        if m.attribute((CRS, "MaskInverted")).is_some() {
            if flipped == invert { return Err("inconsistent radial inversion flags".into()); }
        } else {
            invert = !flipped;
        }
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
    for (node, key, limit) in [(c, "CorrectionName", 4096), (c, "CorrectionSyncID", 256), (m, "MaskSyncID", 256)] {
        if node.attribute((CRS, key)).is_some_and(|v| v.len() > limit) {
            return Err(format!("{key} is too long"));
        }
    }
    Ok((
        Gradient {
            color,
            components: Vec::new(),
            component_ratio: None,
            brush,
            points,
            axis: None,
            radial_angle: if radial { num("Angle")? } else { 0. },
            luminance: band,
            invert,
            feather,
            hidden,
            amount,
            exposure,
            saturation,
            light,
            name: c.attribute((CRS, "CorrectionName")).map(str::to_owned),
            correction_id: c.attribute((CRS, "CorrectionSyncID")).map(str::to_owned),
            component_id: m.attribute((CRS, "MaskSyncID")).map(str::to_owned),
            baseline: Some(super::mask_export::fingerprint(item)),
        },
        ratio,
    ))
}

pub(super) fn aspect(path: &Path) -> Option<f32> {
    use exif::{In, Tag};
    let exif_aspect = || {
        let mut file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
        let ex = exif::Reader::new().read_from_container(&mut file).ok()?;
        let dim = |tag| ex.get_field(tag, In::PRIMARY)?.value.get_uint(0).filter(|v| *v > 0);
        Some(dim(Tag::PixelYDimension)? as f32 / dim(Tag::PixelXDimension)? as f32)
    };
    exif_aspect().or_else(|| crate::decode::migration_aspect(path))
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
                    "limit of {} masks reached",
                    controls::MAX_GRADIENTS
                ))
            } else {
                let multiple = item.descendants().find(|n| n.has_tag_name((CRS, "CorrectionMasks")))
                    .and_then(|n| n.children().find(|n| n.has_tag_name((RDF, "Seq"))))
                    .is_some_and(|n| n.children().filter(|n| n.is_element()).count() > 1);
                if multiple && key == GROUP { super::composite::parse(item) } else { parse_layer(item, key) }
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
        let frame = if self.pending.iter().any(|(_, g, r)| r.is_some() || g.components.iter().any(|(_, c)| c.component_ratio.is_some())) {
            aspect(path)
        } else {
            None
        };
        if self.pending.iter().any(|(_, g, _)| g.color.is_some()) {
            let preview = crate::decode::load(path, true).ok().map(|img| img.into_rgb8());
            self.pending.retain_mut(|(name, g, _)| {
                let Some(color) = &mut g.color else { return true; };
                let Some(img) = &preview else { report.insert(format!("{name} — color range preview unavailable")); return false; };
                if img.width() == 0 || img.height() == 0 { report.insert(format!("{name} — empty color preview")); return false; }
                let x = (color.point[0] * (img.width() - 1) as f32).round() as u32;
                let y = (color.point[1] * (img.height() - 1) as f32).round() as u32;
                // Average near neighbours without crossing high-contrast boundaries.
                let center = img.get_pixel(x, y).0;
                let mut sum = [0u32; 3];
                let mut count = 0u32;
                for sy in y.saturating_sub(1)..=y.saturating_add(1).min(img.height()-1) {
                    for sx in x.saturating_sub(1)..=x.saturating_add(1).min(img.width()-1) {
                        let pixel = img.get_pixel(sx, sy).0;
                        if pixel.iter().zip(center).all(|(&v, c)| v.abs_diff(c) <= 12) {
                            for (s, v) in sum.iter_mut().zip(pixel) { *s += u32::from(v); }
                            count += 1;
                        }
                    }
                }
                color.rgb = Some(sum.map(|v| ((v + count / 2) / count) as u8));
                true
            });
        }
        self.finish(frame, &mut camera.summary, report);
    }
    pub(super) fn finish(
        &mut self,
        frame: Option<f32>,
        summary: &mut Vec<String>,
        report: &mut BTreeSet<String>,
    ) {
        for (name, mut layer, ratio) in self.pending.drain(..) {
            let used: usize = self.ready.iter().map(|g| 1 + g.components.len()).sum();
            if used + 1 + layer.components.len() > controls::MAX_GRADIENTS { report.insert(format!("{name} — mask layer limit exceeded")); continue; }
            let mut unsupported_child = false;
            for (_, child) in &mut layer.components {
                if let Some(raw) = child.component_ratio.take() {
                    if let Some(axis) = frame.map(|h_w| h_w * raw * 100.).filter(|r| (5.0..=200.).contains(r)) {
                        child.axis = Some(axis.round() as u8);
                        let center = child.points[0]; let radius = child.points[1][0] - center[0];
                        if let Some((points, _)) = controls::ellipse::from_axes(center, radius, radius * axis / 100., child.radial_angle.to_radians(), frame.unwrap()) { child.points = points; }
                        else { unsupported_child = true; break; }
                    }
                    else { unsupported_child = true; break; }
                }
            }
            if unsupported_child { report.insert(format!("{name} — composite radial missing dimensions or unsupported aspect")); continue; }
            if layer.color.as_ref().is_some_and(|c| c.rgb.is_none()) {
                report.insert(format!("{name} — color range requires preview sampling"));
                continue;
            }
            let label = if layer.color.is_some() {
                "color range (sampled from preview; sample changes remain FastBridge-only)"
            } else if layer.brush.is_some() {
                "brush (approximate replay)"
            } else if layer.luminance.is_some() {
                "luminance range (editable handles, approximate edges)"
            } else if let Some(raw) = ratio {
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
                let center = layer.points[0];
                let radius = layer.points[1][0] - center[0];
                let Some((points, _)) = controls::ellipse::from_axes(center, radius, radius * axis / 100., layer.radial_angle.to_radians(), frame.unwrap()) else {
                    report.insert(format!("{name} — unsupported rotated radial geometry"));
                    continue;
                };
                layer.points = points;
                "radial gradient"
            } else {
                "linear gradient"
            };
            let [contrast, high, low, temp, tint] = layer.light;
            summary.push(format!("{name} — approximate {label}, {:+.2} EV, saturation {:+}, contrast {contrast:+}, highlights {high:+}, shadows {low:+}, temperature {temp:+}, tint {tint:+}, inverted {}",layer.exposure as f32/100.,layer.saturation,layer.invert));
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
    fn aggregate_brush_keeps_outer_identity_and_multiple_strokes() {
        let nested = "<rdf:li><rdf:Description c:What='Mask/Paint' c:MaskActive='true' c:MaskBlendMode='0' c:MaskInverted='false' c:MaskValue='1' c:MaskSyncID='INNER' c:Radius='0.395259' c:Flow='0.5' c:CenterWeight='0'><c:Dabs><rdf:Seq><rdf:li>f 0.5000</rdf:li><rdf:li>d 0.217624 0.207664</rdf:li></rdf:Seq></c:Dabs></rdf:Description></rdf:li>";
        let aggregate = format!("<rdf:li><rdf:Description c:What='Mask/Aggregate' c:MaskActive='true' c:MaskBlendMode='0' c:MaskInverted='false' c:MaskValue='1' c:MaskSyncID='OUTER'><c:Masks><rdf:Seq>{nested}</rdf:Seq></c:Masks></rdf:Description></rdf:li>");
        let xml = source(L).replace(&format!("<rdf:li {L}/>"), &aggregate);
        let s = resolve(&xml, None);
        assert_eq!(s.gradients.ready.len(), 1);
        assert_eq!(s.gradients.ready[0].component_id.as_deref(), Some("OUTER"));
        assert_eq!(s.gradients.ready[0].brush.as_ref().unwrap().points.len(), 1);
        assert!(s.camera.summary.iter().any(|v| v.contains("brush (approximate replay)")));
        let extra = aggregate.replace(nested, &format!("{nested}{nested}"));
        let multi = resolve(&xml.replace(&aggregate, &extra), None);
        assert_eq!(multi.gradients.ready[0].brush.as_ref().unwrap().more.len(), 1);
        let unknown = aggregate.replace("c:MaskSyncID='OUTER'", "c:MaskSyncID='OUTER' c:Unknown='1'");
        assert!(resolve(&xml.replace(&aggregate, &unknown), None).gradients.ready.is_empty());
    }
    #[test]
    fn color_range_preserves_points_and_updates_refine() {
        let point = "0.498366 0.565062 0.506884 0.363258 0.410383 0";
        let range = format!("<rdf:li c:What='Mask/RangeMask' c:MaskValue='1' c:MaskSyncID='BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB'><c:CorrectionRangeMask><rdf:Description c:Version='4' c:Type='1' c:Invert='false' c:SampleType='0' c:ColorAmount='0.494949'><c:PointModels><rdf:Seq><rdf:li>{point}</rdf:li></rdf:Seq></c:PointModels></rdf:Description></c:CorrectionRangeMask></rdf:li>");
        let xml = source(L).replace("c:What='Correction'", "c:What='Correction' c:CorrectionSyncID='AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA'").replace(&format!("<rdf:li {L}/>"), &range);
        let mut s = parse(&xml).unwrap();
        assert_eq!(s.gradients.pending[0].1.color.as_ref().unwrap().refine, 50);
        let c = s.gradients.pending[0].1.color.as_mut().unwrap();
        assert_eq!(c.point, [0.363258, 0.410383]);
        c.rgb = Some([208, 115, 84]);
        c.refine = 25;
        s.gradients.finish(None, &mut s.camera.summary, &mut s.report);
        let recipe = s.recipe().unwrap();
        let updated = super::super::export::merge_develop(&xml, &recipe).unwrap();
        assert!(updated.contains(point));
        assert!(updated.contains("0.242424"));
        assert!(updated.contains("BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"));
    }
    #[test]
    fn luminance_range_is_approximate_and_unsupported_types_stay_out() {
        let range = "<rdf:li c:What='Mask/RangeMask' c:MaskValue='1'><c:CorrectionRangeMask c:Version='4' c:Type='2' c:Invert='false' c:SampleType='0' c:LumRange='0.633676 0.883676 1.000000 1.000000' c:LuminanceDepthSampleInfo='0 0.488461 0.285538'/></rdf:li>";
        let xml = source(L).replace(&format!("<rdf:li {L}/>"), range);
        let settings = resolve(&xml, None);
        assert_eq!(settings.gradients.ready[0].luminance, Some([63, 88, 100, 100]));
        assert!(settings.camera.summary[0].contains("approximate"));
        assert!(resolve(&xml.replace("Type='2'", "Type='1'"), None).gradients.ready.is_empty());
        assert!(resolve(&xml.replace("0.883676", "NaN"), None).gradients.ready.is_empty());
    }
    #[test]
    fn rotated_radial_projects_in_physical_image_space() {
        let xml = source(&R.replace("Angle='0'", "Angle='30'"));
        let s = resolve(&xml, Some(2. / 3.));
        let g = &s.gradients.ready[0];
        assert!((g.points[1][0] - (0.5 + 0.25 * 30f32.to_radians().cos())).abs() < 0.0001);
        assert!((g.points[1][1] - (0.5 + 0.25 * 0.5 / (2. / 3.))).abs() < 0.0001);
        let recipe = s.recipe().unwrap();
        let (out, skipped) = controls::export_gradients(&recipe.advanced, Some(2. / 3.));
        assert!(skipped.is_empty());
        assert!((out[0].radial_angle - 30.).abs() < 0.02);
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
        let mirrored = source(&R.replace("c:Flipped='true'", "c:Flipped='false' c:MaskInverted='true'"));
        assert!(resolve(&mirrored, Some(1.)).gradients.ready[0].invert);
        let invalid = source(&R.replace("c:Flipped='true'", "c:Flipped='true' c:MaskInverted='true'"));
        assert!(resolve(&invalid, Some(1.)).gradients.ready.is_empty());
    }
    #[test]
    fn hidden_and_amount_and_empty_adjustments_survive_import() {
        let xml = source(L).replace("CorrectionActive='true'", "CorrectionActive='false'")
            .replace("CorrectionAmount='1'", "CorrectionAmount='0.42'")
            .replace("LocalExposure2012='0.25'", "LocalExposure2012='0'")
            .replace("LocalShadows2012='-0.1'", "LocalShadows2012='0'");
        let settings = resolve(&xml, None);
        assert!(settings.report.is_empty());
        let recipe = settings.recipe().unwrap();
        let (groups, skipped) = controls::export_gradients(&recipe.advanced, None);
        assert!(skipped.is_empty());
        assert_eq!((groups[0].hidden, groups[0].amount, groups[0].exposure), (true, 42, 0));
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
        let inactive = entry.replace("Active='true'", "Active='invalid'");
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
        assert!(omissions[1].contains("#03") && omissions[1].contains("invalid correction visibility"));
        assert!(omissions[2].contains("#04") && omissions[2].contains("LocalTexture"));
        let many = resolve(&xml.replace(entry, &inactive.repeat(39)), None);
        assert_eq!(many.report.len(), 33);
        assert!(many.report.iter().any(|r| r.contains("7 more skipped")));
        let excess = resolve(&xml.replace(entry, &entry.repeat(7)), None);
        assert_eq!(excess.gradients.ready.len(), 7);
        let paint = resolve(&xml.replace(GROUP, PAINT), None);
        assert!(paint.gradients.ready.is_empty());
        assert!(
            paint
                .report
                .iter()
                .any(|r| r.contains("#01") && r.contains("legacy painted mask"))
        );
        assert!(excess.report.is_empty());
    }
    #[test]
    fn reject_ambiguous_malformed_or_unsupported_masks() {
        for xml in [
            source(&R.replace("Version='2'", "Version='1'")),
            source(&R.replace("Angle='0'", "Angle='NaN'")),
            source(&L.replace("0.9", "NaN")),
            source(&L.replace("0.9", "0.1")),
            source(&L.replace("Mode='0'", "Mode='2'")),
            source(L).replace("Active='true'", "Active='invalid'"),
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
