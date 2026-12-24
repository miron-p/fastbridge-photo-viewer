//! Approximate global Camera Raw controls. Only explicit, bounded numeric values are accepted.
use super::Advanced;
pub(crate) mod ellipse;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BrushDab {
    pub radius: f32,
    pub flow: f32,
    pub center_weight: f32,
    pub dab_flow: f32,
    pub points: Vec<[f32; 2]>,
    pub erase: bool,
    pub more: Vec<BrushDab>,
}
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ColorPoint {
    pub point: [f32; 2],
    pub rgb: Option<[u8; 3]>,
    pub refine: u8,
}
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Gradient {
    pub components: Vec<(u8, Gradient)>,
    pub component_ratio: Option<f32>,
    pub color: Option<ColorPoint>,
    pub brush: Option<BrushDab>,
    pub points: [[f32; 2]; 2],
    pub axis: Option<u8>,
    pub radial_angle: f32,
    pub luminance: Option<[u8; 4]>,
    pub invert: bool,
    pub feather: u8,
    pub hidden: bool,
    pub amount: u8,
    pub exposure: i16,
    pub saturation: i8,
    pub light: [i8; 5],
    pub name: Option<String>,
    pub correction_id: Option<String>,
    pub component_id: Option<String>,
    pub baseline: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AdobeIdentity {
    pub layer_id: u64,
    pub correction_id: Option<String>,
    pub component_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub displayed_name: String,
    #[serde(default)]
    pub baseline: Option<String>,
    #[serde(default)]
    pub original_luminance: Option<([u8; 4], bool)>,
    #[serde(default)]
    pub original_color: Option<([u8; 3], bool, u8)>,
}

pub(super) fn read_identities<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Box<Vec<AdobeIdentity>>>, D::Error> {
    use serde::Deserialize;
    let items = Option::<Box<Vec<AdobeIdentity>>>::deserialize(d)?;
    if items.as_ref().is_some_and(|v| {
        v.len() > super::MAX_LAYERS
            || v.iter().any(|id| {
                id.layer_id == 0
                    || id.correction_id.as_ref().is_some_and(|s| s.len() > 256)
                    || id.component_id.as_ref().is_some_and(|s| s.len() > 256)
                    || id.name.as_ref().is_some_and(|s| s.len() > 4096)
                    || id.displayed_name.len() > 16
                    || id.baseline.as_ref().is_some_and(|s| s.len() > 16384)
            })
    }) {
        return Err(serde::de::Error::custom("invalid Adobe mask identity"));
    }
    Ok(items)
}
pub(crate) fn requires_frame(a: &Advanced) -> bool {
    a.layer_refs().any(|(_, m)| m.kind == super::Kind::Radial)
}
pub(crate) const MAX_GRADIENTS: usize = super::MAX_LAYERS;
pub(crate) fn gradients(a: &mut Advanced, layers: &[Gradient]) {
    let mut identities = Vec::new();
    let mut rows = Vec::new();
    let flattened = layers.iter().flat_map(|g| {
        std::iter::once((0, g)).chain(g.components.iter().map(|(op, child)| (*op, child)))
    });
    for (i, (operation, g)) in flattened.enumerate() {
        let mut mask = super::Mask::default();
        let m = &mut mask;
        m.operation = operation;
        m.kind = if g.color.is_some() {
            super::Kind::Color
        } else if g.brush.is_some() {
            super::Kind::Brush
        } else if g.luminance.is_some() {
            super::Kind::Luminance
        } else if g.axis.is_some() {
            super::Kind::Radial
        } else {
            super::Kind::Linear
        };
        m.band = g.luminance;
        if let Some(color) = &g.color {
            m.colors = color.rgb.map(super::ranges::Samples::single);
            m.range = color.refine;
        }
        m.axis = g.axis.unwrap_or(100);
        m.invert = g.invert;
        m.hidden = g.hidden;
        m.local.set_export_amount(g.amount);
        m.feather = g.feather;
        m.exposure = g.exposure;
        m.saturation = g.saturation;
        m.light = g.light;
        m.count = 2;
        if let Some(name) = &g.name {
            let end = name
                .char_indices()
                .map(|(i, _)| i)
                .chain(std::iter::once(name.len()))
                .take_while(|&i| i <= m.name.len())
                .last()
                .unwrap_or(0);
            m.name[..end].copy_from_slice(&name.as_bytes()[..end]);
        }
        for (i, [x, y]) in g.points.into_iter().enumerate() {
            m.set_anchor(i, super::vec2(x, y));
        }
        if let Some(b) = &g.brush {
            let mut offset = 0;
            for (stroke, dab) in std::iter::once(b).chain(b.more.iter()).enumerate() {
                let radius = (dab.radius * 37.5).round().clamp(1., 50.) as u8;
                if stroke == 0 {
                    m.radius = radius;
                }
                m.starts[offset] = if dab.erase {
                    -(radius as i8)
                } else {
                    radius as i8
                };
                m.stroke_v1[stroke] = [
                    ((100. - dab.center_weight * 308.).round().clamp(0., 100.) as u8) + 1,
                    (dab.flow * 100.).round() as u8,
                ];
                for (i, p) in dab.points.iter().enumerate() {
                    m.set_anchor(offset + i, super::vec2(p[0], p[1]));
                }
                offset += dab.points.len();
            }
            m.count = offset as u8;
        }
        if g.correction_id.is_some() || g.component_id.is_some() || g.name.is_some() {
            identities.push(AdobeIdentity {
                layer_id: i as u64 + 1,
                correction_id: g.correction_id.clone(),
                component_id: g.component_id.clone(),
                baseline: g.baseline.clone(),
                original_luminance: g.luminance.map(|b| (b, g.invert)),
                original_color: g
                    .color
                    .as_ref()
                    .and_then(|c| c.rgb.map(|rgb| (rgb, g.invert, g.feather))),
                name: g.name.clone(),
                displayed_name: String::from_utf8_lossy(&m.name)
                    .trim_end_matches('\0')
                    .to_owned(),
            });
        }
        rows.push((i as u64 + 1, mask));
    }
    a.adobe_masks = (!identities.is_empty()).then(|| Box::new(identities));
    if !rows.is_empty() {
        a.replace_layers(rows);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ExportGradient {
    pub components: Vec<(u8, ExportGradient)>,
    pub id: u64,
    pub correction_id: Option<String>,
    pub component_id: Option<String>,
    pub baseline: Option<String>,
    pub name: String,
    pub brush: Option<BrushDab>,
    pub points: [[f32; 2]; 2],
    pub radial_bounds: Option<[f32; 4]>,
    pub radial_angle: f32,
    pub luminance: bool,
    pub luminance_band: Option<[u8; 4]>,
    pub color_refine: Option<u8>,
    pub invert: bool,
    pub feather: u8,
    pub exposure: i16,
    pub saturation: i8,
    pub light: [i8; 5],
    pub hidden: bool,
    pub amount: u8,
}

pub(crate) fn export_gradients(
    a: &Advanced,
    frame_h_over_w: Option<f32>,
) -> (Vec<ExportGradient>, Vec<(u64, String)>) {
    let rows: Vec<_> = a.layer_refs().collect();
    let mut out: Vec<ExportGradient> = Vec::new();
    let mut skipped = Vec::new();
    let mut root_id = 0;
    let mut active: Option<usize> = None;
    for &(id, m) in &rows {
        if m.operation == 0 {
            root_id = id;
            active = None;
        }
        if m.kind == super::Kind::Off {
            if m.operation != 0 {
                if let Some(i) = active.take() {
                    out.remove(i);
                    skipped.push((root_id, "inactive composite component".into()));
                }
            }
            continue;
        }
        if m.operation != 0 && active.is_none() {
            continue;
        }
        let convert = || -> Result<ExportGradient, String> {
            let identity = a
                .adobe_masks
                .iter()
                .flat_map(|x| x.iter())
                .find(|x| x.layer_id == id);
            let luminance = m.kind == super::Kind::Luminance;
            let color = m.kind == super::Kind::Color;
            if color
                && !identity.is_some_and(|x| {
                    x.correction_id.is_some()
                        && x.component_id.is_some()
                        && x.baseline.is_some()
                        && x.original_color.is_some()
                        && x.original_color
                            == m.colors
                                .and_then(|c| c.single_rgb())
                                .map(|rgb| (rgb, m.invert, m.feather))
                })
            {
                return Err("color sample edits remain FastBridge-only".into());
            }
            let brush = if m.kind == super::Kind::Brush {
                if m.count == 0 || m.invert {
                    return Err("unsupported brush stroke".into());
                }
                let mut strokes = Vec::new();
                let mut start = 0;
                while start < m.count as usize {
                    let marker = m.starts[start];
                    if marker == 0
                        || marker.unsigned_abs() > 19
                        || strokes.len() >= super::brush::CAPACITY
                        || m.edge[strokes.len()] != 0
                        || m.stroke_v1[strokes.len()][0] == 0
                    {
                        return Err("unsupported brush stroke".into());
                    }
                    let mut end = start + 1;
                    while end < m.count as usize && !super::brush::begins(m.starts[end]) {
                        if m.starts[end] != 0 {
                            return Err("pressure-varying brush stroke".into());
                        }
                        end += 1;
                    }
                    let points = (start..end)
                        .map(|i| {
                            let p = super::point(m.points[i]);
                            [p.x, p.y]
                        })
                        .collect();
                    let [feather, opacity] = m.stroke_v1[strokes.len()];
                    let flow = opacity as f32 / 100.;
                    strokes.push(BrushDab {
                        radius: (marker.unsigned_abs() as f32 / 37.5).min(0.5),
                        flow,
                        center_weight: if marker < 0 && feather == 1 {
                            1.
                        } else {
                            (100. - (feather - 1) as f32) / 308.
                        },
                        dab_flow: flow,
                        points,
                        erase: marker < 0,
                        more: Vec::new(),
                    });
                    start = end;
                }
                let mut first = strokes.remove(0);
                first.more = strokes;
                Some(first)
            } else {
                None
            };
            if luminance
                && !m.band.is_some_and(|b| {
                    b.iter().all(|v| *v <= 100) && b.windows(2).all(|p| p[0] <= p[1])
                })
            {
                return Err("invalid luminance range".into());
            }
            if !matches!(
                m.kind,
                super::Kind::Linear
                    | super::Kind::Radial
                    | super::Kind::Luminance
                    | super::Kind::Brush
                    | super::Kind::Color
            ) || (!color && !luminance && brush.is_none() && m.count != 2)
                || m.local.export_amount().is_none()
            {
                return Err("unsupported mask or local effect".into());
            }
            let p = m.anchor(0);
            let q = m.anchor(1);
            let d = q - p;
            if !color && !luminance && brush.is_none() && d.length_sq() < 1e-8 {
                return Err("gradient endpoints coincide".into());
            }
            let (points, radial_bounds, radial_angle) = if color || luminance || brush.is_some() {
                ([[0., 0.], [1., 1.]], None, 0.)
            } else if m.kind == super::Kind::Linear {
                if m.feather == 0 {
                    return Err("zero feather linear mask is unsupported".into());
                }
                let mid = (p + q) * 0.5;
                let half = d * (m.feather as f32 / 200.);
                (
                    [
                        [mid.x - half.x, mid.y - half.y],
                        [mid.x + half.x, mid.y + half.y],
                    ],
                    None,
                    0.,
                )
            } else {
                let h_w = frame_h_over_w
                    .filter(|v| v.is_finite() && *v > 0.)
                    .ok_or("radial mask needs image dimensions")?;
                let (_, rx, ry_physical, angle) =
                    ellipse::to_axes([[p.x, p.y], [q.x, q.y]], m.axis, h_w)
                        .ok_or("invalid radial geometry")?;
                let ry = ry_physical / h_w;
                (
                    [[p.x, p.y], [q.x, q.y]],
                    Some([p.x - rx, p.y - ry, p.x + rx, p.y + ry]),
                    angle.to_degrees(),
                )
            };
            Ok(ExportGradient {
                components: Vec::new(),
                brush,
                id,
                correction_id: identity.and_then(|x| x.correction_id.clone()),
                component_id: identity.and_then(|x| x.component_id.clone()),
                baseline: identity.and_then(|x| x.baseline.clone()),
                name: {
                    let current = String::from_utf8_lossy(&m.name)
                        .trim_end_matches('\0')
                        .to_owned();
                    identity
                        .filter(|x| x.displayed_name == current)
                        .and_then(|x| x.name.clone())
                        .unwrap_or(current)
                },
                points,
                radial_bounds,
                radial_angle,
                luminance,
                luminance_band: if luminance { m.band } else { None },
                color_refine: color.then_some(m.range),
                invert: m.invert,
                feather: m.feather,
                exposure: m.exposure,
                saturation: m.saturation,
                light: m.light,
                hidden: m.hidden,
                amount: m.local.export_amount().unwrap(),
            })
        };
        match convert() {
            Ok(g) if m.operation == 0 => {
                active = Some(out.len());
                out.push(g);
            }
            Ok(g) => out[active.unwrap()].components.push((m.operation, g)),
            Err(reason) if m.operation == 0 => skipped.push((id, reason)),
            Err(reason) => {
                if let Some(i) = active.take() {
                    out.remove(i);
                }
                skipped.push((root_id, reason));
            }
        }
    }
    (out, skipped)
}
pub(crate) const CURVES: [&str; 4] = [
    "ToneCurvePV2012",
    "ToneCurvePV2012Red",
    "ToneCurvePV2012Green",
    "ToneCurvePV2012Blue",
];
/// Active global adjustments for which no Adobe properties are written.
pub(crate) fn native_global(a: &Advanced) -> Vec<&'static str> {
    let mut out = Vec::new();
    if a.regions.active() {
        out.push("Parametric curve");
    }
    if a.point_color.as_ref().is_some_and(|p| p.active())
        || a.point_samples.iter().any(|p| p.active())
    {
        out.push("Point Color");
    }
    if a.finish.active() {
        out.push("Finish effects or defringe");
    }
    if super::has_spots(a) {
        out.push("Retouching");
    }
    out
}
pub(crate) fn apply(a: &mut Advanced, key: &str, v: f32) -> bool {
    for (axis, prefix) in [
        "HueAdjustment",
        "SaturationAdjustment",
        "LuminanceAdjustment",
    ]
    .iter()
    .enumerate()
    {
        if let Some(band) = key.strip_prefix(prefix)
            && let Some(slot) = [
                "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple", "Magenta",
            ]
            .iter()
            .position(|&b| b == band)
        {
            a.mixer[slot][axis] = v.round() as i8;
            return true;
        }
    }
    let val = v.round() as i8;
    match key {
        "Texture" => a.effects[0] = val,
        "Clarity2012" => a.effects[1] = val,
        "Dehaze" => a.effects[2] = val,
        "SplitToningShadowHue" => a.grade[0][0] = v.round() as i16,
        "SplitToningShadowSaturation" => a.grade[0][1] = v.round() as i16,
        "ColorGradeMidtoneHue" => a.grade[1][0] = v.round() as i16,
        "ColorGradeMidtoneSat" => a.grade[1][1] = v.round() as i16,
        "SplitToningHighlightHue" => a.grade[2][0] = v.round() as i16,
        "SplitToningHighlightSaturation" => a.grade[2][1] = v.round() as i16,
        "ColorGradeGlobalHue" => a.global[0] = v.round() as i16,
        "ColorGradeGlobalSat" => a.global[1] = v.round() as i16,
        "ColorGradeShadowLum" => a.lightness[0] = val,
        "ColorGradeMidtoneLum" => a.lightness[1] = val,
        "ColorGradeHighlightLum" => a.lightness[2] = val,
        "ColorGradeGlobalLum" => a.lightness[3] = val,
        "ColorGradeBlending" => a.blend_offset = (v - 50.).round() as i8,
        "SplitToningBalance" => a.balance = val,
        _ => return false,
    }
    true
}
pub(crate) fn curves(a: &mut Advanced, values: &[Option<[i16; 9]>; 4]) {
    for (i, src) in values.iter().enumerate() {
        if let Some(v) = src {
            a.clear_points(i);
            a.curves[i] = *v;
            a.curve_inputs.0[i] = super::point_curve::LINEAR;
        }
    }
}
pub(crate) fn knots(points: &[(u8, u8)]) -> Option<[i16; 9]> {
    if !(2..=256).contains(&points.len()) || points.windows(2).any(|p| p[0].0 >= p[1].0) {
        return None;
    }
    Some(std::array::from_fn(|i| {
        let x = i as f32 * 255. / 8.;
        let j = points.partition_point(|p| (p.0 as f32) < x);
        let y = if j == 0 {
            points[0].1 as f32
        } else if j == points.len() {
            points[j - 1].1 as f32
        } else {
            let (l, b) = points[j - 1];
            let (r, t) = points[j];
            b as f32 + (t as f32 - b as f32) * (x - l as f32) / (r - l) as f32
        };
        (y * 256. / 255.).round() as i16 - i as i16 * 32
    }))
}

/// Adobe equivalents for global controls. These are approximate rendering matches.
pub(crate) fn export(a: &Advanced) -> Vec<(String, f32)> {
    let mut out = Vec::new();
    for (axis, prefix) in [
        "HueAdjustment",
        "SaturationAdjustment",
        "LuminanceAdjustment",
    ]
    .iter()
    .enumerate()
    {
        for (i, band) in [
            "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple", "Magenta",
        ]
        .iter()
        .enumerate()
        {
            out.push((format!("{prefix}{band}"), a.mixer[i][axis] as f32));
        }
    }
    for (key, value) in [
        ("Texture", a.effects[0] as f32),
        ("Clarity2012", a.effects[1] as f32),
        ("Dehaze", a.effects[2] as f32),
        ("SplitToningShadowHue", a.grade[0][0] as f32),
        ("SplitToningShadowSaturation", a.grade[0][1] as f32),
        ("ColorGradeMidtoneHue", a.grade[1][0] as f32),
        ("ColorGradeMidtoneSat", a.grade[1][1] as f32),
        ("SplitToningHighlightHue", a.grade[2][0] as f32),
        ("SplitToningHighlightSaturation", a.grade[2][1] as f32),
        ("ColorGradeGlobalHue", a.global[0] as f32),
        ("ColorGradeGlobalSat", a.global[1] as f32),
        ("ColorGradeShadowLum", a.lightness[0] as f32),
        ("ColorGradeMidtoneLum", a.lightness[1] as f32),
        ("ColorGradeHighlightLum", a.lightness[2] as f32),
        ("ColorGradeGlobalLum", a.lightness[3] as f32),
        ("ColorGradeBlending", 50. + a.blend_offset as f32),
        ("SplitToningBalance", a.balance as f32),
    ] {
        out.push((key.into(), value));
    }
    out
}

pub(crate) fn export_curves(a: &Advanced) -> [Vec<(u8, u8)>; 4] {
    std::array::from_fn(|i| {
        a.points(i)
            .into_iter()
            .map(|p| {
                (
                    ((p.x as f32 * 255. / 256.).round() as u8),
                    ((p.y as f32 * 255. / 256.).round() as u8),
                )
            })
            .collect()
    })
}

#[cfg(test)]
mod mask_export_tests {
    use super::*;

    #[test]
    fn global_compatibility_reports_only_active_finish() {
        let mut a = Advanced::default();
        assert!(native_global(&a).is_empty());
        a.finish.size = 5;
        assert!(native_global(&a).is_empty());
        a.finish.grain = 20;
        assert!(native_global(&a).contains(&"Finish effects or defringe"));
    }

    fn gradient() -> Gradient {
        Gradient {
            components: Vec::new(),
            component_ratio: None,
            color: None,
            brush: None,
            points: [[0.2, 0.1], [0.2, 0.9]],
            axis: None,
            radial_angle: 0.,
            luminance: None,
            invert: true,
            feather: 100,
            hidden: false,
            amount: 100,
            exposure: 100,
            saturation: -20,
            light: [1, 2, 3, 4, 5],
            name: Some("Sky".into()),
            correction_id: Some("correction-id".into()),
            component_id: Some("component-id".into()),
            baseline: Some("baseline".into()),
        }
    }

    #[test]
    fn brush_strokes_and_erase_survive_native_roundtrip() {
        let stroke = |radius, erase| BrushDab {
            radius,
            flow: 0.5,
            center_weight: if erase { 1. } else { 0. },
            dab_flow: 0.5,
            points: vec![[0.2, 0.2]],
            erase,
            more: Vec::new(),
        };
        let mut b = stroke(0.4, false);
        b.more = vec![stroke(0.16, false), stroke(0.05, true)];
        let mut g = gradient();
        g.invert = false;
        g.brush = Some(b);
        let mut advanced = Advanced::default();
        gradients(&mut advanced, &[g]);
        let (exported, skipped) = export_gradients(&advanced, None);
        assert!(skipped.is_empty());
        let brush = exported[0].brush.as_ref().unwrap();
        assert_eq!(brush.more.len(), 2);
        assert!(!brush.more[0].erase && brush.more[1].erase);
        assert_eq!(brush.more[1].center_weight, 1.);
    }
    #[test]
    fn imported_identity_and_values_survive_recipe_serialization() {
        let mut a = Advanced::default();
        gradients(&mut a, &[gradient()]);
        let serialized = serde_json::to_string(&a).unwrap();
        let restored: Advanced = serde_json::from_str(&serialized).unwrap();
        let (g, skipped) = export_gradients(&restored, None);
        assert!(skipped.is_empty());
        let g = &g[0];
        assert_eq!(
            (g.correction_id.as_deref(), g.component_id.as_deref()),
            (Some("correction-id"), Some("component-id"))
        );
        assert_eq!(
            (g.name.as_str(), g.invert, g.exposure, g.saturation, g.light),
            ("Sky", true, 100, -20, [1, 2, 3, 4, 5])
        );
        assert!((g.points[0][1] - 0.1).abs() < 0.00002);
    }
    #[test]
    fn imported_color_allows_refine_but_guards_resampling() {
        let mut a = Advanced::default();
        let mut g = gradient();
        g.color = Some(ColorPoint {
            point: [0.36, 0.41],
            rgb: Some([208, 115, 84]),
            refine: 50,
        });
        gradients(&mut a, &[g]);
        a.mask_mut(0).range = 25;
        let (groups, skipped) = export_gradients(&a, None);
        assert!(skipped.is_empty());
        assert_eq!(groups[0].color_refine, Some(25));
        a.mask_mut(0).colors = Some(super::super::ranges::Samples::single([10, 20, 30]));
        let (groups, skipped) = export_gradients(&a, None);
        assert!(groups.is_empty() && skipped[0].1.contains("FastBridge-only"));
    }
    #[test]
    fn imported_luminance_selection_changes_export() {
        let mut a = Advanced::default();
        let mut g = gradient();
        g.luminance = Some([63, 88, 100, 100]);
        gradients(&mut a, &[g]);
        let (groups, skipped) = export_gradients(&a, None);
        assert!(skipped.is_empty() && groups[0].luminance);
        a.mask_mut(0).exposure = 200;
        assert_eq!(export_gradients(&a, None).0[0].exposure, 200);
        a.mask_mut(0).band = Some([62, 88, 100, 100]);
        let (groups, skipped) = export_gradients(&a, None);
        assert!(skipped.is_empty());
        assert_eq!(groups[0].luminance_band, Some([62, 88, 100, 100]));
    }
    #[test]
    fn long_imported_name_survives_compaction_and_name_changes() {
        let mut a = Advanced::default();
        let mut g = gradient();
        g.name = Some("A much longer imported gradient name".into());
        gradients(&mut a, &[g]);
        let mut a = super::super::Compact::from(a).expand();
        assert_eq!(
            export_gradients(&a, None).0[0].name,
            "A much longer imported gradient name"
        );
        let mask = a.mask_mut(0);
        mask.name = [0; 16];
        mask.name[..3].copy_from_slice(b"New");
        assert_eq!(export_gradients(&a, None).0[0].name, "New");
    }
    #[test]
    fn linear_feather_projects_boundaries_and_radial_uses_frame_aspect() {
        let mut a = Advanced::default();
        let mut g = gradient();
        g.feather = 50;
        gradients(&mut a, &[g.clone()]);
        let (v, _) = export_gradients(&a, None);
        assert!((v[0].points[0][1] - 0.3).abs() < 0.00002);
        g.points = [[0.5, 0.5], [0.75, 0.5]];
        g.axis = Some(50);
        gradients(&mut a, &[g]);
        let (v, skipped) = export_gradients(&a, Some(0.5));
        assert!(skipped.is_empty());
        let bounds = v[0].radial_bounds.unwrap();
        for (x, expected) in bounds.into_iter().zip([0.25, 0.25, 0.75, 0.75]) {
            assert!((x - expected).abs() < 0.00003);
        }
        assert_eq!(export_gradients(&a, None).1.len(), 1);
    }
}
