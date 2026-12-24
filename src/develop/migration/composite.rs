//! Strict recognition of ordered Adobe geometric component lists.
use super::*;
use roxmltree::Node;
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Component {
    pub id: String,
    pub operation: u8,
    pub inverted: bool,
    pub radial: bool,
}

/// Recognize only the Adobe blend combinations witnessed in a real packet.
/// Unknown operations and ambiguous IDs are never silently translated.
pub(super) fn components(item: Node<'_, '_>) -> Result<Vec<Component>> {
    let c = item.children().find(|n| n.has_tag_name((RDF, "Description"))).unwrap_or(item);
    let children: Vec<_> = c.children().filter(|n| n.is_element()).collect();
    if children.len() != 1 || !children[0].has_tag_name((CRS, "CorrectionMasks")) { return Err("Unsupported nested correction data".into()); }
    let masks = c.children().find(|n| n.has_tag_name((CRS, "CorrectionMasks"))).ok_or("Missing correction masks")?;
    if masks.children().filter(|n| n.is_element()).count() != 1 { return Err("Invalid correction mask sequence".into()); }
    let seq = masks.children().find(|n| n.has_tag_name((RDF, "Seq"))).ok_or("Invalid correction mask sequence")?;
    let mut out: Vec<Component> = Vec::new();
    for entry in seq.children().filter(|n| n.is_element()) {
        if !entry.has_tag_name((RDF, "li")) { return Err("Invalid mask component".into()); }
        let m = entry.children().find(|n| n.has_tag_name((RDF, "Description"))).unwrap_or(entry);
        let attr = |name| m.attribute((CRS, name)).ok_or_else(|| format!("Missing {name}"));
        let radial = match attr("What")? { "Mask/Gradient" => false, "Mask/CircularGradient" => true, _ => return Err("Unsupported composite component".into()) };
        let id = attr("MaskSyncID")?;
        if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) || out.iter().any(|c| c.id == id) { return Err("Invalid composite identity".into()); }
        let inversion = match attr("MaskInverted")? { "true" | "True" | "1" => true, "false" | "False" | "0" => false, _ => return Err("Invalid mask inversion".into()) };
        let mode = attr("MaskBlendMode")?;
        let value = attr("MaskValue")?.parse::<f32>().map_err(err)?;
        let (operation, inverted) = match (mode, value, inversion, out.is_empty()) {
            ("0", 1., inv, true) => (0, inv),
            ("0", 1., inv, false) => (1, inv),
            ("1", 0., false, false) => (2, false),
            ("1", 0., true, false) => (3, false),
            _ => return Err("Unsupported composite blend".into()),
        };
        out.push(Component { id: id.into(), operation, inverted, radial });
    }
    if out.len() < 2 { return Err("Not a composite mask".into()); }
    Ok(out)
}

pub(super) fn parse(item: Node<'_, '_>) -> Result<(controls::Gradient, Option<f32>)> {
    let specs = components(item)?;
    if specs.len() > controls::MAX_GRADIENTS { return Err("Too many composite components".into()); }
    let c = item.children().find(|n| n.has_tag_name((RDF, "Description"))).unwrap_or(item);
    let masks = c.children().find(|n| n.has_tag_name((CRS, "CorrectionMasks"))).ok_or("Missing masks")?;
    let seq = masks.children().find(|n| n.has_tag_name((RDF, "Seq"))).ok_or("Missing sequence")?;
    let entries: Vec<_> = seq.children().filter(|n| n.is_element()).collect();
    let attrs = |node: Node<'_, '_>, mask: bool| {
        node.attributes().filter(|a| a.namespace() == Some(CRS))
            .filter(|a| !mask || !matches!(a.name(), "MaskBlendMode" | "MaskValue" | "MaskInverted"))
            .map(|a| format!(" c:{}=\"{}\"", a.name(), super::export::escape(a.value())))
            .collect::<String>()
    };
    let mut parsed = Vec::new();
    let baseline = super::mask_export::fingerprint(item);
    for (spec, entry) in specs.iter().zip(entries) {
        let m = entry.children().find(|n| n.has_tag_name((RDF, "Description"))).unwrap_or(entry);
        if m.children().any(|n| n.is_element()) { return Err("Nested composite component".into()); }
        let xml = format!("<rdf:li xmlns:rdf=\"{RDF}\" xmlns:c=\"{CRS}\"><rdf:Description{}><c:CorrectionMasks><rdf:Seq><rdf:li{} c:MaskBlendMode=\"0\" c:MaskValue=\"1\" c:MaskInverted=\"{}\"/></rdf:Seq></c:CorrectionMasks></rdf:Description></rdf:li>", attrs(c, false), attrs(m, true), spec.inverted);
        let doc = roxmltree::Document::parse(&xml).map_err(err)?;
        let (mut g, ratio) = super::gradients::parse_layer(doc.root_element(), "MaskGroupBasedCorrections")?;
        g.baseline = Some(baseline.clone());
        g.component_ratio = ratio;
        if spec.operation != 0 { g.name = m.attribute((CRS, "MaskName")).map(str::to_owned); }
        parsed.push((spec.operation, g));
    }
    let (_, mut root) = parsed.remove(0);
    let ratio = root.component_ratio.take();
    root.components = parsed;
    Ok((root, ratio))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn genuine_geometric_composite_imports_order_and_ids() {
        let Some(root) = std::env::var_os("FASTBRIDGE_COMPOSITE_PHOTO") else { return };
        let path = std::path::PathBuf::from(root);
        let xml = std::fs::read_to_string(path.with_extension("xmp")).unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let item = doc.descendants().find(|n| n.has_tag_name((RDF, "li")) && n.descendants().any(|d| d.attribute((CRS, "CorrectionName")) == Some("Oval"))).unwrap();
        let source = components(item).unwrap();
        assert_eq!(source.iter().map(|c| c.operation).collect::<Vec<_>>(), [0,3,1,2]);
        let candidate = super::super::inspect(&path, &mut HashMap::new()).unwrap();
        assert!(candidate.data.exact.is_none());
        let recipe = candidate.data.recipe().unwrap();
        let (groups, skipped) = controls::export_gradients(&recipe.advanced, super::super::gradients::aspect(&path));
        assert!(skipped.is_empty(), "{skipped:?}");
        let oval = groups.iter().find(|g| g.name == "Oval").unwrap();
        assert_eq!(oval.component_id.as_deref(), Some(source[0].id.as_str()));
        assert_eq!(oval.components.iter().map(|(op, _)| *op).collect::<Vec<_>>(), [3,1,2]);
        assert_eq!(oval.components.iter().map(|(_, g)| g.name.as_str()).collect::<Vec<_>>(), ["Linear Gradient 1", "Radial Gradient 1", "Radial Gradient 2"]);
        for ((_, actual), expected) in oval.components.iter().zip(source.iter().skip(1)) { assert_eq!(actual.component_id.as_deref(), Some(expected.id.as_str())); }
    }
}
