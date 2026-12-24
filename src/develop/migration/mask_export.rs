//! Conservative projection of supported procedural masks into Camera Raw XMP.
use super::export::{canonical, escape, global, open_end};
use super::*;
use serde::{Deserialize, Serialize};

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Managed {
    layer: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    children: Vec<u64>,
    correction: String,
    component: String,
    signature: String,
}

pub(super) fn fingerprint(n: roxmltree::Node<'_, '_>) -> String {
    let mut s = String::new();
    canonical(n, &mut s);
    let mut h = [14695981039346656037u64, 7809847782465536322u64];
    for b in s.bytes() {
        h[0] = (h[0] ^ b as u64).wrapping_mul(1099511628211);
        h[1] = (h[1] ^ b as u64).wrapping_mul(14029467366897019727);
    }
    format!("{:016X}{:016X}", h[0], h[1])
}
fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())
}
fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let n = NEXT.fetch_add(1, Ordering::Relaxed) as u128;
    format!(
        "{:032X}",
        t ^ (n << 64) ^ ((std::process::id() as u128) << 32)
    )
}
fn aspect(path: Option<&Path>) -> Option<f32> {
    path.and_then(super::gradients::aspect)
}
fn eligible(
    recipe: &Recipe,
    path: Option<&Path>,
) -> (Vec<controls::ExportGradient>, Vec<(u64, String)>) {
    let frame = if controls::requires_frame(&recipe.advanced) {
        aspect(path)
    } else {
        None
    };
    let (mut projected, mut native_only) = controls::export_gradients(&recipe.advanced, frame);
    projected.retain(|g| {
        let geometric = |m: &controls::ExportGradient| {
            !m.luminance && m.color_refine.is_none() && m.brush.is_none()
        };
        let supported = g.components.is_empty()
            || (geometric(g)
                && g.components.iter().all(|(op, child)| {
                    (1..=3).contains(op)
                        && geometric(child)
                        && !child.hidden
                        && child.components.is_empty()
                }));
        if !supported {
            native_only.push((
                g.id,
                "Only enabled geometric components can be combined in Adobe XMP".into(),
            ));
        }
        supported
    });
    if !projected.is_empty()
        && path.is_some_and(|p| !matches!(crate::decode::migration_header(p), Some((0, _))))
    {
        native_only.extend(
            projected
                .drain(..)
                .map(|g| (g.id, "Unknown or unsupported image orientation".into())),
        );
    }
    (projected, native_only)
}
pub(crate) fn mask_projection(recipe: &Recipe, path: Option<&Path>) -> (usize, Vec<(u64, String)>) {
    let (projected, native_only) = eligible(recipe, path);
    (projected.len(), native_only)
}
fn render(g: &controls::ExportGradient, c: &str, m: &str, crs: &str, rdf: &str) -> String {
    let name = escape(if g.name.is_empty() {
        if g.brush.is_some() {
            "Brush"
        } else if g.luminance {
            "Luminance Range"
        } else if g.color_refine.is_some() {
            "Color Range"
        } else if g.radial_bounds.is_some() {
            "Radial Gradient"
        } else {
            "Linear Gradient"
        }
    } else {
        &g.name
    });
    let [contrast, highlights, shadows, temp, tint] = g.light;
    let mut out = format!(
        "<{rdf}:li xmlns:{rdf}=\"{RDF}\" xmlns:{crs}=\"{CRS}\"><{rdf}:Description {crs}:What=\"Correction\" {crs}:CorrectionAmount=\"{}\" {crs}:CorrectionActive=\"{}\" {crs}:CorrectionName=\"{name}\" {crs}:CorrectionSyncID=\"{c}\" {crs}:LocalExposure2012=\"{}\" {crs}:LocalSaturation=\"{}\" {crs}:LocalContrast2012=\"{}\" {crs}:LocalHighlights2012=\"{}\" {crs}:LocalShadows2012=\"{}\" {crs}:LocalTemperature=\"{}\" {crs}:LocalTint=\"{}\" {crs}:LocalCurveRefineSaturation=\"100\"><{crs}:CorrectionMasks><{rdf}:Seq>",
        g.amount as f32 / 100.,
        !g.hidden,
        g.exposure as f32 / 400.,
        g.saturation as f32 / 100.,
        contrast as f32 / 100.,
        highlights as f32 / 100.,
        shadows as f32 / 100.,
        temp as f32 / 100.,
        tint as f32 / 100.
    );
    render_component(&mut out, g, m, 0, crs, rdf);
    for (op, child) in &g.components {
        let id = child.component_id.clone().unwrap_or_else(new_id);
        render_component(&mut out, child, &id, *op, crs, rdf);
    }
    out.push_str(&format!(
        "</{rdf}:Seq></{crs}:CorrectionMasks></{rdf}:Description></{rdf}:li>"
    ));
    out
}
fn render_component(
    out: &mut String,
    g: &controls::ExportGradient,
    m: &str,
    operation: u8,
    crs: &str,
    rdf: &str,
) {
    let inverted = g.invert ^ (operation == 3);
    let blend = u8::from(operation >= 2);
    let value = 1 - blend;
    let name = escape(if !g.name.is_empty() {
        &g.name
    } else if g.brush.is_some() {
        "Brush"
    } else if g.luminance {
        "Luminance Range"
    } else if g.color_refine.is_some() {
        "Color Range"
    } else if g.radial_bounds.is_some() {
        "Radial Gradient"
    } else {
        "Linear Gradient"
    });
    out.push_str(&format!(r#"<{rdf}:li><{rdf}:Description {crs}:MaskActive="true" {crs}:MaskName="{name}" {crs}:MaskBlendMode="{blend}" {crs}:MaskInverted="{inverted}" {crs}:MaskSyncID="{m}" {crs}:MaskValue="{value}""#));
    if let Some(b) = &g.brush {
        out.push_str(&format!(
            r#" {crs}:What="Mask/Aggregate"><{crs}:Masks><{rdf}:Seq>"#
        ));
        for stroke in std::iter::once(b).chain(b.more.iter()) {
            let paint = new_id();
            out.push_str(&format!(r#"<{rdf}:li><{rdf}:Description {crs}:What="Mask/Paint" {crs}:MaskActive="true" {crs}:MaskBlendMode="0" {crs}:MaskInverted="false" {crs}:MaskSyncID="{paint}" {crs}:MaskValue="{}" {crs}:Radius="{}" {crs}:Flow="{}" {crs}:CenterWeight="{}">"#, if stroke.erase { 0 } else { 1 }, stroke.radius, stroke.flow, stroke.center_weight));
            out.push_str(&super::brush_xml::write_dabs(stroke, crs, rdf));
            out.push_str(&format!("</{rdf}:Description></{rdf}:li>"));
        }
        out.push_str(&format!(
            "</{rdf}:Seq></{crs}:Masks></{rdf}:Description></{rdf}:li>"
        ));
        return;
    } else if let Some(band) = g.luminance_band {
        let values = band.map(|v| format!("{:.6}", v as f32 / 100.)).join(" ");
        out.push_str(&format!(r#" {crs}:What="Mask/RangeMask"><{crs}:CorrectionRangeMask {crs}:Version="4" {crs}:Type="2" {crs}:Invert="false" {crs}:SampleType="0" {crs}:LumRange="{values}"/></{rdf}:Description></{rdf}:li>"#));
        return;
    } else if let Some([l, t, r, b]) = g.radial_bounds {
        out.push_str(&format!(" {crs}:What=\"Mask/CircularGradient\" {crs}:Left=\"{l}\" {crs}:Top=\"{t}\" {crs}:Right=\"{r}\" {crs}:Bottom=\"{b}\" {crs}:Angle=\"{}\" {crs}:Midpoint=\"50\" {crs}:Roundness=\"0\" {crs}:Feather=\"{}\" {crs}:Flipped=\"{}\" {crs}:Version=\"2\"", g.radial_angle, g.feather, !inverted));
    } else {
        let [[fx, fy], [zx, zy]] = g.points;
        out.push_str(&format!(" {crs}:What=\"Mask/Gradient\" {crs}:FullX=\"{fx}\" {crs}:FullY=\"{fy}\" {crs}:ZeroX=\"{zx}\" {crs}:ZeroY=\"{zy}\""));
    }
    out.push_str(&format!("/></{rdf}:li>"));
}

// Update only supported attributes on a proven, unchanged imported correction.
// The original item and any unrelated fields remain in place.
fn patch_imported(
    xml: &str,
    item: roxmltree::Node<'_, '_>,
    g: &controls::ExportGradient,
    c: &str,
    m: &str,
    crs: &str,
    rdf: &str,
) -> Result<String> {
    let mut resolved = g.clone();
    if !g.components.is_empty() || (g.brush.is_none() && !g.luminance && g.color_refine.is_none()) {
        let ids: Vec<_> = item
            .descendants()
            .filter_map(|n| n.attribute((CRS, "MaskSyncID")))
            .collect();
        if ids.len() != 1 + g.components.len() || ids.first() != Some(&m) {
            return Err("Adobe component count changed. Preserve the original and export to a separate copy.".into());
        }
        for (i, (_, child)) in resolved.components.iter_mut().enumerate() {
            let id = ids[i + 1];
            if !valid_id(id)
                || ids[..=i].contains(&id)
                || child
                    .component_id
                    .as_deref()
                    .is_some_and(|existing| existing != id)
            {
                return Err(
                    "Adobe components were reordered or have conflicting identities".into(),
                );
            }
            child.component_id = Some(id.to_owned());
        }
    }
    let g = &resolved;
    let generated = format!(
        "<root xmlns:{crs}=\"{CRS}\" xmlns:{rdf}=\"{RDF}\">{}</root>",
        render(g, c, m, crs, rdf)
    );
    let fresh = roxmltree::Document::parse(&generated).map_err(err)?;
    let mut changes = Vec::new();
    for (field, id) in
        [("CorrectionSyncID", c), ("MaskSyncID", m)]
            .into_iter()
            .chain(g.components.iter().filter_map(|(_, child)| {
                child.component_id.as_deref().map(|id| ("MaskSyncID", id))
            }))
    {
        if (g.luminance || g.color_refine.is_some()) && field == "MaskSyncID" {
            continue;
        }
        let originals: Vec<_> = item
            .descendants()
            .filter(|n| n.attribute((CRS, field)) == Some(id))
            .collect();
        let original = match originals.as_slice() {
            [n] => *n,
            _ => return Err("Imported Adobe mask identity is ambiguous".into()),
        };
        let desired = fresh
            .descendants()
            .find(|n| n.attribute((CRS, field)) == Some(id))
            .ok_or("Generated mask missing identity")?;
        let pairs: Vec<_> = if field == "MaskSyncID" && g.brush.is_some() {
            let paints: Vec<_> = original
                .descendants()
                .filter(|n| n.attribute((CRS, "What")) == Some("Mask/Paint"))
                .collect();
            let generated: Vec<_> = desired
                .descendants()
                .filter(|n| n.attribute((CRS, "What")) == Some("Mask/Paint"))
                .collect();
            if paints.is_empty() || paints.len() != generated.len() {
                return Err(
                    "Changing the number of imported brush strokes requires a separate copy".into(),
                );
            }
            paints.into_iter().zip(generated).collect()
        } else {
            vec![(original, desired)]
        };
        for (original, desired) in pairs {
            // Preserve the exact Adobe dab sequence on a local slider-only change.
            if field == "MaskSyncID" && g.brush.is_some() {
                let old = super::brush_xml::parse(original).map_err(str::to_owned)?;
                let new = super::brush_xml::parse(desired).map_err(str::to_owned)?;
                if super::brush_xml::same_stroke(&old, &new) {
                    continue;
                }
            }
            if field == "MaskSyncID"
                && original.attribute((CRS, "What")) != desired.attribute((CRS, "What"))
            {
                return Err("Changing the Adobe mask type requires a separate copy".into());
            }
            let mut prefix = "fbmask".to_owned();
            while original
                .lookup_namespace_uri(Some(&prefix))
                .is_some_and(|uri| uri != CRS)
            {
                prefix.push('x');
            }
            let mut added = String::new();
            for attr in desired.attributes().filter(|a| a.namespace() == Some(CRS)) {
                if matches!(attr.name(), "CorrectionSyncID" | "MaskSyncID" | "MaskName") {
                    continue;
                }
                if let Some(old) = original
                    .attributes()
                    .find(|a| a.namespace() == Some(CRS) && a.name() == attr.name())
                {
                    if old.value() != attr.value() {
                        changes.push((
                            old.range_value(),
                            escape(attr.value()).replace('\'', "&apos;"),
                        ));
                    }
                } else {
                    added.push_str(&format!(
                        " {prefix}:{}=\"{}\"",
                        attr.name(),
                        escape(attr.value())
                    ));
                }
            }
            if field == "MaskSyncID" && g.brush.is_some() {
                let nodes: Vec<_> = original
                    .children()
                    .filter(|n| n.has_tag_name((CRS, "Dabs")))
                    .collect();
                let desired_dabs: Vec<_> = desired
                    .children()
                    .filter(|n| n.has_tag_name((CRS, "Dabs")))
                    .collect();
                if nodes.len() != 1 || desired_dabs.len() != 1 {
                    return Err("Imported brush dabs are ambiguous".into());
                }
                let mut dabs = generated[desired_dabs[0].range()].to_owned();
                let end = open_end(&dabs, 0)?;
                dabs.insert_str(end, &format!(" xmlns:{crs}=\"{CRS}\" xmlns:{rdf}=\"{RDF}\""));
                changes.push((nodes[0].range(), dabs));
            }
            if !added.is_empty() {
                if original.lookup_namespace_uri(Some(&prefix)) != Some(CRS) {
                    added.insert_str(0, &format!(" xmlns:{prefix}=\"{CRS}\""));
                }
                let pos = open_end(xml, original.range().start)?;
                changes.push((pos..pos, added));
            }
        }
    }
    if let Some(band) = g.luminance_band {
        let components: Vec<_> = item
            .descendants()
            .filter(|n| n.attribute((CRS, "MaskSyncID")) == Some(m))
            .collect();
        let component = match components.as_slice() {
            [n] => *n,
            _ => return Err("Imported luminance mask identity is ambiguous".into()),
        };
        let ranges: Vec<_> = component
            .children()
            .filter(|n| {
                n.has_tag_name((CRS, "CorrectionRangeMask"))
                    && n.attribute((CRS, "Type")) == Some("2")
            })
            .collect();
        let range = match ranges.as_slice() {
            [n] => *n,
            _ => return Err("Imported luminance range is ambiguous".into()),
        };
        let old = range
            .attributes()
            .find(|a| a.namespace() == Some(CRS) && a.name() == "LumRange")
            .ok_or("Missing luminance range")?;
        let value = band.map(|v| format!("{:.6}", v as f32 / 100.)).join(" ");
        // Compare with the packet being patched. An editor can move a handle,
        // save, and return it to its original position in the same session.
        let current = old
            .value()
            .split_whitespace()
            .map(|x| {
                x.parse::<f32>()
                    .ok()
                    .filter(|v| (0.0..=1.0).contains(v))
                    .map(|v| (v * 100.).round() as u8)
            })
            .collect::<Option<Vec<_>>>()
            .ok_or("Invalid existing Adobe luminance bounds")?;
        if current.len() != 4 {
            return Err("Invalid Adobe luminance bound count".into());
        }
        if current != band {
            changes.push((old.range_value(), value));
        }
        if let Some(old) = component
            .attributes()
            .find(|a| a.namespace() == Some(CRS) && a.name() == "MaskInverted")
        {
            let value = g.invert.to_string();
            if old.value() != value {
                changes.push((old.range_value(), value));
            }
        } else if g.invert {
            let pos = open_end(xml, component.range().start)?;
            let mut prefix = "fbmask".to_owned();
            while component.lookup_namespace_uri(Some(&prefix)).is_some_and(|uri| uri != CRS) {
                prefix.push('x');
            }
            let declaration = if component.lookup_namespace_uri(Some(&prefix)) == Some(CRS) {
                String::new()
            } else { format!(" xmlns:{prefix}=\"{CRS}\"") };
            changes.push((pos..pos, format!("{declaration} {prefix}:MaskInverted=\"true\"")));
        }
    }
    if let Some(refine) = g.color_refine {
        let components: Vec<_> = item
            .descendants()
            .filter(|n| n.attribute((CRS, "MaskSyncID")) == Some(m))
            .collect();
        let component = match components.as_slice() {
            [n] => *n,
            _ => return Err("Imported color mask identity is ambiguous".into()),
        };
        let ranges: Vec<_> = component
            .descendants()
            .filter(|n| {
                n.attribute((CRS, "Type")) == Some("1")
                    && n.attribute((CRS, "ColorAmount")).is_some()
            })
            .collect();
        let range = match ranges.as_slice() {
            [n] => *n,
            _ => return Err("Imported color range is ambiguous".into()),
        };
        let old = range
            .attributes()
            .find(|a| a.namespace() == Some(CRS) && a.name() == "ColorAmount")
            .ok_or("Missing color refinement")?;
        let value = format!("{:.6}", (refine.saturating_sub(1)) as f32 / 99.);
        if old.value() != value {
            changes.push((old.range_value(), value));
        }
    }
    changes.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let range = item.range();
    let mut out = xml[range.clone()].to_owned();
    for (r, v) in changes {
        out.replace_range(r.start - range.start..r.end - range.start, &v);
    }
    Ok(out)
}

pub(super) fn merge(
    xml: &str,
    recipe: &Recipe,
    path: Option<&Path>,
    old: &[Managed],
    stale: bool,
) -> Result<(String, Vec<Managed>)> {
    if old.len() > 128
        || old.iter().any(|r| {
            r.layer == 0
                || !valid_id(&r.correction)
                || !valid_id(&r.component)
                || !valid_id(&r.signature)
        })
    {
        return Err("Invalid managed Adobe mask identities".into());
    }
    if old.iter().enumerate().any(|(i, r)| {
        old[..i].iter().any(|p| {
            p.layer == r.layer || p.correction == r.correction || p.component == r.component
        })
    }) {
        return Err("Duplicate managed Adobe mask identities".into());
    }
    let (layers, skipped) = eligible(recipe, path);
    let doc = roxmltree::Document::parse(xml).map_err(err)?;
    let first = doc
        .descendants()
        .find(|n| global(*n))
        .ok_or("No global RDF description")?;
    let prefix = |uri| {
        first
            .namespaces()
            .find(|n| n.uri() == uri && n.name().is_some())
            .and_then(|n| n.name())
            .map(str::to_owned)
            .ok_or("Missing XMP namespace")
    };
    let crs = prefix(CRS)?;
    let rdf = prefix(RDF)?;
    let containers: Vec<_> = doc
        .descendants()
        .filter(|n| global(*n))
        .flat_map(|n| {
            n.children()
                .filter(|c| c.has_tag_name((CRS, "MaskGroupBasedCorrections")))
        })
        .collect();
    if containers.len() > 1 {
        return Err("Repeated Adobe mask lists cannot be safely updated".into());
    }
    let seq = containers
        .first()
        .and_then(|n| n.children().find(|c| c.has_tag_name((RDF, "Seq"))));
    if !containers.is_empty() && seq.is_none() && (!layers.is_empty() || !old.is_empty()) {
        return Err("Unsupported Adobe mask list structure".into());
    }
    let mut edits = Vec::new();
    let mut pending = String::new();
    let mut records = Vec::new();
    let items: Vec<_> = seq
        .map(|s| s.children().filter(|n| n.is_element()).collect())
        .unwrap_or_default();
    for rec in old {
        let matched: Vec<_> = items
            .iter()
            .copied()
            .filter(|n| {
                n.descendants().any(|d| {
                    d.attribute((CRS, "CorrectionSyncID")) == Some(rec.correction.as_str())
                })
            })
            .collect();
        if matched.len() != 1 {
            return Err("Adobe mask changed outside FastBridge; reimport before saving".into());
        }
        let current = fingerprint(matched[0]);
        let replacement = layers
            .iter()
            .find(|g| g.correction_id.as_deref() == Some(rec.correction.as_str()))
            .or_else(|| {
                layers
                    .iter()
                    .find(|g| g.id == rec.layer && g.correction_id.is_none())
            });
        if replacement.is_none() && stale && !skipped.iter().any(|(id, _)| *id == rec.layer) {
            return Err(
                "Adobe settings changed while a managed mask is absent; reimport before saving"
                    .into(),
            );
        }
        if stale && replacement.is_some_and(|g| g.correction_id.is_none()) {
            return Err("Adobe settings changed and the mask identity cannot be verified; reimport before saving".into());
        }
        if current != rec.signature
            && !replacement.is_some_and(|g| {
                g.correction_id.as_deref() == Some(rec.correction.as_str())
                    && g.component_id.as_deref() == Some(rec.component.as_str())
                    && g.baseline.as_deref() == Some(current.as_str())
            })
        {
            return Err("Adobe mask changed outside FastBridge; reimport before saving".into());
        }
        if skipped.iter().any(|(id, _)| *id == rec.layer) {
            records.push(rec.clone());
            continue;
        }
        if replacement.is_some_and(|g| {
            g.correction_id
                .as_ref()
                .is_some_and(|id| id != &rec.correction)
        }) {
            return Err("Mask identity changed; reimport before saving".into());
        }
        if replacement.is_some_and(|g| {
            g.correction_id.is_none()
                && !g
                    .components
                    .iter()
                    .map(|(_, child)| child.id)
                    .eq(rec.children.iter().copied())
        }) {
            return Err("Component order changed. Reimport before updating this Adobe mask".into());
        }
        let value = if let Some(g) = replacement {
            patch_imported(
                xml,
                matched[0],
                g,
                &rec.correction,
                &rec.component,
                &crs,
                &rdf,
            )?
        } else {
            String::new()
        };
        edits.push((matched[0].range(), value));
        if let Some(g) = replacement {
            let mut updated = rec.clone();
            updated.layer = g.id;
            updated.children = g.components.iter().map(|(_, child)| child.id).collect();
            records.push(updated);
        }
    }
    for g in &layers {
        if records
            .iter()
            .any(|r| r.layer == g.id || g.correction_id.as_deref() == Some(r.correction.as_str()))
        {
            continue;
        }
        if let Some(c) = &g.correction_id {
            let m = g
                .component_id
                .as_ref()
                .ok_or("Imported mask lacks component identity")?;
            let baseline = g
                .baseline
                .as_ref()
                .ok_or("Imported mask lacks a safe baseline")?;
            if !valid_id(c) || !valid_id(m) || !valid_id(baseline) {
                return Err("Invalid imported mask identity".into());
            }
            let matched: Vec<_> = items
                .iter()
                .copied()
                .filter(|n| {
                    n.descendants()
                        .any(|d| d.attribute((CRS, "CorrectionSyncID")) == Some(c.as_str()))
                })
                .collect();
            if matched.len() != 1 || fingerprint(matched[0]) != *baseline {
                return Err(
                    "Imported Adobe mask changed outside FastBridge; reimport before saving".into(),
                );
            }
            let value = patch_imported(xml, matched[0], g, c, m, &crs, &rdf)?;
            edits.push((matched[0].range(), value));
            records.push(Managed {
                layer: g.id,
                children: g.components.iter().map(|(_, child)| child.id).collect(),
                correction: c.clone(),
                component: m.clone(),
                signature: String::new(),
            });
            continue;
        }
        let c = new_id();
        let m = new_id();
        pending.push_str(&render(g, &c, &m, &crs, &rdf));
        records.push(Managed {
            layer: g.id,
            children: g.components.iter().map(|(_, child)| child.id).collect(),
            correction: c,
            component: m,
            signature: String::new(),
        });
    }
    if !pending.is_empty() {
        if let Some(s) = seq {
            let end = open_end(xml, s.range().start)?;
            if xml.as_bytes().get(end) == Some(&b'/') {
                let tag = xml[s.range().start + 1..]
                    .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
                    .next()
                    .ok_or("Invalid list")?;
                edits.push((end..end + 2, format!(">{pending}</{tag}>")));
            } else {
                let close = s.range().start + xml[s.range()].rfind('<').ok_or("Invalid list")?;
                edits.push((close..close, pending));
            }
        } else {
            let close =
                first.range().start + xml[first.range()].rfind('<').ok_or("Invalid description")?;
            edits.push((close..close, format!("<{crs}:MaskGroupBasedCorrections><{rdf}:Seq>{pending}</{rdf}:Seq></{crs}:MaskGroupBasedCorrections>")));
        }
    }
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let mut out = xml.to_owned();
    for (r, v) in edits {
        out.replace_range(r, &v);
    }
    let parsed = roxmltree::Document::parse(&out).map_err(err)?;
    // Only the active photo's mask list owns managed identities. Snapshots can
    // legitimately contain the same IDs with a different historical state.
    let active_lists: Vec<_> = parsed.descendants().filter(|n| global(*n))
        .flat_map(|n| n.children().filter(|c| c.has_tag_name((CRS, "MaskGroupBasedCorrections"))))
        .collect();
    if active_lists.len() > 1 { return Err("Repeated Adobe mask lists cannot be safely updated".into()); }
    let active = active_lists.first().and_then(|n| n.children().find(|c| c.has_tag_name((RDF, "Seq"))));
    for rec in &mut records {
        let matching: Vec<_> = active.into_iter().flat_map(|s| s.children())
            .filter(|n| n.has_tag_name((RDF, "li")) && n.children().any(|d|
                d.attribute((CRS, "CorrectionSyncID")) == Some(rec.correction.as_str())))
            .collect();
        if matching.len() != 1 { return Err("Managed mask missing or duplicated after update".into()); }
        rec.signature = fingerprint(matching[0]);
    }
    Ok((out, records))
}

#[cfg(test)]
mod tests {
    fn write_new(path: impl AsRef<std::path::Path>, data: impl AsRef<[u8]>) -> std::io::Result<()> {
        use std::io::Write;
        std::fs::OpenOptions::new().write(true).create_new(true).open(path)?.write_all(data.as_ref())
    }
    use super::super::export::merge_develop;
    use super::super::tests::packet;
    use super::*;
    fn gradient(exposure: i16, name: &str) -> controls::Gradient {
        controls::Gradient {
            components: Vec::new(),
            component_ratio: None,
            color: None,
            brush: None,
            points: [[0.2, 0.1], [0.2, 0.9]],
            axis: None,
            radial_angle: 0.,
            luminance: None,
            invert: false,
            feather: 100,
            hidden: false,
            amount: 100,
            exposure,
            saturation: 0,
            light: [0; 5],
            name: Some(name.into()),
            correction_id: None,
            component_id: None,
            baseline: None,
        }
    }
    fn recipe(layers: &[controls::Gradient]) -> Recipe {
        let mut r = Recipe::default();
        controls::gradients(&mut r.advanced, layers);
        r
    }
    fn imported(xml: &str) -> Recipe {
        let mut s = parse(xml).unwrap();
        s.exact = None;
        s.gradients
            .finish(Some(1.), &mut s.camera.summary, &mut s.report);
        s.recipe().unwrap()
    }
    #[test]
    fn range_adjustment_preserves_selection_and_other_masks() {
        let selection = "<c:CorrectionRangeMask c:Version='4' c:Type='2' c:Invert='false' c:SampleType='0' c:LumRange='0.633676 0.883676 1.000000 1.000000'/>";
        let xml = packet(
            "",
            &format!(
                "<c:MaskGroupBasedCorrections><rdf:Seq><rdf:li><rdf:Description c:What='Correction' c:CorrectionSyncID='AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA'><c:CorrectionMasks><rdf:Seq><rdf:li><rdf:Description c:What='Mask/RangeMask' c:MaskValue='1' c:MaskSyncID='BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB'>{selection}</rdf:Description></rdf:li></rdf:Seq></c:CorrectionMasks></rdf:Description></rdf:li></rdf:Seq></c:MaskGroupBasedCorrections>"
            ),
        );
        let mut packets = vec![xml];
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../references/XmpLab-Results/Study-embedded.xmp");
        if let Ok(study) = std::fs::read_to_string(path) {
            // Use the real correction list alone. The JPEG itself is already rendered.
            let doc = roxmltree::Document::parse(&study).unwrap();
            let group = doc
                .descendants()
                .find(|n| n.has_tag_name((CRS, "MaskGroupBasedCorrections")))
                .unwrap();
            packets.push(packet("", &study[group.range()]).replacen(
                "<rdf:Description",
                &format!("<rdf:Description xmlns:crs='{CRS}'"),
                1,
            ));
        }
        for xml in packets {
            let mut s = parse(&xml).unwrap();
            s.gradients
                .finish(Some(1.), &mut s.camera.summary, &mut s.report);
            assert_eq!(s.gradients.ready.len(), 1, "{:?}", s.report);
            let mut layers = s.gradients.ready;
            assert_eq!(layers[0].luminance, Some([63, 88, 100, 100]));
            layers[0].exposure = 100;
            let r = recipe(&layers);
            let updated = merge_develop(&xml, &r).unwrap();
            let again = merge_develop(&updated, &r).unwrap();
            let original = roxmltree::Document::parse(&xml).unwrap();
            for masks in original
                .descendants()
                .filter(|n| n.has_tag_name((CRS, "CorrectionMasks")))
            {
                assert!(again.contains(&xml[masks.range()]));
            }
            let readback = imported(&again);
            assert_eq!(
                controls::export_gradients(&readback.advanced, None).0[0].exposure,
                100
            );
        }
    }
    #[test]
    fn lightroom_fourth_return() {
        let Some(dir) = std::env::var_os("FASTBRIDGE_FOURTH_LAB") else {
            return;
        };
        let path = Path::new(&dir).join("Lightroom.NEF");
        let data = super::super::inspect(&path, &mut HashMap::new())
            .unwrap()
            .data;
        assert!(data.exact.is_none());
        let mut layers = data.gradients.ready.clone();
        assert_eq!(layers.len(), 2, "{:?}", data.report);
        let b = layers.iter().find(|g| g.brush.is_some()).unwrap();
        assert!((-110..=-107).contains(&b.exposure));
        assert!(b.brush.as_ref().unwrap().more[1].erase);
        let l = layers.iter_mut().find(|g| g.luminance.is_some()).unwrap();
        assert_eq!(l.luminance, Some([40, 60, 90, 100]));
        l.luminance = Some([30, 60, 90, 100]);
        let xml = std::fs::read_to_string(path.with_extension("xmp")).unwrap();
        let mut edited = data.recipe().unwrap();
        controls::gradients(&mut edited.advanced, &layers);
        let out = super::super::export::merge_develop_for_photo(&xml, &edited, &path).unwrap();
        let doc = roxmltree::Document::parse(&out).unwrap();
        for (k, v) in [
            ("Exposure2012", "0.75"),
            ("SaturationAdjustmentBlue", "-25"),
            ("ColorGradeMidtoneHue", "230"),
            ("ColorGradeMidtoneSat", "35"),
        ] {
            assert!(
                doc.descendants().any(|n| n.attribute((CRS, k)) == Some(v)),
                "{k}"
            );
        }
        assert!(out.contains("0.300000 0.600000 0.900000 1.000000"));
        assert!(out.contains("0.188663 0.203952"));
        if let Some(output) = std::env::var_os("FASTBRIDGE_LR_RETURN_OUT") {
            use std::io::Write;
            std::fs::File::create_new(output)
                .unwrap()
                .write_all(out.as_bytes())
                .unwrap();
        }
    }
    #[test]
    fn desktop_fourth_exchange() {
        let Some(dir) = std::env::var_os("FASTBRIDGE_FOURTH_LAB") else {
            return;
        };
        let path = Path::new(&dir).join("EraseArea.NEF");
        let xml = std::fs::read_to_string(path.with_extension("xmp")).unwrap();
        let data = super::super::inspect(&path, &mut HashMap::new())
            .unwrap()
            .data;
        let mut brush = data
            .gradients
            .ready
            .iter()
            .find(|g| g.brush.is_some())
            .unwrap_or_else(|| panic!("{:?}", data.report))
            .clone();
        assert_eq!(brush.brush.as_ref().unwrap().more.len(), 2);
        brush.exposure = 120;
        let merge = super::super::export::merge_develop_for_photo;
        let mut layers = data.gradients.ready.clone();
        *layers.iter_mut().find(|g| g.brush.is_some()).unwrap() = brush.clone();
        // The Adobe-returned fixture also contains an older FastBridge recipe.
        // Replacing it would discard native-only adjustments, so the real
        // packet must be rejected before exercising the Adobe-only exchange.
        let error = merge(&xml, &recipe(&layers), &path).unwrap_err();
        assert!(
            error.contains("native-only or conditionally mapped global adjustments"),
            "{error}"
        );
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let recipes: Vec<_> = doc
            .descendants()
            .flat_map(|n| n.attributes())
            .filter(|a| {
                a.namespace() == Some("https://fastbridge.photo/ns/develop/1.0/")
                    && a.name() == "Recipe"
            })
            .map(|a| a.range())
            .collect();
        assert_eq!(recipes.len(), 1);
        let mut adobe_only = xml.clone();
        adobe_only.replace_range(recipes[0].clone(), "");
        let patched = merge(&adobe_only, &recipe(&layers), &path).unwrap();
        let paints = |s: &str| {
            roxmltree::Document::parse(s)
                .unwrap()
                .descendants()
                .filter(|n| n.attribute((CRS, "What")) == Some("Mask/Paint"))
                .map(|n| s[n.range()].to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(paints(&adobe_only), paints(&patched));
        brush.correction_id = None;
        brush.component_id = None;
        brush.baseline = None;
        brush.name = Some("Paint and erase".into());
        let mut lum = gradient(-80, "Bright tones");
        lum.luminance = Some([40, 60, 90, 100]);
        let mut r = recipe(&[lum, brush]);
        r.exposure = 0.75;
        controls::apply(&mut r.advanced, "SaturationAdjustmentBlue", -25.);
        controls::apply(&mut r.advanced, "ColorGradeMidtoneHue", 230.);
        controls::apply(&mut r.advanced, "ColorGradeMidtoneSat", 35.);
        let mut curves = [None; 4];
        curves[3] = Some(controls::knots(&[(0, 0), (128, 180), (255, 255)]).unwrap());
        controls::curves(&mut r.advanced, &curves);
        let empty = format!(
            "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='{RDF}'>{}</rdf:RDF></x:xmpmeta>",
            packet("", "")
        );
        let out = merge(&empty, &r, &path).unwrap();
        assert_eq!(paints(&out).len(), 3);
        assert!(out.contains("LumRange="));
        if let Some(output) = std::env::var_os("FASTBRIDGE_FOURTH_OUT") {
            use std::io::Write;
            std::fs::File::create_new(output)
                .unwrap()
                .write_all(out.as_bytes())
                .unwrap();
        }
    }
    #[test]
    fn changed_and_new_luminance_round_trip() {
        let xml = packet("", "");
        let mut g = gradient(100, "Highlights");
        g.luminance = Some([10, 30, 80, 95]);
        let first = merge_develop(&xml, &recipe(&[g])).unwrap();
        assert!(first.contains("0.100000 0.300000 0.800000 0.950000"));
        let r = imported(&first);
        let mut projected = controls::export_gradients(&r.advanced, None).0.remove(0);
        projected.luminance_band = Some([20, 40, 90, 100]);

        projected.invert = true;
        let doc = roxmltree::Document::parse(&first).unwrap();
        let correction = doc
            .descendants()
            .find(|n| n.attribute((CRS, "CorrectionSyncID")).is_some())
            .unwrap();
        let item = correction.parent().unwrap();
        let c = projected.correction_id.as_deref().unwrap();
        let m = projected.component_id.as_deref().unwrap();
        let replacement = patch_imported(&first, item, &projected, c, m, "c", "rdf").unwrap();
        let mut changed = first.clone();
        changed.replace_range(item.range(), &replacement);
        assert!(changed.contains("0.200000 0.400000 0.900000 1.000000"));
        let readback = imported(&changed);
        let projected = controls::export_gradients(&readback.advanced, None).0;
        assert_eq!(projected[0].luminance_band, Some([20, 40, 90, 100]));
        assert!(projected[0].invert);
    }
    #[test]
    fn repeated_save_import_external_edit_and_unsupported_group() {
        let foreign = "<rdf:li><rdf:Description c:What='Correction' c:CorrectionName='Foreign' c:CorrectionSyncID='AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA'><c:CorrectionMasks><rdf:Seq><rdf:li c:What='Mask/Brush'/></rdf:Seq></c:CorrectionMasks></rdf:Description></rdf:li>";
        let xml = packet(
            "",
            &format!(
                "<c:MaskGroupBasedCorrections><rdf:Seq>{foreign}</rdf:Seq></c:MaskGroupBasedCorrections>"
            ),
        );
        let r = recipe(&[gradient(100, "Sky"), gradient(-100, "Ground")]);
        let first = merge_develop(&xml, &r).unwrap();
        assert!(first.contains(foreign));
        let second = merge_develop(&first, &r).unwrap();
        assert_eq!(second.matches("CorrectionSyncID").count(), 3);
        let changed = second
            .replacen("LocalExposure2012=\"0.25\"", "LocalExposure2012=\"0.5\"", 1)
            .replacen(
                "CorrectionName=\"Sky\"",
                "CorrectionName=\"Sky\" xmlns:z=\"urn:foreign\" z:keep=\"yes\"",
                1,
            )
            .replacen("MaskName=\"Sky\"", "MaskName=\"Original component\"", 1);
        assert_ne!(second, changed);
        assert!(merge_develop(&changed, &r).is_err());
        let imported = imported(&changed);
        let last = merge_develop(&changed, &imported).unwrap();
        assert!(last.contains(foreign));
        assert!(last.contains("z:keep=\"yes\""));
        assert!(last.contains("MaskName=\"Original component\""));
        assert_eq!(last.matches("CorrectionSyncID").count(), 3);
        let again = merge_develop(&last, &imported).unwrap();
        assert_eq!(again.matches("CorrectionSyncID").count(), 3);
    }
    #[test]
    fn split_descriptions_with_rebound_prefixes_support_repeated_mask_saves() {
        let xml = r#"<r:RDF xmlns:r="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><r:Description r:about="" xmlns:c="http://ns.adobe.com/camera-raw-settings/1.0/" c:Exposure2012="0"/><r:Description r:about="" xmlns:a="http://ns.adobe.com/camera-raw-settings/1.0/" xmlns:c="urn:other" xmlns:z="urn:keep"><a:MaskGroupBasedCorrections><r:Seq xmlns:c="urn:rebound" z:keep="yes"/></a:MaskGroupBasedCorrections></r:Description></r:RDF>"#;
        let r = recipe(&[gradient(100, "Sky")]);
        let first = merge_develop(xml, &r).unwrap();
        let parsed = roxmltree::Document::parse(&first).unwrap();
        let seq = parsed.descendants().find(|n| n.has_tag_name((RDF, "Seq")) && n.parent().is_some_and(|p| p.has_tag_name((CRS, "MaskGroupBasedCorrections")))).unwrap();
        assert_eq!(seq.attribute(("urn:keep", "keep")), Some("yes"));
        assert_eq!(seq.children().filter(|n| n.has_tag_name((RDF, "li"))).count(), 1);
        assert!(seq.descendants().any(|n| n.attribute((CRS, "CorrectionName")) == Some("Sky")));
        let second = merge_develop(&first, &r).unwrap();
        let third = merge_develop(&second, &r).unwrap();
        assert!(third.contains("z:keep=\"yes\""));
        assert_eq!(third.matches("CorrectionSyncID").count(), 1);
    }
    #[test]
    fn snapshot_with_same_mask_id_does_not_change_managed_signature() {
        let r = recipe(&[gradient(100, "Sky")]);
        let (first, records) = merge(&packet("", ""), &r, None, &[], false).unwrap();
        let doc = roxmltree::Document::parse(&first).unwrap();
        let item = doc.descendants().find(|n| n.has_tag_name((RDF, "li")) && n.children().any(|d|
            d.attribute((CRS, "CorrectionSyncID")).is_some())).unwrap();
        let snapshot = first[item.range()].replace("LocalExposure2012=\"0.25\"", "LocalExposure2012=\"0.75\"");
        let with_snapshot = first.replacen("<c:MaskGroupBasedCorrections>", &format!("<c:Snapshots><rdf:Seq>{snapshot}</rdf:Seq></c:Snapshots><c:MaskGroupBasedCorrections>"), 1);
        assert_ne!(with_snapshot, first);
        let (second, next) = merge(&with_snapshot, &r, None, &records, false).unwrap();
        assert!(merge(&second, &r, None, &next, false).is_ok());
    }
    #[test]
    fn rejects_invalid_managed_identity() {
        let r = recipe(&[gradient(100, "Sky")]);
        let xml = packet("", "");
        let bad = Managed {
            layer: 1,
            children: vec![],
            correction: "bad\" x=\"y".into(),
            component: "0".repeat(32),
            signature: "0".repeat(32),
        };
        assert!(merge(&xml, &r, None, &[bad], false).is_err());
    }
    #[test]
    fn radial_geometry_and_inversion_read_back() {
        for invert in [false, true] {
            let mut radial = gradient(100, "Oval");
            radial.points = [[0.5, 0.5], [0.7, 0.5]];
            radial.axis = Some(80);
            radial.feather = 60;
            radial.invert = invert;
            let r = recipe(&[radial]);
            let (layers, skipped) = controls::export_gradients(&r.advanced, Some(1.));
            assert!(skipped.is_empty());
            let item = render(&layers[0], &"A".repeat(32), &"B".repeat(32), "c", "rdf");
            let xml = packet(
                "",
                &format!(
                    "<c:MaskGroupBasedCorrections><rdf:Seq>{item}</rdf:Seq></c:MaskGroupBasedCorrections>"
                ),
            );
            let parsed = imported(&xml);
            let (out, skipped) = controls::export_gradients(&parsed.advanced, Some(1.));
            assert!(skipped.is_empty());
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].invert, invert);
            assert_eq!(out[0].feather, 60);
            assert_eq!(out[0].exposure, 100);
        }
    }
    #[test]
    fn writes_opt_in_sidecar_fixture() {
        let Some(dir) = std::env::var_os("FASTBRIDGE_XMP_MASK_FIXTURES") else {
            return;
        };
        let r = recipe(&[gradient(100, "Sky"), gradient(-100, "Ground")]);
        let wrap = |description: &str| {
            format!(
                "<?xpacket begin='\u{feff}' id='W5M0MpCehiHzreSzNTczkc9d'?><x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='{RDF}'>{description}</rdf:RDF></x:xmpmeta><?xpacket end='w'?>"
            )
        };
        let out = merge_develop(&wrap(&packet("", "")), &r).unwrap();
        let root = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&root).unwrap();
        write_new(root.join("FastBridge-linear-masks.xmp"), out).unwrap();
        let mut radial = gradient(100, "Oval");
        radial.points = [[0.5, 0.5], [0.7, 0.5]];
        radial.axis = Some(80);
        radial.feather = 60;
        let (layers, skipped) = controls::export_gradients(&recipe(&[radial]).advanced, Some(1.));
        assert!(skipped.is_empty());
        let item = render(&layers[0], &"A".repeat(32), &"B".repeat(32), "c", "rdf");
        let description = packet(
            "",
            &format!(
                "<c:MaskGroupBasedCorrections><rdf:Seq>{item}</rdf:Seq></c:MaskGroupBasedCorrections>"
            ),
        );
        write_new(root.join("FastBridge-radial-mask.xmp"), wrap(&description)).unwrap();
        if let Some(photo) = std::env::var_os("FASTBRIDGE_XMP_MASK_PHOTO") {
            let mut radial = gradient(80, "Oval");
            radial.points = [[0.5, 0.5], [0.7, 0.5]];
            radial.axis = Some(80);
            radial.feather = 60;
            let both = recipe(&[gradient(100, "Sky"), radial]);
            let photo = std::path::PathBuf::from(photo);
            assert_eq!(
                mask_projection(&both, Some(&photo)).0,
                2,
                "fixture photo must have supported dimensions and orientation"
            );
            let result = super::super::export::merge_develop_for_photo(
                &wrap(&packet("", "")),
                &both,
                &photo,
            )
            .unwrap();
            write_new(root.join("F02-native-masks.xmp"), result).unwrap();
        }
    }
    #[test]
    fn adobe_returned_three_masks() {
        let Some(dir) = std::env::var_os("FASTBRIDGE_MASK_RETURN") else {
            return;
        };
        for (file, feather, ev) in [("Canon.CR2", 67, 100), ("Generated.NEF", 45, -100)] {
            let path = Path::new(&dir).join(file);
            let candidate = super::super::inspect(&path, &mut HashMap::new()).unwrap();
            let mut layers = candidate.data.gradients.ready.clone();
            assert_eq!(layers.len(), 3, "{file} {:?}", candidate.data.report);
            let oval = layers
                .iter()
                .find(|g| g.name.as_deref() == Some("Tilt"))
                .unwrap();
            assert_eq!(oval.feather, feather);
            assert!((oval.radial_angle - 30.).abs() < 0.05);
            let group = layers.iter().find(|g| !g.components.is_empty()).unwrap();
            assert_eq!(
                group.components.iter().map(|x| x.0).collect::<Vec<_>>(),
                [1, 2, 3]
            );
            let stroke = layers.iter_mut().find(|g| g.brush.is_some()).unwrap();
            assert_eq!(stroke.brush.as_ref().unwrap().points.len(), 12);
            assert_eq!(stroke.exposure, ev);
            stroke.exposure = 50;
            let xml = std::fs::read_to_string(path.with_extension("xmp")).unwrap();
            let out = super::super::export::merge_develop_for_photo(&xml, &recipe(&layers), &path)
                .unwrap();
            for id in roxmltree::Document::parse(&xml)
                .unwrap()
                .descendants()
                .filter_map(|n| n.attribute((CRS, "MaskSyncID")))
            {
                assert!(out.contains(id));
            }
        }
    }
    #[test]
    fn desktop_mask_exchange() {
        let Some(dir) = std::env::var_os("FASTBRIDGE_MASK_LAB") else {
            return;
        };
        let root = Path::new(&dir);
        let input = root.join("Verify.NEF");
        let candidate = super::super::inspect(&input, &mut HashMap::new()).unwrap();
        let mut edits = candidate.data.gradients.ready.clone();
        let color = edits
            .iter_mut()
            .find(|g| g.color.is_some())
            .unwrap_or_else(|| panic!("{:?}", candidate.data.report));
        assert_eq!(color.color.as_ref().unwrap().refine, 25);
        color.exposure = -60;
        color.color.as_mut().unwrap().refine = 75;
        let merge = super::super::export::merge_develop_for_photo;
        let raw = std::fs::read_to_string(input.with_extension("xmp")).unwrap();
        let mut photo_recipe = candidate.data.recipe().unwrap();
        controls::gradients(&mut photo_recipe.advanced, &edits);
        let updated = merge(&raw, &photo_recipe, &input).unwrap();
        assert!(updated.contains("0.747475"));
        assert!(updated.contains("0.498366 0.565062 0.506884 0.363258 0.410383 0"));
        let combo = root.join("ZCombo.NEF");
        let candidate = super::super::inspect(&combo, &mut HashMap::new()).unwrap();
        let mut groups = candidate.data.gradients.ready.clone();
        let composite = groups
            .iter_mut()
            .find(|g| !g.components.is_empty())
            .unwrap_or_else(|| panic!("{:?}", candidate.data.report));
        assert_eq!(
            composite.components.iter().map(|x| x.0).collect::<Vec<_>>(),
            [3, 1, 2]
        );
        composite.exposure = -85;
        let xml = std::fs::read_to_string(combo.with_extension("xmp")).unwrap();
        let composite_output = merge(&xml, &recipe(&groups), &combo).unwrap();
        for id in roxmltree::Document::parse(&xml)
            .unwrap()
            .descendants()
            .filter_map(|n| n.attribute((CRS, "MaskSyncID")))
        {
            assert!(composite_output.contains(id));
        }
        let mut oval = gradient(80, "Tilt");
        oval.points = [[0.5, 0.5], [0.673205, 0.64938]];
        oval.axis = Some(45);
        oval.feather = 45;
        let mut combined = gradient(-100, "Combined");
        let mut cut = oval.clone();
        cut.points = [[0.5, 0.5], [0.56, 0.5]];
        cut.axis = Some(100);
        let mut add = cut.clone();
        add.points = [[0.25, 0.7], [0.32, 0.7]];
        let mut intersect = gradient(0, "Limit");
        intersect.points = [[0.3, 0.5], [0.8, 0.5]];
        combined.components = vec![(1, add), (2, cut), (3, intersect)];
        let mut brush = gradient(100, "Stroke");
        brush.brush = Some(controls::BrushDab {
            radius: 0.16,
            flow: 0.5,
            center_weight: 0.,
            dab_flow: 0.5,
            erase: false,
            more: Vec::new(),
            points: (0..12).map(|i| [0.2 + i as f32 * 0.02, 0.35]).collect(),
        });
        let r = recipe(&[oval, combined, brush]);
        let packet = format!(
            "<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='{RDF}'>{}</rdf:RDF></x:xmpmeta>",
            packet("", "")
        );
        let generated = merge(&packet, &r, &input).unwrap();
        assert!(
            generated.contains("Mask/Aggregate") && generated.contains("Mask/CircularGradient")
        );
        let repeated = merge(&generated, &r, &input).unwrap();
        assert_eq!(repeated.matches("MaskSyncID=").count(), 7);
        if let Some(output) = std::env::var_os("FASTBRIDGE_MASK_LAB_OUT") {
            let dest = Path::new(&output);
            for (name, data) in [
                ("Generated", generated),
                ("Refined", updated),
                ("Ordered", composite_output),
            ] {
                use std::io::Write;
                std::fs::File::create_new(dest.join(format!("{name}.xmp")))
                    .unwrap()
                    .write_all(data.as_bytes())
                    .unwrap();
            }
        }
    }
    #[test]
    fn genuine_adobe_sidecar_reimport_and_reexport() {
        let Some(root) = std::env::var_os("FASTBRIDGE_ADOBE_MASK_READBACK") else {
            return;
        };
        let photo = std::path::PathBuf::from(root).join("Geometry.NEF");
        let xml = std::fs::read_to_string(photo.with_extension("xmp")).unwrap();
        let candidate = super::super::inspect(&photo, &mut HashMap::new()).unwrap();
        assert_eq!(candidate.source, "Sidecar");
        assert!(
            candidate.data.exact.is_none(),
            "stale FastBridge payload must not override Adobe changes"
        );
        let mut layers = candidate.data.gradients.ready.clone();
        assert_eq!(layers.len(), 2, "{:?}", candidate.data.report);
        let oval = layers
            .iter_mut()
            .find(|g| g.name.as_deref() == Some("Oval"))
            .expect("Oval gradient");
        assert_eq!(oval.feather, 29);
        oval.exposure = 120;
        let mut edited = candidate.data.recipe().unwrap();
        controls::gradients(&mut edited.advanced, &layers);
        let out = super::super::export::merge_develop_for_photo(&xml, &edited, &photo).unwrap();
        assert_eq!(crate::xmp::parse(&out).expect("exported photo marks"), crate::xmp::parse(&xml).expect("Adobe photo marks"), "photo metadata changed during mask export");
        assert_eq!(super::super::parse_packet(&out, Some(&photo)).unwrap().0.exact, Some(edited.clone()));
        let parsed = roxmltree::Document::parse(&out).unwrap();
        let oval_correction = parsed.descendants().find(|n| n.attribute((CRS, "CorrectionName")) == Some("Oval")).unwrap();
        assert_eq!(oval_correction.attribute((CRS, "LocalExposure2012")), Some("0.3"));
        let radial = parsed
            .descendants()
            .find(|n| n.attribute((CRS, "What")) == Some("Mask/CircularGradient"))
            .unwrap();
        assert_eq!(radial.attribute((CRS, "Feather")), Some("29"));
        assert_eq!(
            parsed
                .descendants()
                .filter(|n| n.attribute((CRS, "What")) == Some("Correction"))
                .count(),
            2
        );
        if let Some(output) = std::env::var_os("FASTBRIDGE_ADOBE_MASK_OUTPUT") {
            write_new(&output, out).unwrap();
        }

        let acr = photo.with_file_name("ACR.NEF");
        let acr_xml = std::fs::read_to_string(acr.with_extension("xmp")).unwrap();
        let acr_candidate = super::super::inspect(&acr, &mut HashMap::new()).unwrap();
        assert!(
            acr_candidate.data.exact.is_none(),
            "stale FastBridge payload must not override Camera Raw changes"
        );
        let mut acr_layers = acr_candidate.data.gradients.ready.clone();
        assert_eq!(acr_layers.len(), 2, "{:?}", acr_candidate.data.report);
        let sky = acr_layers
            .iter_mut()
            .find(|g| g.name.as_deref() == Some("Sky"))
            .expect("Sky gradient");
        assert_eq!(sky.exposure, -100);
        sky.saturation = 25;
        let mut acr_edited = acr_candidate.data.recipe().unwrap();
        acr_edited.saturation = 20.;
        acr_edited.vibrance = -15.;
        let mut curve = [None; 4];
        curve[3] = Some(controls::knots(&[(0, 0), (128, 180), (255, 255)]).unwrap());
        controls::curves(&mut acr_edited.advanced, &curve);
        controls::gradients(&mut acr_edited.advanced, &acr_layers);
        let acr_out =
            super::super::export::merge_develop_for_photo(&acr_xml, &acr_edited, &acr).unwrap();
        assert_eq!(crate::xmp::parse(&acr_out).expect("exported Camera Raw marks"), crate::xmp::parse(&acr_xml).expect("Camera Raw photo marks"), "Camera Raw photo metadata changed during mask export");
        assert_eq!(super::super::parse_packet(&acr_out, Some(&acr)).unwrap().0.exact, Some(acr_edited.clone()));
        let doc = roxmltree::Document::parse(&acr_out).unwrap();
        let blue = doc.descendants().find(|n| n.has_tag_name((CRS, "ToneCurvePV2012Blue"))).unwrap();
        let points = blue.descendants().filter(|n| n.has_tag_name((RDF, "li"))).map(|n| n.text().unwrap().trim().to_owned()).collect::<Vec<_>>();
        assert!(points.iter().any(|p| p.replace(' ', "") == "128,179"), "{points:?}");
        let mut adobe_only = super::super::parse_packet(&acr_out, Some(&acr)).unwrap().0;
        adobe_only.exact = None;
        let translated = adobe_only.recipe().unwrap();
        let actual_curve = controls::export_curves(&translated.advanced)[3].clone();
        let expected_curve = controls::export_curves(&acr_edited.advanced)[3].clone();
        assert_eq!(actual_curve.len(), expected_curve.len());
        for (actual, expected) in actual_curve.iter().zip(&expected_curve) {
            assert_eq!(actual.0, expected.0);
            assert!(actual.1.abs_diff(expected.1) <= 1, "{actual:?} vs {expected:?}");
        }
        for (field, expected) in [("Saturation", 20.), ("Vibrance", -15.)] {
            assert!(doc.descendants().filter_map(|n| n.attribute((CRS, field))).any(|v| v.parse::<f32>() == Ok(expected)), "missing Adobe {field}");
        }
        let exif = "http://ns.adobe.com/exif/1.0/";
        let before_doc = roxmltree::Document::parse(&acr_xml).unwrap();
        for field in ["Contrast", "Saturation"] {
            let before = before_doc.descendants().find_map(|n| n.attribute((exif, field))).expect("fixture EXIF field");
            let after = doc.descendants().find_map(|n| n.attribute((exif, field))).expect("exported EXIF field");
            assert_eq!(before, after, "EXIF {field} changed");
        }
        let sky = doc
            .descendants()
            .find(|n| n.attribute((CRS, "CorrectionName")) == Some("Sky"))
            .unwrap();
        assert_eq!(sky.attribute((CRS, "LocalExposure2012")), Some("-0.25"));
        assert_eq!(sky.attribute((CRS, "LocalSaturation")), Some("0.25"));
        assert_eq!(
            doc.descendants()
                .filter(|n| n.attribute((CRS, "What")) == Some("Correction"))
                .count(),
            2
        );
        if let Some(output) = std::env::var_os("FASTBRIDGE_ADOBE_MASK_OUTPUT") {
            write_new(
                std::path::PathBuf::from(output).with_file_name("ACR-reexport.xmp"),
                acr_out,
            )
            .unwrap();
        }
    }
    #[test]
    fn adobe_returned_radial_and_linear_round_trip() {
        let Some(root) = std::env::var_os("FASTBRIDGE_ADOBE_MASK_READBACK") else { return; };
        let photo = std::path::PathBuf::from(root).join("Return.NEF");
        let xml = std::fs::read_to_string(photo.with_extension("xmp")).unwrap();
        let candidate = super::super::inspect(&photo, &mut HashMap::new()).unwrap();
        let mut layers = candidate.data.gradients.ready.clone();
        assert_eq!(layers.len(), 2, "{:?}", candidate.data.report);
        let oval = layers.iter_mut().find(|g| g.name.as_deref() == Some("Oval")).unwrap();
        assert_eq!(oval.exposure, 120);
        oval.exposure = 160;
        let mut recipe = candidate.data.recipe().unwrap();
        controls::gradients(&mut recipe.advanced, &layers);
        let out = super::super::export::merge_develop_for_photo(&xml, &recipe, &photo).unwrap();
        let doc = roxmltree::Document::parse(&out).unwrap();
        assert_eq!(doc.descendants().filter(|n| n.attribute((CRS, "What")) == Some("Correction")).count(), 2);
        let input_doc = roxmltree::Document::parse(&xml).unwrap();
        let sky_before = input_doc.descendants().find(|n| n.attribute((CRS, "CorrectionName")) == Some("Sky")).unwrap();
        let sky_after = doc.descendants().find(|n| n.attribute((CRS, "CorrectionName")) == Some("Sky")).unwrap();
        assert_eq!(sky_before.attribute((CRS, "LocalExposure2012")), sky_after.attribute((CRS, "LocalExposure2012")));
        let geometry = |node: roxmltree::Node<'_, '_>| {
            let gradient = node.descendants().find(|n| n.attribute((CRS, "What")) == Some("Mask/Gradient")).unwrap();
            let mut attrs = gradient.attributes().filter(|a| a.namespace() == Some(CRS)).map(|a| (a.name().to_owned(), a.value().to_owned())).collect::<Vec<_>>();
            attrs.sort();
            attrs
        };
        assert_eq!(geometry(sky_before), geometry(sky_after));
        let oval = doc.descendants().find(|n| n.attribute((CRS, "CorrectionName")) == Some("Oval")).unwrap();
        assert_eq!(oval.attribute((CRS, "LocalExposure2012")).unwrap().parse::<f32>().unwrap(), 0.4);
        assert_eq!(super::super::parse_packet(&out, Some(&photo)).unwrap().0.exact, Some(recipe.clone()));
        assert_eq!(crate::xmp::parse(&out).unwrap(), crate::xmp::parse(&xml).unwrap());
        // A later global edit must not change either Adobe mask.
        recipe.exposure = 0.75;
        let second = super::super::export::merge_develop_for_photo(&out, &recipe, &photo).unwrap();
        let second_doc = roxmltree::Document::parse(&second).unwrap();
        assert!(second_doc.descendants().filter_map(|n| n.attribute((CRS, "Exposure2012"))).any(|v| v.parse::<f32>() == Ok(0.75)));
        assert_eq!(second_doc.descendants().filter(|n| n.attribute((CRS, "What")) == Some("Correction")).count(), 2);
        for correction in doc.descendants().filter(|n| n.attribute((CRS, "What")) == Some("Correction")) {
            assert!(second.contains(&out[correction.range()]), "Adobe correction subtree changed on global edit");
        }
        let sky_second = second_doc.descendants().find(|n| n.attribute((CRS, "CorrectionName")) == Some("Sky")).unwrap();
        assert_eq!(geometry(sky_after), geometry(sky_second));
        let oval_second = second_doc.descendants().find(|n| n.attribute((CRS, "CorrectionName")) == Some("Oval")).unwrap();
        assert_eq!(oval_second.attribute((CRS, "LocalExposure2012")).unwrap().parse::<f32>().unwrap(), 0.4);
        assert_eq!(super::super::parse_packet(&second, Some(&photo)).unwrap().0.exact, Some(recipe));
        assert_eq!(crate::xmp::parse(&second).unwrap(), crate::xmp::parse(&xml).unwrap());
    }
    #[test]
    fn adobe_returned_color_range_protects_stale_native_masks() {
        let Some(root) = std::env::var_os("FASTBRIDGE_ADOBE_MASK_READBACK") else { return; };
        let xml = std::fs::read_to_string(std::path::PathBuf::from(root).join("Verify.xmp")).unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let group = doc.descendants().find(|n| n.has_tag_name((RDF, "li")) && xml[n.range()].contains("Mask/RangeMask")).unwrap();
        let original = &xml[group.range()];
        assert!(original.contains("Color Range"));
        let mut recipe = Recipe::default();
        recipe.exposure = 0.5;
        let error = merge_develop(&xml, &recipe).unwrap_err();
        assert!(error.contains("previous FastBridge recipe contains native-only masks"), "{error}");
    }
    #[test]
    fn genuine_composite_unsupported_content_stays_byte_exact() {
        let Some(path) = std::env::var_os("FASTBRIDGE_COMPOSITE_FIXTURE") else {
            return;
        };
        let xml = std::fs::read_to_string(path).unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let group = doc
            .descendants()
            .find(|n| n.has_tag_name((CRS, "MaskGroupBasedCorrections")))
            .unwrap();
        let seq = group
            .children()
            .find(|n| n.has_tag_name((RDF, "Seq")))
            .unwrap();
        let items: Vec<_> = seq
            .children()
            .filter(|n| n.has_tag_name((RDF, "li")))
            .map(|n| xml[n.range()].to_owned())
            .collect();
        assert!(items.iter().any(|s| s.contains("Mask/Paint")
            && s.contains("Mask/Gradient")
            && s.contains("Mask/CircularGradient")));
        let out = merge_develop(&xml, &Recipe::default()).unwrap();
        for item in items {
            assert!(out.contains(&item), "unsupported group was altered");
        }
    }
}
