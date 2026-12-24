//! Conservative parser for the Camera Raw paint and erase dab syntax observed
//! in the reference sidecars. Native replay is approximate and quantized.
use roxmltree::Node;
const CRS: &str = "http://ns.adobe.com/camera-raw-settings/1.0/";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

use crate::advanced::migration::BrushDab as SingleDab;
fn finite(value: &str) -> Result<f32, &'static str> {
    let n: f32 = value.parse().map_err(|_| "invalid number")?;
    if n.is_finite() {
        Ok(n)
    } else {
        Err("non-finite number")
    }
}
fn one<'a, 'i>(parent: Node<'a, 'i>, ns: &str, name: &str) -> Result<Node<'a, 'i>, &'static str> {
    let mut children = parent.children().filter(|n| n.is_element());
    let node = children.next().ok_or("missing child")?;
    if children.next().is_some() || !node.has_tag_name((ns, name)) {
        return Err("unexpected child structure");
    }
    Ok(node)
}
// Multiple observed paint strokes are supported within the native stroke and
// point limits; unknown aggregate content remains in Adobe's packet untouched.
pub(super) fn aggregate(node: Node<'_, '_>) -> Result<SingleDab, &'static str> {
    if node.attribute((CRS, "What")) != Some("Mask/Aggregate") {
        return Err("not an aggregate");
    }
    for a in node.attributes() {
        if a.namespace() != Some(CRS)
            || !matches!(
                a.name(),
                "What"
                    | "MaskActive"
                    | "MaskBlendMode"
                    | "MaskInverted"
                    | "MaskSyncID"
                    | "MaskName"
                    | "MaskValue"
            )
        {
            return Err("unsupported aggregate field");
        }
    }
    for (name, value) in [
        ("MaskActive", "true"),
        ("MaskBlendMode", "0"),
        ("MaskInverted", "false"),
        ("MaskValue", "1"),
    ] {
        if node.attribute((CRS, name)) != Some(value) {
            return Err("unsupported aggregate state");
        }
    }
    let masks = one(node, CRS, "Masks")?;
    let seq = one(masks, RDF, "Seq")?;
    if [masks, seq].iter().any(|n| n.attributes().len() != 0 || n.children().any(|c| c.is_text() && c.text().is_some_and(|t| !t.trim().is_empty()))) {
        return Err("unsupported aggregate wrapper");
    }
    let items: Vec<_> = seq.children().filter(|n| n.is_element()).collect();
    if items.is_empty() || items.len() > 15 { return Err("unsupported stroke count"); }
    let mut strokes = Vec::new();
    for item in items {
        if !item.has_tag_name((RDF, "li")) || item.attributes().len() != 0 { return Err("unsupported paint wrapper"); }
        let paint = one(item, RDF, "Description")?;
        if paint.attribute((CRS, "MaskSyncID")).is_some_and(|id| id.len() > 256) { return Err("paint identity too long"); }
        strokes.push(parse(paint)?);
    }
    if strokes.iter().map(|s| s.points.len()).sum::<usize>() > 64 { return Err("too many brush points"); }
    let mut first = strokes.remove(0);
    first.more = strokes;
    Ok(first)
}
pub(super) fn parse(node: Node<'_, '_>) -> Result<SingleDab, &'static str> {
    if node.attribute((CRS, "What")) != Some("Mask/Paint") {
        return Err("not a paint mask");
    }
    for a in node.attributes() {
        if a.namespace() != Some(CRS)
            || !matches!(
                a.name(),
                "What"
                    | "MaskActive"
                    | "MaskBlendMode"
                    | "MaskInverted"
                    | "MaskSyncID"
                    | "MaskName"
                    | "MaskValue"
                    | "Radius"
                    | "Flow"
                    | "CenterWeight"
            )
        {
            return Err("unknown paint attribute");
        }
    }
    for (name, value) in [
        ("MaskActive", "true"),
        ("MaskBlendMode", "0"),
        ("MaskInverted", "false"),
    ] {
        if node.attribute((CRS, name)) != Some(value) {
            return Err("unsupported mask state");
        }
    }
    let erase = match node.attribute((CRS, "MaskValue")) { Some("1") => false, Some("0") => true, _ => return Err("unsupported mask value") };
    let get = |name| {
        node.attribute((CRS, name))
            .ok_or("missing brush field")
            .and_then(finite)
    };
    let radius = get("Radius")?;
    let flow = get("Flow")?;
    let center_weight = get("CenterWeight")?;
    if !(0. ..=1.).contains(&radius)
        || radius < 0.01
        || radius > 0.5
        || !(0. ..=1.).contains(&flow)
        || (!(0. ..=0.3247).contains(&center_weight) && !(erase && center_weight == 1.))
    {
        return Err("unsupported brush values");
    }
    let dabs = one(node, CRS, "Dabs")?;
    let seq = one(dabs, RDF, "Seq")?;
    // These wrappers are replaced on export. Reject any attributes or mixed
    // content that would otherwise be silently discarded.
    if [dabs, seq].iter().any(|wrapper| {
        wrapper.attributes().len() != 0 || wrapper.children().any(|child|
            child.is_text() && child.text().is_some_and(|text| !text.trim().is_empty()))
    }) {
        return Err("unsupported dab wrapper");
    }
    let items: Vec<_> = seq.children().filter(|n| n.is_element()).collect();
    if items.len() < 2
        || items.len() > 66
        || items.iter().any(|n| {
            !n.has_tag_name((RDF, "li"))
                || n.attributes().len() != 0
                || n.children().any(|c| c.is_element())
        })
    {
        return Err("unsupported dab sequence");
    }
    let mut dab_flow = None;
    let mut hardness = None;
    let mut points = Vec::new();
    for item in items {
        let t: Vec<_> = item
            .text()
            .ok_or("missing dab command")?
            .split_whitespace()
            .collect();
        match t.as_slice() {
            ["f", v] if dab_flow.is_none() && points.is_empty() => dab_flow = Some(finite(v)?),
            ["h", v] if hardness.is_none() && points.is_empty() => hardness = Some(finite(v)?),
            ["d", x, y] if dab_flow.is_some() && points.len() < 64 => {
                let p = [finite(x)?, finite(y)?];
                if p.iter().any(|v| !(0. ..=1.).contains(v)) {
                    return Err("dab outside supported range");
                }
                points.push(p);
            }
            _ => return Err("unsupported dab command"),
        }
    }
    let dab_flow = dab_flow.ok_or("missing flow")?;
    if points.is_empty()
        || (dab_flow - flow).abs() > 0.0001
        || (hardness.unwrap_or(if erase && center_weight == 1. { 1. } else { 0. }) - center_weight).abs() > 0.0001
    {
        return Err("unsupported dab values");
    }

    Ok(SingleDab {
        radius,
        flow,
        center_weight,
        dab_flow,
        points,
        erase,
        more: Vec::new(),
    })
}
// Serialize only the supported numeric dab sequence. The caller must supply
// namespaces, attributes and identities, and must preserve unrecognized XML.
pub(super) fn write_dabs(dab: &SingleDab, crs: &str, rdf: &str) -> String {
    let mut out = format!(
        "<{crs}:Dabs><{rdf}:Seq><{rdf}:li>f {}</{rdf}:li>",
        dab.dab_flow
    );
    if dab.center_weight != 0. && !(dab.erase && dab.center_weight == 1.) {
        out.push_str(&format!("<{rdf}:li>h {}</{rdf}:li>", dab.center_weight));
    }
    for p in &dab.points {
        out.push_str(&format!("<{rdf}:li>d {} {}</{rdf}:li>", p[0], p[1]));
    }
    out.push_str(&format!("</{rdf}:Seq></{crs}:Dabs>"));
    out
}
// Compare at the exact resolution of the editable FastBridge controls.
pub(super) fn same_stroke(a: &SingleDab, b: &SingleDab) -> bool {
    let controls = |s: &SingleDab| (
        s.erase,
        (s.radius * 37.5).round().max(1.),
        (s.flow * 100.).round(),
        (100. - s.center_weight * 308.).round().clamp(0.,100.),
    );
    let point = |p: &[f32;2]| p.map(|x| (x * 65535.).round() as u16);
    controls(a) == controls(b) && a.points.iter().map(point).eq(b.points.iter().map(point))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn study_embedded_example() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../references/XmpLab-Results/Study-embedded.xmp");
        if !path.exists() {
            return;
        }
        let xml = std::fs::read_to_string(path).unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let paint = doc
            .descendants()
            .find(|n| n.attribute((CRS, "What")) == Some("Mask/Paint"))
            .unwrap();
        let parsed = parse(paint).unwrap();
        assert_eq!(parsed.points, vec![[0.177763, 0.201483]]);
        assert_eq!(parsed.radius, 0.394833);
    }
    #[test]
    fn verify_observed_dabs() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../references/FBMaskTest01/Verify.xmp");
        if !path.exists() {
            return;
        }
        let xml = std::fs::read_to_string(path).unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let paints: Vec<_> = doc
            .descendants()
            .filter(|n| n.attribute((CRS, "What")) == Some("Mask/Paint"))
            .collect();
        assert_eq!(paints.len(), 2);
        let first = parse(paints[0]).unwrap();
        let second = parse(paints[1]).unwrap();
        assert_eq!(first.points.len(), 1);
        assert_eq!(second.points.len(), 1);
        assert!((second.center_weight - 0.16214).abs() < 0.00001);
    }
    #[test]
    fn real_multi_paint_aggregate_preserves_both_strokes() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../references/FBMaskTest01/Verify.xmp");
        if !path.exists() { return; }
        let xml = std::fs::read_to_string(path).unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let aggregate_node = doc.descendants().find(|n|
            n.attribute((CRS, "What")) == Some("Mask/Aggregate") &&
            n.descendants().filter(|p| p.attribute((CRS, "What")) == Some("Mask/Paint")).count() == 2
        ).unwrap();
        let brush = aggregate(aggregate_node).unwrap();
        assert_eq!(brush.points.len(), 1);
        assert_eq!(brush.more.len(), 1);
        assert!((brush.more[0].center_weight - 0.16214).abs() < 0.00001);
    }
    #[test]
    fn camera_raw_erase_preserves_stroke_order() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../references/XmpFourth/EraseArea.xmp");
        if !path.exists() { return; }
        let xml = std::fs::read_to_string(path).unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let aggregate_node = doc.descendants().find(|n|
            n.attribute((CRS, "What")) == Some("Mask/Aggregate") &&
            n.descendants().filter(|p| p.attribute((CRS, "What")) == Some("Mask/Paint")).count() == 3
        ).unwrap();
        let brush = aggregate(aggregate_node).unwrap();
        assert!(!brush.erase && !brush.more[0].erase && brush.more[1].erase);
        assert_eq!(brush.more[1].center_weight, 1.);
        assert!(!write_dabs(&brush.more[1], "c", "r").contains(">h "));
    }
    #[test]
    fn rejects_external_and_unknown_dabs() {
        let xml = r#"<m xmlns:c="http://ns.adobe.com/camera-raw-settings/1.0/" xmlns:r="http://www.w3.org/1999/02/22-rdf-syntax-ns#" c:What="Mask/Paint" c:MaskActive="true" c:MaskBlendMode="0" c:MaskInverted="false" c:MaskValue="1" c:Radius="0.394833" c:Flow="0.5" c:CenterWeight="0"><c:Dabs><r:Seq><r:li>f 0.5000</r:li><r:li>d 0.177763 0.201483</r:li></r:Seq></c:Dabs></m>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let multi = xml.replace(
            "d 0.177763 0.201483</r:li>",
            "d 0.177763 0.201483</r:li><r:li>d 0.2 0.3</r:li>",
        );
        let multi_doc = roxmltree::Document::parse(&multi).unwrap();
        let stroke = parse(multi_doc.root_element()).unwrap();
        assert_eq!(stroke.points.len(), 2);
        assert!(write_dabs(&stroke, "c", "r").contains("d 0.2 0.3"));
        let dab = parse(doc.root_element()).unwrap();
        assert_eq!(dab.points, vec![[0.177763, 0.201483]]);
        for invalid in [
            xml.replace("d 0.177763", "x 0.177763"),
            xml.replace("c:Dabs", "c:External"),
            xml.replace("c:CenterWeight=\"0\"", "c:CenterWeight=\"1\""),
            xml.replace("<c:Dabs>", "<c:Dabs c:Unknown=\"1\">"),
            xml.replace("<r:Seq>", "<r:Seq c:Unknown=\"1\">"),
            xml.replace("<r:Seq>", "<r:Seq>unexpected"),
        ] {
            assert!(parse(roxmltree::Document::parse(&invalid).unwrap().root_element()).is_err());
        }
    }
}
