//! Bounded descriptions only: binary selection data is never opened or decoded.
use super::CRS;
use std::path::Path;
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(80).collect()
}
fn companion(photo: &Path) -> &'static str {
    let lower = photo.with_extension("acr");
    let upper = photo.with_extension("ACR");
    if lower.is_file() || upper.is_file() {
        ".acr companion available"
    } else {
        ".acr companion not found"
    }
}
pub(super) fn describe(doc: &roxmltree::Document<'_>, photo: &Path) -> Vec<String> {
    let binary_status = std::cell::LazyCell::new(|| companion(photo));
    let mut out = Vec::new();
    for group in doc
        .descendants()
        .filter(|n| n.has_tag_name((CRS, "MaskGroupBasedCorrections")))
        .take(32)
    {
        for (i, li) in group
            .children()
            .filter(|n| n.has_tag_name((RDF, "Seq")))
            .flat_map(|s| s.children().filter(|n| n.has_tag_name((RDF, "li"))))
            .take(128)
            .enumerate()
        {
            if out.len() >= 128 {
                out.push("Additional mask groups omitted from report".into());
                return out;
            }
            let Some(correction) = li
                .descendants()
                .find(|n| n.attribute((CRS, "What")) == Some("Correction"))
            else {
                continue;
            };
            let name = clean(
                correction
                    .attribute((CRS, "CorrectionName"))
                    .unwrap_or("Unnamed mask"),
            );
            let mut parts = Vec::new();
            for (component_index, n) in correction
                .descendants()
                .filter(|n| {
                    n.attribute((CRS, "What"))
                        .is_some_and(|v| v.starts_with("Mask/"))
                })
                .take(17)
                .enumerate()
            {
                if component_index == 16 {
                    parts.push("additional components omitted".into());
                    break;
                }
                let kind = n.attribute((CRS, "What")).unwrap_or("");
                if kind == "Mask/Aggregate" {
                    continue;
                }
                let op = match n.attribute((CRS, "MaskBlendMode")) {
                    Some("0") | None => "add",
                    Some("1")
                        if matches!(n.attribute((CRS, "MaskInverted")), Some("true" | "True")) =>
                    {
                        "intersect"
                    }
                    Some("1") => "subtract",

                    _ => "other blend mode",
                };
                let detail = match kind {
                    "Mask/Gradient" => "linear gradient".to_owned(),
                    "Mask/CircularGradient" => "radial gradient".to_owned(),
                    "Mask/Paint" | "Mask/Brush" => {
                        if n.descendants().any(|d| d.has_tag_name((CRS, "Dabs"))) {
                            "brush (embedded dabs)".into()
                        } else if n.descendants().flat_map(|d| d.attributes()).any(|a| {
                            a.namespace() == Some(CRS)
                                && a.name().to_ascii_lowercase().contains("reference")
                                && !a.value().is_empty()
                        }) {
                            "brush (external reference present; data unavailable)".into()
                        } else {
                            "brush (no embedded dabs; external data may be referenced)".into()
                        }
                    }
                    "Mask/RangeMask" => {
                        let typ = n.descendants().find_map(|d| d.attribute((CRS, "Type")));
                        match typ {
                            Some("1") => "color range",
                            Some("2") => "luminance range",
                            _ => "range mask",
                        }
                        .into()
                    }
                    "Mask/Image" => "Adobe image selection (unavailable in FastBridge)".into(),
                    _ => format!("{} (unsupported)", clean(kind)),
                };
                parts.push(format!("{op} {detail}"));
            }
            if !parts.is_empty() {
                let binary = parts
                    .iter()
                    .any(|p| p.contains("brush") || p.contains("image selection"));
                out.push(format!("Mask {} ‘{}’ · {}{}", i+1, name, parts.join(", "), if binary { format!(" · {}", *binary_status) } else { String::new() }));
            }
        }
    }
    if !out.is_empty() {
        out.push("Unsupported masks stay in the original XMP. FastBridge skips them when rendering.".into());
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_study_when_present() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../references/XmpLab-Results/Study-embedded.xmp");
        let Ok(xml) = std::fs::read_to_string(path) else {
            return;
        };
        let text = describe(&roxmltree::Document::parse(&xml).unwrap(), Path::new("study.jpg")).join(" ");
        assert!(
            text.contains("Brush")
                && text.contains("embedded dabs")
                && text.contains("color range")
        );
    }
    #[test]
    fn describes_components_without_reading_binary() {
        let xml = format!(
            "<r xmlns:c='{CRS}' xmlns:rdf='{RDF}'><c:MaskGroupBasedCorrections><rdf:Seq><rdf:li><rdf:Description c:What='Correction' c:CorrectionName='Sky'><c:CorrectionMasks><rdf:Seq><rdf:li c:What='Mask/Image' c:MaskBlendMode='1'/><rdf:li c:What='Mask/Paint' c:MaskBlendMode='1' c:MaskInverted='true'><c:Dabs/></rdf:li></rdf:Seq></c:CorrectionMasks></rdf:Description></rdf:li></rdf:Seq></c:MaskGroupBasedCorrections></r>"
        );
        let report = describe(&roxmltree::Document::parse(&xml).unwrap(), Path::new("missing.nef")).join(" ");
        assert!(
            report.contains("Sky")
                && report.contains("subtract Adobe image selection")
                && report.contains("intersect brush (embedded dabs)")
                && report.contains("companion not found")
        );
    }
}
