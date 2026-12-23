//! Approximate global Camera Raw controls. Only explicit, bounded numeric values are accepted.
use super::Advanced;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Gradient {
    pub points: [[f32; 2]; 2],
    pub axis: Option<u8>,
    pub invert: bool,
    pub feather: u8,
    pub exposure: i16,
    pub saturation: i8,
    pub light: [i8; 5],
}
pub(crate) const MAX_GRADIENTS: usize = super::SLOTS;
pub(crate) fn gradients(a: &mut Advanced, layers: &[Gradient]) {
    for (i, g) in layers.iter().enumerate() {
        let m = a.mask_mut(i);
        m.kind = if g.axis.is_some() {
            super::Kind::Radial
        } else {
            super::Kind::Linear
        };
        m.axis = g.axis.unwrap_or(100);
        m.invert = g.invert;
        m.feather = g.feather;
        m.exposure = g.exposure;
        m.saturation = g.saturation;
        m.light = g.light;
        m.count = 2;
        for (i, [x, y]) in g.points.into_iter().enumerate() {
            m.set_anchor(i, super::vec2(x, y));
        }
    }
}
pub(crate) const CURVES: [&str; 4] = [
    "ToneCurvePV2012",
    "ToneCurvePV2012Red",
    "ToneCurvePV2012Green",
    "ToneCurvePV2012Blue",
];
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
