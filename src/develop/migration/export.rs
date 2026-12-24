use super::*;
use serde::{Deserialize, Serialize};

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const FB: &str = "https://fastbridge.photo/ns/develop/1.0/";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: u8,
    recipe: Recipe,
    adobe: [u64; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    masks: Vec<super::mask_export::Managed>,
}

fn validated_envelope(value: &str) -> Result<Envelope> {
    let envelope: Envelope = serde_json::from_str(value)
        .map_err(|_| "Invalid FastBridge recipe payload")?;
    if envelope.version != 1 {
        return Err("Unsupported FastBridge recipe version".into());
    }
    envelope.recipe.check_ranges()?;
    Ok(envelope)
}

pub(super) fn global(n: roxmltree::Node<'_, '_>) -> bool {
    n.has_tag_name((RDF, "Description"))
        && (n.parent().is_some_and(|p| p.is_root()) || crate::xmp::photo_description(n))
        && !n
            .ancestors()
            .skip(1)
            .any(|p| p.tag_name().namespace() == Some(CRS) || p.has_tag_name((RDF, "Description")))
}
pub(super) fn canonical(n: roxmltree::Node<'_, '_>, out: &mut String) {
    if n.is_element() {
        out.push_str(&format!(
            "<{{{}}}{}",
            n.tag_name().namespace().unwrap_or(""),
            n.tag_name().name()
        ));
        let mut attrs: Vec<_> = n
            .attributes()
            .map(|a| {
                format!(
                    "{{{}}}{}={:?}",
                    a.namespace().unwrap_or(""),
                    a.name(),
                    a.value()
                )
            })
            .collect();
        attrs.sort();
        for a in attrs {
            out.push_str(&a);
        }
        out.push('>');
        for child in n.children() {
            canonical(child, out);
        }
        out.push_str("</>");
    } else if n.is_text() {
        let t = n.text().unwrap_or("").trim();
        if !t.is_empty() {
            out.push_str(&format!("{:?}", t));
        }
    }
}
fn snapshot(doc: &roxmltree::Document<'_>, _xml: &str) -> [u64; 2] {
    let mut values = Vec::new();
    for n in doc.descendants().filter(|n| global(*n)) {
        for a in n.attributes().filter(|a| a.namespace() == Some(CRS)) {
            values.push(format!("A:{}={}", a.name(), a.value()));
        }
        for c in n
            .children()
            .filter(|c| c.tag_name().namespace() == Some(CRS))
        {
            let mut element = String::new();
            canonical(c, &mut element);
            values.push(element);
        }
    }
    values.sort();
    let mut hash = [14695981039346656037u64, 7809847782465536322u64];
    for value in values {
        for b in value.bytes().chain(std::iter::once(0)) {
            hash[0] = (hash[0] ^ b as u64).wrapping_mul(1099511628211);
            hash[1] = (hash[1] ^ b as u64).wrapping_mul(14029467366897019727);
        }
    }
    hash
}
pub(super) fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
}
pub(super) fn open_end(xml: &str, start: usize) -> Result<usize> {
    let mut quote = None;
    for (i, c) in xml[start..].char_indices() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            (None, '>') => {
                let mut end = start + i;
                if xml[..end].ends_with('/') {
                    end -= 1;
                }
                return Ok(end);
            }
            _ => (),
        }
    }
    Err("Invalid XMP opening tag".into())
}
fn properties(r: &Recipe) -> BTreeMap<String, f32> {
    let mut p: BTreeMap<String, f32> = controls::export(&r.advanced).into_iter().collect();
    for (key, v) in [
        ("Exposure2012", r.exposure),
        ("Contrast2012", r.contrast),
        ("Highlights2012", r.highlights),
        ("Shadows2012", r.shadows),
        ("Whites2012", r.whites),
        ("Blacks2012", r.blacks),
        ("Saturation", r.saturation),
        ("Vibrance", r.vibrance),
        ("Sharpness", r.sharpening),
        ("SharpenRadius", r.radius),
        ("SharpenDetail", r.detail),
        ("SharpenEdgeMasking", r.masking),
        ("LuminanceSmoothing", r.luminance),
        ("ColorNoiseReduction", r.chroma),
    ] {
        p.insert(key.into(), v);
    }
    p
}

/// Patch global translated properties while leaving unrelated Adobe properties and masks intact.
#[cfg(test)]
pub(super) fn merge_develop(xml: &str, recipe: &Recipe) -> Result<String> {
    merge_inner(xml, recipe, None)
}
pub(crate) fn merge_develop_for_photo(xml: &str, recipe: &Recipe, path: &Path) -> Result<String> {
    merge_inner(xml, recipe, Some(path))
}
fn merge_inner(xml: &str, recipe: &Recipe, path: Option<&Path>) -> Result<String> {
    const MAX_XML: usize = 2 * 1024 * 1024;
    if xml.len() > MAX_XML {
        return Err("XMP exceeds 2 MiB".into());
    }
    recipe.check_ranges()?;
    let doc = roxmltree::Document::parse(xml).map_err(err)?;
    if !crate::xmp::writable_subject(&doc) {
        return Err("Cannot safely export XMP with multiple RDF subjects, unsupported named resources, or xml:base".into());
    }
    if !doc.descendants().any(|n| global(n)) {
        let mut containers = doc.descendants().filter(|n| crate::xmp::supported_rdf(*n));
        let rdf = containers.next().ok_or("No supported RDF container")?;
        if containers.next().is_some() {
            return Err("Multiple RDF containers".into());
        }
        let tag_end = open_end(xml, rdf.range().start)?;
        let mut expanded = xml.to_owned();
        if xml.as_bytes().get(tag_end) == Some(&b'/') {
            let tag = xml[rdf.range().start + 1..]
                .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
                .next()
                .ok_or("Invalid RDF")?;
            expanded.replace_range(
                tag_end..tag_end + 2,
                &format!("><fbempty:Description xmlns:fbempty=\"{RDF}\"/></{tag}>"),
            );
        } else {
            let close = xml[rdf.range()].rfind('<').ok_or("Invalid RDF")? + rdf.range().start;
            expanded.insert_str(
                close,
                &format!("<fbempty:Description xmlns:fbempty=\"{RDF}\"/>"),
            );
        }
        return merge_inner(&expanded, recipe, path);
    }
    // Do not write editable settings into packets explicitly marked as baked.
    if doc.descendants().filter(|n| global(*n)).any(|n| {
        n.attributes().any(|a| {
            a.namespace() == Some(CRS)
                && a.name() == "AlreadyApplied"
                && super::already_applied(a.value())
        }) || n.children().any(|c| {
            c.has_tag_name((CRS, "AlreadyApplied"))
                && c.text()
                    .is_some_and(super::already_applied)
        })
    }) {
        return Err("Adobe settings are marked AlreadyApplied".into());
    }
    let first = doc
        .descendants()
        .find(|n| global(*n))
        .ok_or("No global RDF description")?;
    let end = open_end(xml, first.range().start)?;
    let prefix = |uri: &str, preferred: &str| -> String {
        if let Some(name) = first
            .namespaces()
            .find(|ns| ns.uri() == uri && ns.name().is_some())
            .and_then(|ns| ns.name())
        {
            return name.to_owned();
        }
        let mut name = preferred.to_owned();
        while first.lookup_namespace_uri(Some(&name)).is_some() {
            name.push('x');
        }
        name
    };
    let crs_prefix = prefix(CRS, "crs");
    let fb_prefix = prefix(FB, "fbdevelop");
    let rdf_prefix = prefix(RDF, "rdf");
    let mut props: BTreeMap<String, String> = properties(recipe)
        .into_iter()
        .map(|(k, v)| (k, v.to_string()))
        .collect();
    props.insert("ToneCurveName2012".into(), "Custom".into());
    if let Some(path) = path {
        let header = crate::decode::migration_header(path);
        if matches!(header, Some((0, _))) && recipe.angle == 0. && recipe.turns == 0 {
            for (key, value) in [
                ("CropLeft", recipe.crop[0]),
                ("CropTop", recipe.crop[1]),
                ("CropRight", 1. - recipe.crop[2]),
                ("CropBottom", 1. - recipe.crop[3]),
                ("CropAngle", 0.),
            ] {
                props.insert(key.into(), value.to_string());
            }
            props.insert(
                "HasCrop".into(),
                if recipe.crop == [0.; 4] {
                    "False"
                } else {
                    "True"
                }
                .into(),
            );
        }
        let white = if crate::decode::extension(path) == "dng" {
            crate::decode::as_shot::DngWhite::read(path)
                .and_then(|w| w.target(recipe.temperature, recipe.tint))
        } else if recipe.tint == 0. {
            header.and_then(|(_, base)| base).and_then(|base| {
                let mired = 1e6 / base - recipe.temperature / 0.36;
                let target = 1e6 / mired;
                (mired > 0. && (2000.0..=25000.).contains(&target)).then_some((target, 0.))
            })
        } else {
            None
        };
        if let Some((temp, tint)) = white {
            props.insert("WhiteBalance".into(), "Custom".into());
            props.insert("Temperature".into(), temp.round().to_string());
            // Adobe needs a pair for Custom. Keep an existing uncalibrated
            // non-DNG tint, including a value expressed as an RDF child.
            let has_tint = doc.descendants().filter(|n| global(*n)).any(|n| {
                n.attribute((CRS, "Tint")).is_some()
                    || n.children().any(|c| c.has_tag_name((CRS, "Tint")))
            });
            if crate::decode::extension(path) == "dng" || !has_tint {
                props.insert("Tint".into(), tint.to_string());
            }
        }
    }
    let curves = controls::export_curves(&recipe.advanced);
    if curves
        .iter()
        .any(|c| c.windows(2).any(|p| p[0].0 >= p[1].0))
    {
        return Err("Curve points are too close for Adobe XMP".into());
    }
    let mut previous = Vec::new();
    for n in doc.descendants().filter(|n| global(*n)) {
        previous.extend(
            n.attributes()
                .filter(|a| a.namespace() == Some(FB) && a.name() == "Recipe")
                .map(|a| a.value()),
        );
        previous.extend(
            n.children()
                .filter(|c| c.has_tag_name((FB, "Recipe")))
                .filter_map(|c| c.text()),
        );
    }
    if previous.len() > 1 {
        return Err("Conflicting FastBridge recipes in XMP".into());
    }
    let old_envelope = previous
        .first()
        .map(|v| validated_envelope(v))
        .transpose()?;
    let stale = old_envelope
        .as_ref()
        .is_some_and(|e| e.adobe != snapshot(&doc, xml));
    if stale
        && old_envelope.as_ref().is_some_and(|e| {
            e.recipe != *recipe
                && !super::mask_export::mask_projection(&e.recipe, path)
                    .1
                    .is_empty()
        })
    {
        return Err("Adobe settings changed while the previous FastBridge recipe contains native-only masks; preserve or recover them before saving".into());
    }
    if stale
        && old_envelope.as_ref().is_some_and(|e| {
            e.recipe != *recipe
                && (!super::native_global(&e.recipe, path).is_empty()
                    || e.recipe.crop != [0.; 4]
                    || e.recipe.temperature != 0.
                    || e.recipe.tint != 0.)
        })
    {
        return Err("Adobe settings changed while the previous FastBridge recipe contains native-only or conditionally mapped global adjustments; preserve or recover them before saving".into());
    }
    let old_masks = old_envelope.map(|e| e.masks).unwrap_or_default();
    let mut edits = Vec::new();
    for n in doc.descendants().filter(|n| global(*n)) {
        for a in n.attributes() {
            if (a.namespace() == Some(CRS)
                && (props.contains_key(a.name())
                    || a.name() == "HasSettings"
                    || controls::CURVES.contains(&a.name())))
                || (a.namespace() == Some(FB) && a.name() == "Recipe")
            {
                let mut range = a.range();
                while range.start > n.range().start
                    && xml.as_bytes()[range.start - 1].is_ascii_whitespace()
                {
                    range.start -= 1;
                }
                edits.push((range, String::new()));
            }
        }
        for child in n.children().filter(|n| n.is_element()) {
            if (child.tag_name().namespace() == Some(CRS)
                && (props.contains_key(child.tag_name().name())
                    || child.tag_name().name() == "HasSettings"
                    || controls::CURVES.contains(&child.tag_name().name())))
                || child.has_tag_name((FB, "Recipe"))
            {
                edits.push((child.range(), String::new()));
            }
        }
    }
    let mut added = String::new();
    if first.lookup_namespace_uri(Some(&crs_prefix)) != Some(CRS) {
        added.push_str(&format!(" xmlns:{crs_prefix}=\"{CRS}\""));
    }
    if first.lookup_namespace_uri(Some(&fb_prefix)) != Some(FB) {
        added.push_str(&format!(" xmlns:{fb_prefix}=\"{FB}\""));
    }
    if first.lookup_namespace_uri(Some(&rdf_prefix)) != Some(RDF) {
        added.push_str(&format!(" xmlns:{rdf_prefix}=\"{RDF}\""));
    }
    let has_process = doc.descendants().filter(|n| global(*n)).any(|n| {
        n.attribute((CRS, "ProcessVersion")).is_some()
            || n.children()
                .any(|c| c.has_tag_name((CRS, "ProcessVersion")))
    });
    if !has_process {
        added.push_str(&format!(" {crs_prefix}:ProcessVersion=\"15.4\""));
    }
    added.push_str(&format!(" {crs_prefix}:HasSettings=\"True\""));
    for (key, val) in &props {
        added.push_str(&format!(" {crs_prefix}:{key}=\"{val}\""));
    }
    let mut curve_xml = String::new();
    for (i, points) in curves.iter().enumerate() {
        let key = controls::CURVES[i];
        curve_xml.push_str(&format!("<{crs_prefix}:{key}><{rdf_prefix}:Seq>"));
        for (x, y) in points {
            curve_xml.push_str(&format!("<{rdf_prefix}:li>{x}, {y}</{rdf_prefix}:li>"));
        }
        curve_xml.push_str(&format!("</{rdf_prefix}:Seq></{crs_prefix}:{key}>"));
    }
    if xml.as_bytes().get(end) == Some(&b'/') {
        let tag = xml[first.range().start + 1..]
            .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .next()
            .ok_or("Invalid description")?;
        edits.push((end..end + 2, format!("{added}>{curve_xml}</{tag}>")));
    } else {
        let close =
            first.range().start + xml[first.range()].rfind('<').ok_or("Invalid description")?;
        edits.push((close..close, curve_xml));
        edits.push((end..end, added));
    }
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let mut out = xml.to_owned();
    for (range, value) in edits {
        out.replace_range(range, &value);
    }
    let (updated, masks) = super::mask_export::merge(&out, recipe, path, &old_masks, stale)?;
    out = updated;
    let interim = roxmltree::Document::parse(&out).map_err(err)?;
    let envelope = Envelope {
        version: 1,
        recipe: recipe.clone(),
        adobe: snapshot(&interim, &out),
        masks,
    };
    let payload = escape(&serde_json::to_string(&envelope).map_err(err)?);
    let n = interim
        .descendants()
        .find(|n| global(*n))
        .ok_or("No global RDF description")?;
    let pos = open_end(&out, n.range().start)?;
    out.insert_str(pos, &format!(" {fb_prefix}:Recipe=\"{payload}\""));
    if out.len() > MAX_XML {
        return Err("Merged XMP exceeds 2 MiB".into());
    }
    roxmltree::Document::parse(&out).map_err(err)?;
    Ok(out)
}
pub(super) fn restore(
    doc: &roxmltree::Document<'_>,
    xml: &str,
    settings: &mut Settings,
) -> Result<()> {
    let mut payloads = Vec::new();
    for n in doc.descendants().filter(|n| global(*n)) {
        payloads.extend(
            n.attributes()
                .filter(|a| a.namespace() == Some(FB) && a.name() == "Recipe")
                .map(|a| a.value()),
        );
        payloads.extend(
            n.children()
                .filter(|c| c.has_tag_name((FB, "Recipe")))
                .filter_map(|c| c.text()),
        );
    }
    if payloads.is_empty() {
        return Ok(());
    }
    if payloads.len() != 1 {
        return Err("Conflicting FastBridge recipes in XMP".into());
    }
    let envelope = validated_envelope(payloads[0])?;
    if snapshot(doc, xml) == envelope.adobe
        && !settings
            .report
            .iter()
            .any(|s| s.starts_with("Already rendered"))
    {
        settings.exact = Some(envelope.recipe);
    } else {
        settings.report.insert("FastBridge recipe differs from current Adobe settings; imported Adobe settings instead".into());
    }
    Ok(())
}

pub(crate) fn has_develop(xml: &str) -> bool {
    fn meaningful(name: &str, value: &str) -> bool {
        match name {
            "Version"
            | "ProcessVersion"
            | "RawFileName"
            | "AlreadyApplied"
            | "CameraProfileDigest" => false,
            "HasSettings" | "HasCrop" => value.eq_ignore_ascii_case("true") || value == "1",
            _ => true,
        }
    }
    roxmltree::Document::parse(xml).ok().is_some_and(|doc| {
        let has_fastbridge = doc.descendants().filter(|n| global(*n)).any(|n| {
            n.attribute((FB, "Recipe")).is_some()
                || n.children().any(|c| c.has_tag_name((FB, "Recipe")))
        });
        has_fastbridge
            || doc.descendants().filter(|n| global(*n)).any(|n| {
                n.attributes()
                    .any(|a| a.namespace() == Some(CRS) && meaningful(a.name(), a.value()))
                    || n.children().any(|c| {
                        c.tag_name().namespace() == Some(CRS)
                            && meaningful(c.tag_name().name(), c.text().unwrap_or(""))
                    })
            })
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::packet;
    use super::*;
    #[test]
    fn roundtrip_preserves_unknown_and_detects_external_edit() {
        let xml = packet(
            "c:Exposure2012='1' c:Unrecognized='keep'",
            "<c:MaskGroupBasedCorrections><rdf:Description c:Exposure2012='-3'/></c:MaskGroupBasedCorrections>",
        );
        let mut r = Recipe::default();
        r.exposure = 0.75;
        r.temperature = 20.;
        r.crop = [0.1, 0.2, 0.1, 0.2];
        let out = merge_develop(&xml, &r).unwrap();
        assert!(out.contains("c:Unrecognized='keep'"));
        assert!(out.contains("<rdf:Description c:Exposure2012='-3'/>"));
        assert_eq!(parse(&out).unwrap().recipe().unwrap(), r);
        let whitespace = out.replace("><", ">\n   <");
        assert_eq!(parse(&whitespace).unwrap().recipe().unwrap(), r);
        let out = merge_develop(&out, &r).unwrap();
        assert_eq!(parse(&out).unwrap().recipe().unwrap(), r);
        let changed = out.replace(r#"Exposure2012="0.75""#, r#"Exposure2012="1.5""#);
        assert_ne!(changed, out);
        let imported = parse(&changed).unwrap();
        assert_eq!(imported.recipe().unwrap().exposure, 1.5);
        assert!(imported.exact.is_none());
        assert!(imported.report.iter().any(|s| s.contains("differs")));
    }
    #[test]
    fn rejects_unknown_or_invalid_existing_envelopes() {
        let output = merge_develop(&packet("", ""), &Recipe::default()).unwrap();
        let doc = roxmltree::Document::parse(&output).unwrap();
        let attr = doc.descendants().filter(|n| global(*n))
            .find_map(|n| n.attribute_node((FB, "Recipe"))).unwrap();
        let mut envelope: serde_json::Value = serde_json::from_str(attr.value()).unwrap();
        for (field, value) in [("version", serde_json::json!(2)), ("exposure", serde_json::json!(999.0))] {
            if field == "version" { envelope["version"] = value; }
            else { envelope["recipe"]["exposure"] = value; }
            let mut altered = output.clone();
            let original_attribute = &output[attr.range()];
            let name = original_attribute.split_once('=').unwrap().0;
            let replacement = format!("{name}=\"{}\"", escape(&envelope.to_string()));
            altered.replace_range(attr.range(), &replacement);
            roxmltree::Document::parse(&altered).unwrap();
            let expected = if field == "version" { "Unsupported FastBridge recipe version" }
                else { "Settings are outside the supported ranges" };
            assert!(parse(&altered).unwrap_err().contains(expected));
            assert!(merge_develop(&altered, &Recipe::default()).unwrap_err().contains(expected));
            envelope = serde_json::from_str(attr.value()).unwrap();
        }
    }
    #[test]
    fn already_applied_whitespace_blocks_import_and_export() {
        for (attribute, child) in [("c:AlreadyApplied='  True  '", ""), ("", "<c:AlreadyApplied>  1  </c:AlreadyApplied>")] {
            let xml = packet(attribute, &format!("{child}<c:Exposure2012>1</c:Exposure2012>"));
            assert_eq!(parse(&xml).unwrap().recipe().unwrap(), Recipe::default());
            assert!(merge_develop(&xml, &Recipe::default()).is_err());
        }
    }
    #[test]
    fn stale_recipe_protects_native_only_global_adjustments() {
        let mut original = Recipe::default();
        original.exposure = 0.75;
        original.distortion = 20.;
        let out = merge_develop(&packet("", ""), &original).unwrap();
        let changed = out.replace(r#"Exposure2012="0.75""#, r#"Exposure2012="1.5""#);
        assert_ne!(changed, out);
        let err = merge_develop(&changed, &Recipe::default()).unwrap_err();
        assert!(err.contains("native-only or conditionally mapped global"));
        assert!(merge_develop(&changed, &original).is_ok());
    }
    #[test]
    fn stale_recipe_protects_conditionally_mapped_crop_and_white_balance() {
        for field in [0, 1] {
            let mut original = Recipe::default();
            original.exposure = 0.75;
            if field == 0 {
                original.crop[0] = 0.1;
            } else {
                original.tint = 20.;
            }
            let path = Path::new("missing.nef");
            let out = merge_develop_for_photo(&packet("", ""), &original, path).unwrap();
            let changed = out.replace(r#"Exposure2012="0.75""#, r#"Exposure2012="1.5""#);
            assert_ne!(changed, out);
            assert!(
                merge_develop_for_photo(&changed, &Recipe::default(), path)
                    .unwrap_err()
                    .contains("conditionally mapped")
            );
            assert!(merge_develop_for_photo(&changed, &original, path).is_ok());
        }
    }
    #[test]
    fn empty_rdf_accepts_first_recipe() {
        let xml = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"/>"#;
        let out = merge_develop(xml, &Recipe::default()).unwrap();
        assert_eq!(parse(&out).unwrap().recipe().unwrap(), Recipe::default());
        let next = merge_develop(&out, &Recipe::default()).unwrap();
        assert_eq!(parse(&next).unwrap().recipe().unwrap(), Recipe::default());
        assert_eq!(out, next);
    }
    #[test]
    fn camera_reference_exports_crop_and_dng_white_balance() {
        let path = Path::new("samples/Pentax K-7.DNG");
        if !path.exists() {
            return;
        }
        let mut recipe = Recipe::default();
        recipe.temperature = 10.;
        recipe.tint = 5.;
        recipe.crop = [0.1, 0.2, 0.1, 0.2];
        let xml = packet("", "");
        let out = merge_develop_for_photo(&xml, &recipe, path).unwrap();
        let mut imported = parse(&out).unwrap();
        assert_eq!(imported.recipe().unwrap(), recipe);
        imported.exact = None;
        imported.camera.resolve(path, &mut imported.report);
        let translated = imported.recipe().unwrap();
        assert!((translated.temperature - recipe.temperature).abs() < 0.1);
        assert!((translated.tint - recipe.tint).abs() < 0.1);
        if matches!(crate::decode::migration_header(path), Some((0, _))) {
            for i in 0..4 {
                assert!((translated.crop[i] - recipe.crop[i]).abs() < 0.001);
            }
        }
    }
    #[test]
    fn global_color_and_curves_export_and_read_back() {
        let mut recipe = Recipe::default();
        assert!(controls::apply(
            &mut recipe.advanced,
            "SaturationAdjustmentBlue",
            -25.
        ));
        assert!(controls::apply(
            &mut recipe.advanced,
            "ColorGradeMidtoneHue",
            230.
        ));
        assert!(controls::apply(
            &mut recipe.advanced,
            "ColorGradeMidtoneSat",
            35.
        ));
        let mut curves = [None; 4];
        curves[3] = Some(controls::knots(&[(0, 0), (128, 180), (255, 255)]).unwrap());
        controls::curves(&mut recipe.advanced, &curves);
        let out = merge_develop(
            &packet("c:SaturationAdjustmentBlue='3' c:Unrecognized='keep'", ""),
            &recipe,
        )
        .unwrap();
        assert!(out.contains("c:SaturationAdjustmentBlue=\"-25\""));
        assert!(out.contains("c:ColorGradeMidtoneHue=\"230\""));
        assert!(out.contains("c:Unrecognized='keep'"));
        let mut imported = parse(&out).unwrap();
        imported.exact = None;
        let translated = serde_json::to_value(imported.recipe().unwrap().advanced).unwrap();
        assert_eq!(translated["mixer"][5][1], -25);
        assert_eq!(translated["grade"][1][0], 230);
        assert_eq!(translated["grade"][1][1], 35);
        assert!(translated["curves"][3][4].as_i64().unwrap() > 40);
    }
    #[test]
    fn opt_in_adobe_global_sidecar() {
        let (Some(photo), Some(output)) = (
            std::env::var_os("FASTBRIDGE_ADOBE_TEST_PHOTO"),
            std::env::var_os("FASTBRIDGE_ADOBE_TEST_OUTPUT"),
        ) else {
            return;
        };
        let photo = Path::new(&photo);
        assert!(photo.is_file(), "The source photo must exist");
        let mut recipe = Recipe::default();
        recipe.exposure = 0.75;
        controls::apply(&mut recipe.advanced, "SaturationAdjustmentBlue", -25.);
        controls::apply(&mut recipe.advanced, "ColorGradeMidtoneHue", 230.);
        controls::apply(&mut recipe.advanced, "ColorGradeMidtoneSat", 35.);
        let mut curves = [None; 4];
        curves[3] = Some(controls::knots(&[(0, 0), (128, 180), (255, 255)]).unwrap());
        controls::curves(&mut recipe.advanced, &curves);
        let xml = format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\"><rdf:Description/></rdf:RDF></x:xmpmeta>"
        );
        let out = merge_develop_for_photo(&xml, &recipe, photo).unwrap();
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)
            .unwrap();
        file.write_all(out.as_bytes()).unwrap();
    }
    #[test]
    fn detection_excludes_administrative_fields() {
        assert!(!has_develop(&packet(
            "c:Version='16' c:ProcessVersion='15.4' c:HasSettings='False'",
            ""
        )));
        assert!(has_develop(&packet("c:HasSettings='True'", "")));
        assert!(has_develop(&packet("c:Exposure2012='1'", "")));
    }
    #[test]
    fn structured_descriptions_are_not_global_develop_settings() {
        let xml = format!(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:rdf="{RDF}" xmlns:crs="{CRS}" xmlns:other="urn:other"><rdf:RDF><other:structure><rdf:Description crs:Exposure2012="3"/></other:structure><rdf:Description crs:Exposure2012="1"/></rdf:RDF></x:xmpmeta>"#
        );
        assert_eq!(parse(&xml).unwrap().recipe().unwrap().exposure, 1.);
        let out = merge_develop(&xml, &Recipe::default()).unwrap();
        assert!(out.contains(r#"<rdf:Description crs:Exposure2012="3"/>"#));
        assert_eq!(parse(&out).unwrap().recipe().unwrap().exposure, 0.);
    }
    #[test]
    fn nested_only_rdf_is_rejected_without_recursion() {
        let xml = format!(
            r#"<root xmlns:rdf="{RDF}" xmlns:crs="{CRS}"><crs:Snapshots><rdf:RDF/></crs:Snapshots></root>"#
        );
        assert!(merge_develop(&xml, &Recipe::default()).is_err());
        let foreign = format!(
            r#"<root xmlns:rdf="{RDF}" xmlns:crs="{CRS}" xmlns:o="urn:other"><o:snapshot><rdf:RDF><rdf:Description crs:Exposure2012="3"/></rdf:RDF></o:snapshot></root>"#
        );
        assert_eq!(parse(&foreign).unwrap().recipe().unwrap().exposure, 0.);
        assert!(merge_develop(&foreign, &Recipe::default()).is_err());
        for wrapper in [
            format!(
                r#"<rdf:RDF xmlns:rdf="{RDF}" xmlns:crs="{CRS}"><rdf:Description crs:Exposure2012="1"/></rdf:RDF>"#
            ),
            format!(
                r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:rdf="{RDF}" xmlns:crs="{CRS}"><rdf:RDF><rdf:Description crs:Exposure2012="1"/></rdf:RDF></x:xmpmeta>"#
            ),
        ] {
            assert_eq!(parse(&wrapper).unwrap().recipe().unwrap().exposure, 1.);
            assert!(merge_develop(&wrapper, &Recipe::default()).is_ok());
        }
    }
    #[test]
    fn nested_rdf_inside_rdf_is_not_global() {
        let xml = format!(
            r#"<rdf:RDF xmlns:rdf="{RDF}" xmlns:crs="{CRS}" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:o="urn:other"><o:structure><rdf:RDF><rdf:Description crs:Exposure2012="3" xmp:Label="Red"/></rdf:RDF></o:structure><rdf:Description crs:Exposure2012="1" xmp:Label="Green"/></rdf:RDF>"#
        );
        assert_eq!(parse(&xml).unwrap().recipe().unwrap().exposure, 1.);
        assert_eq!(crate::xmp::parse(&xml).unwrap().label, "Green");
        let out = merge_develop(&xml, &Recipe::default()).unwrap();
        assert!(out.contains("crs:Exposure2012=\"3\" xmp:Label=\"Red\""));
    }
    #[test]
    fn real_adobe_packets_preserve_masks() {
        for path in [
            "../references/Run8/Bridge/F01.xmp",
            "../references/MaskLab/Portrait.xmp",
        ] {
            let Ok(xml) = std::fs::read_to_string(path) else {
                continue;
            };
            let before = roxmltree::Document::parse(&xml).unwrap();
            let masks: Vec<_> = before
                .descendants()
                .filter(|n| n.tag_name().namespace() == Some(CRS) && gradients::container(*n))
                .map(|n| xml[n.range()].to_owned())
                .collect();
            let out = merge_develop(&xml, &Recipe::default()).unwrap();
            for m in masks {
                assert!(out.contains(&m));
            }
            assert_eq!(parse(&out).unwrap().recipe().unwrap(), Recipe::default());
        }
    }
}
