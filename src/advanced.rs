//! Display-referred adjustments. Brush and gradient positions are stored
//! in the uncropped sensor frame, shared by fit, native and export paths.
mod brush;
#[cfg(test)]
mod brush_frames;
mod brush_geometry;
pub(crate) mod brush_trial;
#[cfg(test)]
mod foreground_quality;
#[cfg(test)]
mod guided_frames;
mod matte;
use matte::{same_coverage, same_geometry};
mod depth;
mod groups;
mod groups_ui;
mod local;
mod picker;
#[cfg(test)]
mod picker_drag_tests;
mod point_color;
mod point_curve;
mod portrait;
mod ranges;
mod regions;
mod thumbnails;
pub(crate) use local::{LinearMasks, bypass_local, linear};
mod seed_stamp;
mod selection;
const MAX_LAYERS: usize = 128;
pub(crate) use groups::{history_bytes, uses_groups};
mod indexed;
pub(crate) use indexed::Compact;
mod finish;
mod handles;
pub(crate) mod migration;
use crate::{
    C,
    develop::{self, Linear, Recipe},
    egui,
    optics::Lens,
};
use egui::{Rect, Response, Ui, Vec2, pos2, vec2};
use finish::{Finish, Spot};
pub use finish::{has_spots, prepare_spots, retouch};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Advanced {
    #[serde(skip_serializing_if = "depth::Map::empty")]
    depth: depth::Map,
    // Nine evenly spaced knots, with offsets in 1/256 units.
    curves: [[i16; 9]; 4],
    #[serde(skip_serializing_if = "point_curve::Inputs::untouched")]
    curve_inputs: point_curve::Inputs,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    free_curves: Option<Box<point_curve::Channels>>,
    #[serde(skip_serializing_if = "regions::Regions::neutral")]
    regions: regions::Regions,
    mixer: [[i8; 3]; 8],
    #[serde(skip_serializing_if = "Option::is_none")]
    point_color: Option<point_color::PointColor>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    point_samples: Vec<point_color::PointColor>,
    #[serde(skip)]
    pub(crate) visualize: Option<u8>,
    grade: [[i16; 2]; 3],
    global: [i16; 2],
    lightness: [i8; 4],
    balance: i8,
    blend_offset: i8,
    effects: [i8; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    groups: Option<groups::Bank>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "migration::read_identities"
    )]
    adobe_masks: Option<Box<Vec<migration::AdobeIdentity>>>,
    masks: [Mask; 2],
    #[serde(deserialize_with = "more_masks")]
    more: Spare,
    finish: Finish,
    spots: finish::Repairs,
}
impl Advanced {
    pub(crate) fn history_change(&self, a: &Self) -> &'static str {
        let mut finish = self.finish;
        finish.hue = a.finish.hue;
        finish.width = a.finish.width;
        finish.amount = a.finish.amount;
        let changes = [
        ("Curve", self.regions != a.regions
            || self.curves != a.curves
            || self.curve_inputs != a.curve_inputs
            || self.free_curves != a.free_curves),
        ("Color mixer", self.mixer != a.mixer
            || self.point_color != a.point_color
            || self.point_samples != a.point_samples),
        ("Corrections", self.spots != a.spots),
        ("Masking", self.groups != a.groups || self.masks != a.masks || self.more != a.more || self.adobe_masks != a.adobe_masks),
        ("Effects", self.effects != a.effects || finish != a.finish),
        ("Defringe", self.finish.hue != a.finish.hue || self.finish.width != a.finish.width || self.finish.amount != a.finish.amount),
        ("Depth", self.depth != a.depth),
        ("Color grading", self.grade != a.grade || self.global != a.global || self.lightness != a.lightness || self.balance != a.balance || self.blend_offset != a.blend_offset),
        ];
        let mut changed = changes.into_iter().filter(|(_, changed)| *changed);
        let first = changed.next().map(|(label, _)| label).unwrap_or("Adjustments");
        if changed.next().is_some() { "Multiple adjustments" } else { first }
    }
}
#[test]
fn history_labels_distinguish_advanced_categories() {
    let before = Advanced::default();
    let mut after = before.clone();
    after.finish.amount = 25;
    assert_eq!(after.history_change(&before), "Defringe");
    after.curves[0][4] = 10;
    assert_eq!(after.history_change(&before), "Multiple adjustments");
    after = before.clone();
    after.grade[0][1] = 10;
    assert_eq!(after.history_change(&before), "Color grading");
}
// Only materialize the four extra legacy slots for old files using them.
// Keep the original JSON representation for cache and recipe compatibility.
#[derive(Clone, Debug, Default)]
struct Spare(Option<std::sync::Arc<[Mask; 4]>>);
impl std::ops::Deref for Spare {
    type Target = [Mask; 4];
    fn deref(&self) -> &Self::Target {
        static EMPTY: std::sync::LazyLock<[Mask; 4]> = std::sync::LazyLock::new(Default::default);
        self.0.as_deref().unwrap_or(&EMPTY)
    }
}
impl std::ops::DerefMut for Spare {
    fn deref_mut(&mut self) -> &mut Self::Target {
        std::sync::Arc::make_mut(self.0.get_or_insert_with(Default::default))
    }
}
impl PartialEq for Spare {
    fn eq(&self, b: &Self) -> bool {
        self.0.is_none() && b.0.is_none() || **self == **b
    }
}
impl Serialize for Spare {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(s)
    }
}
const SLOTS: usize = 6;
fn more_masks<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Spare, D::Error> {
    let masks = Vec::<Mask>::deserialize(d)?;
    if !matches!(masks.len(), 2 | 4) {
        return Err(serde::de::Error::custom("invalid mask bank"));
    }
    let mut out = [Mask::default(); 4];
    out[..masks.len()].copy_from_slice(&masks);
    Ok(Spare(
        (out != [Mask::default(); 4]).then(|| std::sync::Arc::new(out)),
    ))
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
enum Kind {
    #[default]
    Off,
    Wand,
    Eye,
    Portrait,
    Foreground,
    Sky,
    Lasso,
    Linear,
    Radial,
    Brush,
    Depth,
    Luminance,
    Color,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Mask {
    #[serde(skip_serializing_if = "Option::is_none")]
    band: Option<[u8; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    colors: Option<ranges::Samples>,
    #[serde(skip_serializing_if = "portrait::Params::empty")]
    portrait: portrait::Params,
    #[serde(skip_serializing_if = "local::Local::empty")]
    local: local::Local,
    #[serde(skip_serializing_if = "selection::Options::empty")]
    select: selection::Options,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    locked: bool,
    name: [u8; 16],
    hidden: bool,
    operation: u8,
    flow: u8,
    #[serde(skip_serializing_if = "brush::unstyled")]
    stroke_v1: [[u8; 2]; brush::CAPACITY],
    kind: Kind,
    invert: bool,
    feather: u8,
    radius: u8,
    center: u16,
    range: u8,
    exposure: i16,
    saturation: i8,
    count: u8,
    #[serde(
        serialize_with = "brush::write_array",
        deserialize_with = "brush::read_starts"
    )]
    starts: [i8; brush::VERTICES],
    edge: [u16; brush::CAPACITY],
    #[serde(skip_serializing_if = "handles::zero")]
    offset_v1: [[i8; 2]; 2],
    axis: u8,
    light: [i8; 5],
    #[serde(
        serialize_with = "brush::write_array",
        deserialize_with = "brush::read_points"
    )]
    points: [[u16; 2]; brush::VERTICES],
}
impl Default for Mask {
    fn default() -> Self {
        Self {
            portrait: Default::default(),
            band: None,
            colors: None,
            local: Default::default(),
            select: Default::default(),
            locked: false,
            name: [0; 16],
            hidden: false,
            operation: 0,
            flow: 100,
            stroke_v1: [[0; 2]; brush::CAPACITY],
            kind: Kind::Off,
            invert: false,
            feather: 50,
            radius: 6,
            center: 50,
            range: 25,
            exposure: 0,
            saturation: 0,
            count: 0,
            starts: [0; brush::VERTICES],
            edge: [0; brush::CAPACITY],
            offset_v1: [[0; 2]; 2],
            axis: 100,
            light: [0; 5],
            points: [[0; 2]; brush::VERTICES],
        }
    }
}
impl Advanced {
    pub(crate) fn has_source_paths(&self) -> bool {
        self.spots.iter().any(|spot| spot.source.is_some())
    }
    pub fn keep_masks(&mut self, old: &Self) {
        self.depth = old.depth.clone();
        self.groups = old.groups.clone();
        self.adobe_masks = old.adobe_masks.clone();
        self.masks = old.masks;
        self.more = old.more.clone();
        self.spots = old.spots.clone();
    }
}
pub(crate) fn proof_test_mask(a: &mut Advanced) {
    let mut m = Mask {
        kind: Kind::Radial,
        axis: 70,
        exposure: 150,
        count: 2,
        ..Default::default()
    };
    m.points[0] = pack(vec2(0.5, 0.5));
    m.points[1] = pack(vec2(0.68, 0.5));
    a.masks[0] = m;
}

// Curves and color grading run per pixel without additional image buffers.
pub(crate) fn color_only(a: &Advanced) -> bool {
    let d = Advanced::default();
    a.depth == d.depth
        && a.effects == d.effects
        && a.groups.is_none()
        && a.masks == d.masks
        && a.more == d.more
        && a.finish == d.finish
        && a.spots == d.spots
        && a.visualize.is_none()
}

#[test]
fn parallel_color_excludes_spatial_effects() {
    let mut a = Advanced::default();
    a.curves[0][2] = -8;
    a.grade[0] = [220, 12];
    assert!(color_only(&a));
    a.effects[0] = 10;
    assert!(!color_only(&a));
}

pub fn neutral(a: &Advanced) -> bool {
    *a == Advanced::default()
}
pub fn valid(a: &Advanced) -> bool {
    a.point_color.is_none_or(|p| p.valid())
        && (a.point_samples.is_empty() || a.point_color.is_some())
        && a.point_samples.len() < point_color::LIMIT
        && a.point_samples.iter().all(|p| p.valid())
        && a.regions.valid()
        && a.curve_inputs.valid()
        && a.free_curves
            .as_ref()
            .is_none_or(|v| v.iter().all(|points| point_curve::valid_points(points)))
        && a.curves.iter().all(|c| {
            c.iter()
                .enumerate()
                .all(|(i, &y)| (0..=256).contains(&(i as i32 * 32 + y as i32)))
        })
        && a.mixer
            .iter()
            .flatten()
            .chain(a.effects.iter())
            .all(|v| (-100..=100).contains(v))
        && a.grade
            .iter()
            .all(|[h, s]| (0..=360).contains(h) && (0..=100).contains(s))
        && (0..=360).contains(&a.global[0])
        && (0..=100).contains(&a.global[1])
        && (-100..=100).contains(&a.balance)
        && (-50..=50).contains(&a.blend_offset)
        && a.lightness.iter().all(|v| (-100..=100).contains(v))
        && a.finish.valid()
        && a.spots.iter().all(|s| {
            (1..=100).contains(&s.radius)
                && s.feather <= 100
                && s.opacity <= 100
                && s.used as usize <= s.path.len()
                && (s.source.is_none() || (s.used > 0 && s.to.is_some() && s.from.is_some()))
        })
        && (a.groups.is_none()
            || a.masks
                .iter()
                .chain(a.more.iter())
                .all(|m| *m == Mask::default()))
        && a.layer_refs().all(|(_, m)| {
            if (m.kind == Kind::Depth && a.depth.empty())
                || !m.portrait.valid()
                || !m.local.valid()
                || !m.select.valid()
                || m.flow > 100
                || m.operation > 3
                || std::str::from_utf8(&m.name).is_err()
            {
                return false;
            }
            m.count as usize <= m.points.len()
                && (handles::zero(&m.offset_v1)
                    || (matches!(m.kind, Kind::Linear | Kind::Radial)
                        && m.count == 2
                        && m.offset_v1.iter().flatten().all(|v| v.unsigned_abs() <= 8)))
                && m.starts.iter().enumerate().all(|(i, &v)| {
                    v.unsigned_abs() <= 50
                        || (m.kind == Kind::Brush
                            && i > 0
                            && i < m.count as usize
                            && (51..=100).contains(&v))
                })
                && m.strokes() <= brush::CAPACITY
                && m.stroke_v1.iter().all(|&[f, v]| {
                    (f == 0 && v == 0)
                        || (m.kind == Kind::Brush && (1..=101).contains(&f) && v <= 100)
                })
                && m.light.iter().all(|v| v.unsigned_abs() <= 100)
                && m.feather <= 100
                && m.band
                    .is_none_or(|b| m.kind.tonal() && b.is_sorted() && b[3] <= 100)
                && m.colors.is_none_or(|v| m.kind == Kind::Color && v.valid())
                && (5..=200).contains(&m.axis)
                && (1..=50).contains(&m.radius)
                && (1..=100).contains(&m.range)
                && m.center <= if m.kind == Kind::Color { 360 } else { 100 }
                && (-300..=300).contains(&m.exposure)
                && (-100..=100).contains(&m.saturation)
        })
}
pub fn halo(a: &Advanced) -> u32 {
    10 * u32::from(a.effects[1] != 0) + 2 * u32::from(a.effects[0] != 0)
}

struct Projection {
    size: Vec2,
    oriented: Vec2,
    zoom: f32,
    turn: u8,
    sin: f32,
    cos: f32,
    crop: Vec2,
    extent: Vec2,
    lens: Lens,
}
impl Projection {
    fn new(r: Recipe, source: [u32; 2]) -> Self {
        Self::borrowed(&r, source)
    }
    fn borrowed(r: &Recipe, source: [u32; 2]) -> Self {
        let size = vec2(source[0].max(1) as f32, source[1].max(1) as f32);
        let oriented = if r.turns % 2 == 1 {
            vec2(size.y, size.x)
        } else {
            size
        };
        let [l, t, a, b] = r.crop;
        let (sin, cos) = r.angle.to_radians().sin_cos();
        let zoom = cos.abs() + sin.abs() * (oriented.x / oriented.y).max(oriented.y / oriented.x);
        Self {
            size,
            oriented,
            turn: r.turns,
            zoom,
            sin,
            cos,
            crop: vec2(l, t),
            extent: vec2(1. - l - a, 1. - t - b),
            lens: Lens::borrowed(r, size.x, size.y),
        }
    }
    fn map(&self, p: Vec2) -> Vec2 {
        let d = (p * self.extent + self.crop - Vec2::splat(0.5)) * self.oriented / self.zoom;
        let (u, v) = self
            .lens
            .project(d.x, d.y, self.oriented.x, self.oriented.y);
        let (u, v) = (self.cos * u + self.sin * v, self.cos * v - self.sin * u);
        let (u, v) = match self.turn % 4 {
            1 => (v, -u),
            2 => (-u, -v),
            3 => (-v, u),
            _ => (u, v),
        };
        let (x, y, _) = self.lens.map(u, v);
        vec2(x, y) / self.size + Vec2::splat(0.5)
    }
    fn aspect(&self) -> Vec2 {
        self.size / self.size.min_elem()
    }
}

fn combine(w: f32, next: f32, op: u8) -> f32 {
    match op {
        1 => w + (1. - w) * next,
        2 => w * (1. - next),
        3 => w * next,
        _ => next,
    }
}
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn luma([r, g, b]: [f32; 3]) -> f32 {
    r * 0.2126 + g * 0.7152 + b * 0.0722
}
fn hsl([r, g, b]: [f32; 3]) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let l = (max + min) * 0.5;
    if d < 1e-6 {
        return [0., 0., l];
    }
    let h = if max == r {
        (g - b) / d
    } else if max == g {
        2. + (b - r) / d
    } else {
        4. + (r - g) / d
    };
    [
        (h * 60.).rem_euclid(360.),
        d / (1. - (2. * l - 1.).abs()).max(1e-6),
        l,
    ]
}
fn rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = s * l.min(1. - l);
    [0., 8., 4.].map(|n| {
        let k = (n + h / 30.).rem_euclid(12.);
        l - c * (k - 3.).min(9. - k).clamp(-1., 1.)
    })
}
const HUES: [f32; 9] = [0., 30., 60., 120., 180., 240., 275., 320., 360.];
fn nearest_color(h: f32) -> usize {
    let i = HUES[1..].iter().position(|&x| x >= h).unwrap_or(7);
    if h - HUES[i] < HUES[i + 1] - h {
        i
    } else {
        (i + 1) % 8
    }
}
fn mixer(c: [f32; 3], mix: &[[i8; 3]; 8]) -> [f32; 3] {
    let [h, s, l] = hsl(c);
    if s < 1e-6 {
        return c;
    }
    let i = HUES[1..].iter().position(|&x| x >= h).unwrap_or(7);
    let t = smooth((h - HUES[i]) / (HUES[i + 1] - HUES[i]));
    let m = |k: usize| (mix[i][k] as f32 * (1. - t) + mix[(i + 1) % 8][k] as f32 * t) * 0.01;
    rgb(
        h + m(0) * 45.,
        (s * (1. + m(1))).clamp(0., 1.),
        (l + m(2) * s * l.min(1. - l)).clamp(0., 1.),
    )
}
fn curve(c: &[i16; 9], v: f32) -> f32 {
    let x = v.clamp(0., 1.) * 8.;
    let i = (x as usize).min(7);
    let t = x - i as f32;
    let at = |i: usize| i as f32 / 8. + c[i] as f32 / 256.;
    let (a, b) = (at(i), at(i + 1));
    let slope = |x: f32, y: f32| {
        if x * y <= 0. {
            0.
        } else {
            2. * x * y / (x + y)
        }
    };
    let u = if i == 0 {
        b - a
    } else {
        slope(a - at(i - 1), b - a)
    };
    let w = if i == 7 {
        b - a
    } else {
        slope(b - a, at(i + 2) - b)
    };
    a + (b - a) * smooth(t) + t * (1. - t) * (u * (1. - t) - w * t)
}
fn point(p: [u16; 2]) -> Vec2 {
    vec2(p[0] as f32, p[1] as f32) / 65535.
}
fn pack(p: Vec2) -> [u16; 2] {
    [p.x, p.y].map(|v| (v * 65535.).round() as u16)
}
impl Mask {
    fn spatial(&self) -> bool {
        matches!(
            self.kind,
            Kind::Linear | Kind::Radial | Kind::Brush | Kind::Eye | Kind::Portrait
        )
    }
    fn weight(&self, p: Vec2, aspect: Vec2, c: [f32; 3]) -> f32 {
        let a = self.anchor(0) * aspect;
        let d = self.anchor(1) * aspect - a;
        let rel = p * aspect - a;
        let soft = self.feather as f32 * 0.01;
        if self.spatial() && (self.count == 0 || (self.kind != Kind::Brush && d.length_sq() < 1e-8))
        {
            return 0.;
        }
        let w = match self.kind {
            Kind::Depth | Kind::Off | Kind::Foreground | Kind::Sky | Kind::Lasso | Kind::Wand => {
                return 0.;
            }
            Kind::Eye | Kind::Portrait => portrait::coverage(self, d, rel, c, soft),
            Kind::Linear => 1. - smooth((rel.dot(d) / d.length_sq() - 0.5) / soft.max(0.001) + 0.5),
            Kind::Radial => {
                let radius = if self.axis == 100 {
                    rel.length() / d.length()
                } else {
                    vec2(
                        rel.dot(d),
                        (rel.x * d.y - rel.y * d.x) * 100. / self.axis as f32,
                    )
                    .length()
                        / d.length_sq()
                };
                smooth((1. - radius) / soft.max(0.001))
            }
            Kind::Brush => self.brush_weight(p * aspect, aspect, soft, c),
            Kind::Luminance | Kind::Color => {
                let diff = if self.kind == Kind::Color {
                    if let Some(colors) = self.colors {
                        colors.distance(c)
                    } else {
                        let [h, s, _] = hsl(c);
                        if s < 0.015 {
                            return if self.invert { 1. } else { 0. };
                        }
                        let d = (h - self.center as f32).abs();
                        d.min(360. - d) / 1.8
                    }
                } else {
                    let v = luma(c) * 100.;
                    if let Some(band) = self.band {
                        let w = ranges::coverage(band, v);
                        return if self.invert { 1. - w } else { w };
                    }
                    (v - self.center as f32).abs()
                };
                smooth((1. - diff / self.range as f32) / soft.max(0.001))
            }
        };
        if self.invert { 1. - w } else { w }
    }
}

// Two box-filter bands use integer sums to keep full and tiled renders identical.
fn contrast(img: &mut Linear, radius: usize, gain: f32) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let span = 2 * radius + 1;
    let mut ring = vec![vec![0u32; w]; span];
    let mut total = vec![0u32; w];
    let pixels: &mut [u16] = img.as_mut();
    let mut next = 0;
    for y in 0..h {
        while next <= y + 2 * radius {
            let sy = next.saturating_sub(radius).min(h - 1);
            let line = &mut ring[next % span];
            let lum = |x: usize| {
                let i = (sy * w + x) * 3;
                (54 * pixels[i] as u32 + 183 * pixels[i + 1] as u32 + 19 * pixels[i + 2] as u32)
                    >> 8
            };
            let mut sum = (0..span)
                .map(|k| lum(k.saturating_sub(radius).min(w - 1)))
                .sum::<u32>();
            for x in 0..w {
                total[x] = total[x] - line[x] + sum;
                line[x] = sum;
                sum = sum - lum(x.saturating_sub(radius)) + lum((x + radius + 1).min(w - 1));
            }
            next += 1;
        }
        for (x, p) in pixels[3 * w * y..3 * w * (y + 1)]
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .enumerate()
        {
            let val = luma(p.map(f32::from));
            let blur = total[x] as f32 / (span * span) as f32;
            let delta = (val - blur) * gain;
            for k in p {
                *k = (*k as f32 + delta + 0.5) as u16;
            }
        }
    }
}

pub fn apply(
    img: &mut Linear,
    r: Recipe,
    scale: f32,
    area: [u32; 4],
    source: [u32; 2],
    output: [u32; 2],
) {
    apply_source(img, r, scale, area, source, output, None, None)
}
fn active(m: &Mask) -> bool {
    m.operation == 0
        && !m.hidden
        && m.kind != Kind::Off
        && (m.exposure != 0
            || m.saturation != 0
            || m.light != [0; 5]
            || !m.local.empty()
            || m.portrait.red > 0)
}

// Keep every constituent of an adjusted group. A subtract or intersect
// component changes coverage even when its own adjustments are all zero.
fn rendered_masks(a: &Advanced) -> impl Iterator<Item = &Mask> {
    let mut enabled = false;
    a.layer_refs().filter_map(move |(_, m)| {
        if m.operation == 0 {
            enabled = active(m);
        }
        (enabled && !m.hidden && m.kind != Kind::Off).then_some(m)
    })
}

pub(crate) fn overlay_only(old: &Recipe, new: &Recipe) -> bool {
    let a = &old.advanced;
    let b = &new.advanced;
    // Do not ignore depth maps or spot repairs when comparing the recipes.
    let mut candidate = new.clone();
    candidate.advanced.masks = a.masks;
    candidate.advanced.more = a.more.clone();
    candidate.advanced.groups = a.groups.clone();
    if candidate != *old || linear(a) != linear(b) {
        return false;
    }
    let mut previous = rendered_masks(a).peekable();
    if previous.peek().is_some() {
        // Match the source sampling decision in apply_source as well.
        let source = |a: &Advanced| {
            a.layer_refs().any(|(_, m)| {
                (m.operation == 0 || (!m.hidden && m.kind != Kind::Off)) && m.needs_source()
            })
        };
        if source(a) != source(b) {
            return false;
        }
    }
    previous.eq(rendered_masks(b))
}

pub fn apply_source(
    img: &mut Linear,
    r: Recipe,
    scale: f32,
    area: [u32; 4],
    source: [u32; 2],
    output: [u32; 2],
    original: Option<&Linear>,
    token: Option<&crate::speed::Cancel>,
) {
    let a = &r.advanced;
    if neutral(a) || img.width() == 0 || img.height() == 0 {
        return;
    }
    for (radius, &gain) in [2., 10.].into_iter().zip(&a.effects) {
        if gain != 0 {
            contrast(
                img,
                (radius * scale).round().max(1.) as usize,
                gain as f32 * 0.008 * scale.sqrt(),
            )
        }
    }
    let haze = a.effects[2] as f32 * 0.01;
    let grade = a.grade.iter().any(|g| g[1] != 0) || a.global[1] != 0 || a.lightness != [0; 4];
    let global = rgb(a.global[0] as f32, a.global[1] as f32 * 0.01, 0.5);
    let global = global.map(|v| (v - luma(global)) * 0.45);
    let tints = a.grade.map(|[h, s]| {
        let tint = rgb(h as f32, s as f32 * 0.01, 0.5);
        let y = luma(tint);
        tint.map(|v| (v - y) * 0.45)
    });
    let curves = a.regions.active()
        || a.curves != [[0; 9]; 4]
        || !a.curve_inputs.untouched()
        || a.free_curves.is_some();
    let tables: Vec<Vec<u16>> = if curves {
        let splines: [_; 4] = std::array::from_fn(|i| a.spline(i));
        (1..=3)
            .map(|i| {
                (0..=65535)
                    .map(|k| {
                        (splines[i].sample(splines[0].sample(a.regions.map(k as f32 / 65535.)))
                            * 65535.)
                            .round() as u16
                    })
                    .collect()
            })
            .collect()
    } else {
        vec![]
    };
    let mixed = a.mixer != [[0; 3]; 8];
    let points: Vec<_> = a
        .point_color
        .iter()
        .chain(&a.point_samples)
        .enumerate()
        .filter(|(i, p)| p.active() || a.visualize == Some(*i as u8))
        .map(|(i, p)| (p, p.center(), a.visualize == Some(i as u8)))
        .collect();
    let masks: Vec<_> = if a.layer_refs().any(|(_, m)| active(m)) {
        a.layer_refs()
            .map(|(_, m)| m)
            .filter(|m| m.operation == 0 || (!m.hidden && m.kind != Kind::Off))
            .map(|m| {
                (
                    m,
                    if m.local.linear {
                        0.
                    } else {
                        (m.exposure as f32 / 220.).exp2() - 1.
                    },
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    if !a.finish.active()
        && !curves
        && !mixed
        && a.visualize.is_none()
        && points.is_empty()
        && !grade
        && haze == 0.
        && masks.is_empty()
    {
        return;
    }
    let projection = Projection::new(r.clone(), source);
    let fields: Vec<_> = masks
        .iter()
        .map(|(m, _)| selection::Prepared::new(m, a, projection.aspect(), original, token))
        .collect();
    if token.is_some_and(crate::speed::cancelled) {
        return;
    }
    let source_pixels = original;
    let original = original.filter(|_| masks.iter().any(|(m, _)| m.needs_source()));
    let size = vec2(output[0] as f32, output[1] as f32);
    let width = img.width() as usize;
    let height = img.height() as usize;
    let run = |start: usize, pixels: &mut [u16]| {
        for (row, line) in pixels.chunks_exact_mut(width * 3).enumerate() {
            if token.is_some_and(crate::speed::cancelled) {
                return;
            }
            for (x, pixel) in line.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let mut c: [f32; 3] = std::array::from_fn(|k| {
                    let v = if curves {
                        tables[k][pixel[k] as usize]
                    } else {
                        pixel[k]
                    };
                    v as f32 / 65535.
                });
                // Diagnostic slots 0..8 are Point Color samples, 8..16 are HSL bands.
                if let Some(slot @ 8..=15) = a.visualize {
                    let [h, _, _] = hsl(c);
                    let i = HUES[1..].iter().position(|&x| x >= h).unwrap_or(7);
                    let t = smooth((h - HUES[i]) / (HUES[i + 1] - HUES[i]));
                    let band = usize::from(slot - 8);
                    let weight = if i == band {
                        1. - t
                    } else if (i + 1) % 8 == band {
                        t
                    } else {
                        0.
                    };
                    let result = mixer(c, &a.mixer);
                    let gray = luma(result);
                    *pixel = result.map(|v| {
                        ((gray + (v - gray) * weight).clamp(0., 1.) * 65535.).round() as u16
                    });
                    continue;
                }
                if mixed {
                    c = mixer(c, &a.mixer)
                }
                if !points.is_empty() {
                    let input = c;
                    for &(point, center, show) in &points {
                        if show {
                            let weight = point.weight(hsl(input), center);
                            let gray = luma(input);
                            c = input.map(|v| gray + (v - gray) * weight);
                            break;
                        }
                        // Measure every sample against the same pre-correction colour.
                        let adjusted = point.apply(input, center);
                        for k in 0..3 {
                            c[k] += adjusted[k] - input[k];
                        }
                    }
                    c = c.map(|v| v.clamp(0., 1.));
                    if a.visualize.is_some() {
                        *pixel = c.map(|v| (v * 65535.).round() as u16);
                        continue;
                    }
                }
                if grade {
                    let y = luma(c);
                    let weights = grade_weights(y, a.balance, a.blend_offset);
                    let light = (a.lightness[3] as f32
                        + weights
                            .iter()
                            .zip(a.lightness)
                            .map(|(w, l)| w * l as f32)
                            .sum::<f32>())
                        * 0.003;
                    for k in 0..3 {
                        c[k] += global[k] + light;
                    }
                    for (i, color) in tints.iter().enumerate() {
                        for k in 0..3 {
                            c[k] += color[k] * weights[i];
                        }
                    }
                }
                if haze != 0. {
                    let veil = haze * c[0].min(c[1]).min(c[2]).clamp(0., 0.85) * 0.7;
                    c = c.map(|v| (v - veil) / (1. - veil));
                }
                if !masks.is_empty() {
                    let xy = vec2(
                        (x + area[0] as usize) as f32 + 0.5,
                        (start + row + area[1] as usize) as f32 + 0.5,
                    );
                    let p = projection.map(xy / size);
                    let base = c.map(|v| v.clamp(0., 1.));
                    let raw = original.map(|src| source_color(src, p)).unwrap_or(base);
                    let mut i = 0;
                    while i < masks.len() {
                        let (m, ev) = masks[i];
                        i += 1;
                        if !active(m) {
                            continue;
                        }
                        let mut w = fields[i - 1].sample(
                            m,
                            p,
                            projection.aspect(),
                            if m.locked { raw } else { base },
                        ) * m.flow as f32
                            * 0.01;
                        while i < masks.len() && masks[i].0.operation != 0 {
                            let f = masks[i].0;
                            let next = fields[i].sample(
                                f,
                                p,
                                projection.aspect(),
                                if f.locked { raw } else { base },
                            ) * f.flow as f32
                                * 0.01;
                            w = combine(w, next, f.operation);
                            i += 1;
                        }
                        w *= m.local.amount();
                        if w <= 0. {
                            continue;
                        }
                        let y = luma(c);
                        c = c.map(|v| {
                            (v + (v - y) * w * m.saturation as f32 * 0.01) * (1. + ev * w)
                        });
                        if m.light != [0; 5] {
                            let [contrast, high, low, temp, tint] = m.light.map(f32::from);
                            let (temp, tint) = if m.local.linear {
                                (0., 0.)
                            } else {
                                (temp, tint)
                            };
                            let cast = [temp - 0.25 * tint, -0.65 * tint, -temp - 0.25 * tint];
                            for (v, bias) in c.iter_mut().zip(cast) {
                                let t = v.clamp(0., 1.);
                                let b = 1. - t;
                                let shadow = if low > 0. {
                                    0.003 * t.sqrt() * b * b
                                } else {
                                    0.011 * t * b.powi(5)
                                };
                                *v += w
                                    * (contrast * 0.022 * t * b * (t - 0.47)
                                        + high * (0.00055 * t + 0.009 * t.powi(5) * b)
                                        + low * shadow
                                        + bias * 0.006 * t * b);
                            }
                        }
                        if m.kind == Kind::Eye && m.portrait.red > 0 {
                            let neutral = (c[1] + c[2]) * 0.5;
                            c[0] -= (c[0] - neutral).max(0.)
                                * w
                                * (m.portrait.red as f32 / 100.)
                                * smooth((c[0] - neutral) * 5.);
                        }
                        if !m.local.empty() {
                            m.local.apply(&mut c, w, p, source_pixels);
                        }
                    }
                }
                if a.finish.active() {
                    let xy = vec2(
                        (x + area[0] as usize) as f32 + 0.5,
                        (start + row + area[1] as usize) as f32 + 0.5,
                    );
                    c = a.finish.apply(c, xy, size, scale, r.finish_process, || {
                        source_pixels.map_or(0., |src| fringe_edge(src, projection.map(xy / size)))
                    });
                }
                *pixel = c.map(|v| (v * 65535. + 0.5) as u16);
            }
        }
    };
    if width * height < 180_000 {
        run(0, img.as_mut());
        return;
    }
    let n = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(5);
    let lines = height.div_ceil(n);
    std::thread::scope(|scope| {
        for (i, pixels) in img.as_mut().chunks_mut(width * 3 * lines).enumerate() {
            let run = &run;
            if i + 1 == n {
                run(i * lines, pixels);
            } else {
                scope.spawn(move || run(i * lines, pixels));
            }
        }
    });
}

// Preserve the original grading weights at the default balance and blending.
fn grade_weights(y: f32, balance: i8, blend: i8) -> [f32; 3] {
    let y = y.clamp(0., 1.);
    let y = y + balance as f32 * 0.009 * y * (1. - y);
    let raw = [(1. - y).powi(2), 2. * y * (1. - y), y * y];
    if blend == 0 {
        return raw;
    }
    let mix = blend.unsigned_abs() as f32 / 50.;
    let target = if blend > 0 {
        // Widen overlap without losing the endpoints or cancelling Balance.
        let mid = (4. / 3.) * y * (1. - y);
        [(1. - y) * (1. - mid), mid, y * (1. - mid)]
    } else {
        let narrow = raw.map(|v| v * v * v);
        let sum = narrow.iter().sum::<f32>();
        narrow.map(|v| v / sum)
    };
    std::array::from_fn(|i| raw[i] + mix * (target[i] - raw[i]))
}
#[derive(PartialEq)]
struct MatteKey {
    recipe: Recipe,
    view: MatteView,
}
#[derive(PartialEq)]
struct MatteView {
    map: bool,
    image: Rect,
    area: Rect,
    source: usize,
    dimensions: [u32; 2],
    slot: usize,
    solo: bool,
    blue: bool,
    histogram: bool,
    clip: bool,
    edges: bool,
    live: bool,
}
#[derive(Default)]
pub struct Controls {
    pub(crate) eyes: crate::camera::eyes::Eyes,
    pub(crate) pen_pressure: bool,
    depth_reader: depth::Reader,
    matte: Option<(Box<MatteKey>, egui::TextureHandle)>,
    dust: bool,
    pub(crate) sensitivity: Option<u8>,
    target_axis: usize,
    per_colour: bool,
    point_mode: bool,
    sample: usize,
    replace_sample: bool,
    show_range: bool,
    all_axes: bool,
    single_wheel: bool,
    split: bool,
    target_start: Option<(f32, i16)>,
    spot_origin: Option<egui::Pos2>,
    pending_spot: Option<Spot>,
    manual_spot: bool,
    hide_repairs: bool,
    refresh_source: bool,
    move_source: bool,
    edit_source: bool,
    source_drag: Option<usize>,
    moving_drag: bool,
    source_grab: Vec2,
    spot: usize,
    pub(crate) overlay: usize,
    pub(crate) keep_overlay_on_adjustment: bool,
    manual_overlay: bool,
    reveal_tool: bool,
    reveal_mask_row: bool,
    overlay_hidden: bool,
    last_overlay: usize,
    brushes: picker::Brushes,
    folded: std::collections::BTreeSet<u64>,
    floating_masks: bool,
    mask_list_host: Option<bool>,
    mask_picker: Option<groups_ui::Action>,
    thumbs: thumbnails::Strip,
    component_only: bool,
    mask_hist: bool,
    range_map: bool,
    mask_clip: bool,
    bins: [u32; 32],
    face_mode: usize,
    refit_eye: Option<u64>,
    fit_note: String,
    guide: usize,
    hide_guides: bool,
    guide_origin: Option<Vec2>,
    loupe: bool,
    edge_aware: bool,
    redraw_gradient: Option<u64>,
    gradient: Option<(handles::Drag, u64, Box<Mask>)>,
    mask_base: Option<Box<(usize, Recipe, Linear)>>,
    sampled: Option<usize>,
    section: usize,
    curve_initialized: bool,
    regional: bool,
    region_drag: Option<(usize, i16, f32)>,
    channel: usize,
    color: usize,
    tone: usize,
    mask_id: u64,
    mask: usize,
    drawing: bool,
    erase: bool,
    painting: bool,
    mask_press: Option<egui::Pos2>,
    knot: Option<usize>,
    curve_guides: bool,
}
impl Controls {
    #[cfg(test)]
    pub(crate) fn select_point_curve_for_test(&mut self) {
        self.curve_initialized = true;
        self.regional = false;
        self.channel = 0;
    }
    pub(crate) fn mask_drag_active(&self) -> bool {
        self.gradient.is_some() || self.painting
    }
    #[cfg(test)]
    pub(crate) fn start_drag_test(&mut self, r: &mut Recipe, radial: Option<bool>) {
        r.advanced.masks[0].kind = match radial {
            Some(true) => Kind::Radial,
            Some(false) => Kind::Linear,
            None => Kind::Brush,
        };
        *self = Self {
            drawing: true,
            section: 4,
            overlay: 2,
            mask_id: 1,
            ..Default::default()
        };
    }
    fn overlay_mode(&self) -> usize {
        if self.overlay_hidden && !self.manual_overlay && !self.keep_overlay_on_adjustment {
            2
        } else {
            self.overlay
        }
    }
    fn choose_overlay(&mut self, mode: usize) {
        if self.overlay != 2 {
            self.last_overlay = self.overlay;
        }
        self.overlay = mode;
        self.manual_overlay = true;
        self.overlay_hidden = false;
        self.drawing = true;
    }
    fn toggle_overlay(&mut self) {
        let mode = if self.overlay_mode() == 2 {
            if self.overlay != 2 {
                self.overlay
            } else {
                self.last_overlay
            }
        } else {
            2
        };
        self.choose_overlay(mode);
    }
    pub fn section(&self) -> usize {
        self.section
    }
    pub(crate) fn full_brush_smoke(&mut self, a: &mut Advanced) {
        self.open(4);
        self.mask = 0;
        self.mask_id = a.layer_refs().next().unwrap().0;
        let m = a.mask_mut(0);
        *m = Mask {
            kind: Kind::Brush,
            locked: true,
            radius: 3,
            ..Default::default()
        };
        for i in 0..brush::CAPACITY {
            let at = vec2(0.25 + 0.02 * i as f32, 0.35);
            m.begin(pack(at), false);
            m.append_point(pack(at + vec2(0., 0.23)), 0);
        }
        self.drawing = true;
        self.reveal_tool = true;
    }
    pub(crate) fn gradient_smoke(&mut self, a: &mut Advanced, radial: bool) {
        self.open(4);
        self.mask = 0;
        self.mask_id = a.layer_refs().next().unwrap().0;
        let m = a.mask_mut(0);
        *m = Mask {
            kind: if radial { Kind::Radial } else { Kind::Linear },
            locked: true,
            count: 2,
            feather: 100,
            axis: 12,
            ..Default::default()
        };
        m.set_anchor(0, vec2(0.94, 0.025));
        m.set_anchor(1, vec2(0.99, 0.025));
        self.drawing = true;
        self.reveal_tool = true;
    }
    pub(crate) fn foreground_smoke(&mut self, a: &mut Advanced) {
        self.open(4);
        self.mask = 0;
        self.mask_id = a.layer_refs().next().unwrap().0;
        let m = a.mask_mut(0);
        *m = Mask {
            kind: Kind::Foreground,
            locked: true,
            count: 2,
            radius: 2,
            ..Default::default()
        };
        m.select.texture = true;
        m.points[0] = pack(vec2(0.16, 0.06));
        m.points[1] = pack(vec2(0.66, 0.72));
        m.begin(pack(vec2(0.43, 0.35)), false);
        m.append_point(pack(vec2(0.49, 0.46)), 0);
        m.begin(pack(vec2(0.25, 0.15)), true);
        m.append_point(pack(vec2(0.35, 0.14)), 0);
        self.drawing = true;
        self.reveal_tool = true;
    }
    pub(crate) fn display_section(&mut self, i: usize) -> (usize, bool) {
        let saved = (self.section, self.drawing);
        self.section = i;
        self.drawing = false;
        saved
    }
    pub(crate) fn restore_display_section(&mut self, saved: (usize, bool)) {
        (self.section, self.drawing) = saved;
    }
    pub fn open(&mut self, i: usize) {
        self.stop();
        if i != 4 {
            self.thumbs = Default::default();
        }
        self.section = i;
        if i == 5 {
            self.drawing = true;
            self.move_source = false;
        }
        self.split = false;
        self.knot = None;
    }
    pub(crate) fn rollback_gradient(&mut self, r: &mut Recipe) -> bool {
        let Some((_, id, before)) = self.gradient.take() else {
            return false;
        };
        let index = r.advanced.layer_refs().position(|(key, _)| key == id);
        if let Some(i) = index {
            *r.advanced.mask_mut(i) = *before;
        }
        self.stop();
        true
    }
    pub fn cancel_drag(&mut self) {
        self.refit_eye = None;
        self.mask_press = None;
        self.guide_origin = None;
        self.gradient = None;
        self.redraw_gradient = None;
        self.target_start = None;
        self.spot_origin = None;
        self.source_drag = None;
        self.moving_drag = false;
        self.painting = false;
    }
    pub fn drawing(&self) -> bool {
        self.mask_picker.is_none() && self.drawing
    }
    pub fn dust(&self) -> bool {
        self.dust && self.section == 5
    }
    pub fn stop(&mut self) {
        self.mask_picker = None;
        self.refit_eye = None;
        self.fit_note.clear();
        self.mask_press = None;
        self.guide_origin = None;
        self.matte = None;
        self.mask_base = None;
        self.gradient = None;
        self.redraw_gradient = None;
        self.target_start = None;
        self.spot_origin = None;
        self.edit_source = false;
        self.source_drag = None;
        self.moving_drag = false;
        if self.section == 6 {
            self.section = 5;
        }
        self.drawing = false;
        self.painting = false;
        self.erase = false;
    }
}

fn slider<T: egui::emath::Numeric>(
    ui: &mut Ui,
    name: &str,
    v: &mut T,
    range: std::ops::RangeInclusive<T>,
    reset: T,
) {
    ui.horizontal(|ui| {
        let old = *v;
        let label = ui.add_sized(
            [74., 18.],
            egui::Label::new(name).sense(egui::Sense::click()),
        );
        ui.spacing_mut().slider_width = (ui.available_width() - 54.).max(40.);
        let slider = ui.add(egui::Slider::new(v, range));
        if crate::camera::slider_reset(ui, &label, name)
            || crate::camera::slider_reset(ui, &slider, name)
        {
            *v = reset;
        }
        label.on_hover_text("Double-click the name to reset");
        slider.on_hover_text("Double-click the slider to reset");
        if *v != old {
            ui.ctx().request_repaint();
        }
    });
}

// Global adjustments use a full-width track with the value beside its label.
fn global_slider<T: egui::emath::Numeric>(
    ui: &mut Ui,
    name: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
    reset: T,
) {
    ui.scope(|ui| {
        let touch = ui.spacing().interact_size.y >= 30.;
        ui.spacing_mut().item_spacing.y = 0.;
        ui.spacing_mut().button_padding.y = 0.;
        if !touch {
            let font = egui::TextStyle::Small.resolve(ui.style());
            ui.style_mut().override_font_id = Some(font);
            ui.spacing_mut().interact_size.y = 18.;
        }
    ui.horizontal(|ui| {
        let label = ui.add(egui::Label::new(name).sense(egui::Sense::click()));
        if crate::camera::slider_reset(ui, &label, name) {
            *value = reset;
        }
        label.on_hover_text("Double-click the name to reset");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(egui::DragValue::new(value).range(range.clone()));
        });
    });
    let min = range.start().to_f64() as f32;
    let max = range.end().to_f64() as f32;
    let previous_width = ui.spacing().slider_width;
    let previous_height = ui.spacing().interact_size.y;
    if !touch {
        if let Some(font) = ui.style_mut().text_styles.get_mut(&egui::TextStyle::Body) {
            font.size = 12.;
        }
    }
    ui.spacing_mut().interact_size.y = if touch { 34. } else { 12. };
    ui.spacing_mut().slider_width = ui.available_width();
    let track = ui.add(egui::Slider::new(value, range)
        .clamping(egui::SliderClamping::Edits)
        .show_value(false));
    crate::camera::paint_slider_track(ui, &track, value.to_f64() as f32, min, max, name);
    if crate::camera::slider_reset(ui, &track, name) || crate::camera::slider_key_reset(ui, &track) {
        *value = reset;
    }
    track.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), value.to_f64(), name));
    track.on_hover_text("Double-click or press Home on the focused slider to reset");
    ui.spacing_mut().slider_width = previous_width;
    ui.spacing_mut().interact_size.y = previous_height;
    });
}

#[test]
fn global_slider_uses_compact_stacked_pitch() {
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx, crate::theme::Appearance::default());
    let mut value = 0_i16;
    let mut pitch = 0.;
    let _ = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            let top = ui.cursor().min.y;
            global_slider(ui, "Clarity", &mut value, -100..=100, 0);
            pitch = ui.cursor().min.y - top;
        });
    });
    assert!((30.0..=38.0).contains(&pitch), "pitch={pitch}");
}

#[test]
fn global_sliders_keep_values_on_idle_frames() {
    let ctx = egui::Context::default();
    let mut value = -37_i16;
    for _ in 0..3 {
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                global_slider(ui, "Clarity", &mut value, -100..=100, 0);
            });
        });
        assert_eq!(value, -37);
    }
}

#[test]
fn advanced_slider_reset_requires_two_clicks_on_the_same_control() {
    let ctx = egui::Context::default();
    let mut value = 45_i16;
    let pos = pos2(20., 15.);
    let mut frame = |time, name, pressed| {
        let events = vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        let _ = ctx.run(
            egui::RawInput {
                time: Some(time),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    slider(ui, name, &mut value, -100..=100, 0);
                });
            },
        );
        value
    };
    frame(0.10, "Texture", true);
    frame(0.13, "Texture", false);
    frame(0.18, "Clarity", true);
    assert_eq!(frame(0.21, "Clarity", false), 45);
    frame(1.0, "Clarity", true);
    frame(1.03, "Clarity", false);
    frame(1.08, "Clarity", true);
    assert_eq!(frame(1.11, "Clarity", false), 0);
}
/// Native keyboard, numeric and drag behavior with the tint of each HSL range.
fn mixer_slider(ui: &mut Ui, band: usize, axis: usize, name: &str, v: &mut i8) {
    ui.horizontal(|ui| {
        let label = ui.add_sized(
            [66., 18.],
            egui::Label::new(name).sense(egui::Sense::click()),
        );
        ui.spacing_mut().slider_width = (ui.available_width() - 54.).max(40.);
        let response = ui.add(egui::Slider::new(v, -100..=100).show_value(false));
        if response.is_pointer_button_down_on() && ui.input(|i| i.modifiers.alt) {
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new("mixer-range"), 8 + band as u8));
        }
        if crate::camera::slider_reset(ui, &label, name)
            || crate::camera::slider_reset(ui, &response, name)
        {
            *v = 0;
        }
        let r = response.rect;
        if ui.is_rect_visible(r) {
            let painter = ui.painter();
            let track = r.shrink2(vec2(r.height() * 0.5, 0.));
            let mut mesh = egui::Mesh::default();
            for i in 0..=8 {
                let f = i as f32 / 8.;
                let h = HUES[band];
                let color = match axis {
                    0 => rgb((h + 60. * f - 30.).rem_euclid(360.), 0.86, 0.54),
                    1 => rgb(h, f, 0.53),
                    _ => rgb(h, 0.85, 0.1 + f * 0.8),
                };
                let [r, g, b] = color.map(|c| (c * 255.) as u8);
                for dy in [-2., 2.] {
                    mesh.colored_vertex(
                        pos2(track.left() + track.width() * f, track.center().y + dy),
                        C::from_rgb(r, g, b),
                    );
                }
                let j = 2 * i;
                if j >= 2 {
                    mesh.add_triangle(j - 2, j - 1, j);
                    mesh.add_triangle(j - 1, j, j + 1);
                }
            }
            painter.add(egui::Shape::mesh(mesh));
            let at = pos2(
                track.left() + track.width() * (*v as f32 + 100.) / 200.,
                track.center().y,
            );
            painter.circle_filled(at, 4., crate::fg());
            painter.circle_stroke(at, 4., (1., crate::bg()));
        }
        ui.add(egui::DragValue::new(v).range(-100..=100));
    });
}
fn line_color(channel: usize) -> C {
    match channel {
        1 => C::from_rgb(224, 78, 73),
        2 => C::from_rgb(66, 166, 95),
        3 => C::from_rgb(63, 143, 225),
        _ => crate::fg(),
    }
}
fn initialize_curve_mode(a: &Advanced, s: &mut Controls) {
    if !s.curve_initialized {
        s.curve_initialized = true;
        if let Some(channel) = (0..4).find(|&i| a.curve_changed(i)) {
            s.channel = channel;
            s.regional = false;
        } else {
            s.regional = true;
        }
    }
}

#[test]
fn initial_curve_mode_preserves_point_edits_and_user_choice() {
    let neutral = Advanced::default();
    let mut controls = Controls::default();
    initialize_curve_mode(&neutral, &mut controls);
    assert!(controls.regional);
    controls.regional = false;
    initialize_curve_mode(&neutral, &mut controls);
    assert!(!controls.regional);
    let mut edited = Advanced::default();
    edited.curves[2][4] = 10;
    let mut controls = Controls::default();
    initialize_curve_mode(&edited, &mut controls);
    assert!(!controls.regional);
    assert_eq!(controls.channel, 2);
}

fn curves(ui: &mut Ui, a: &mut Advanced, s: &mut Controls, hist: &develop::Histogram) {
    initialize_curve_mode(a, s);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        if ui
            .selectable_label(s.regional, "Regions")
            .on_hover_text("Parametric curve - Drag a tonal range up or down")
            .clicked()
        {
            s.regional = true;
            s.channel = 0;
            s.drawing = false;
            s.knot = None;
            s.sampled = None;
            s.target_start = None;
        }
        for (i, label) in ["RGB", "Red", "Green", "Blue"].into_iter().enumerate() {
            let active = !s.regional && s.channel == i;
            let response = ui.add(egui::Button::new("").min_size(vec2(26., 26.)).frame(false));
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, label)
            });
            let center = response.rect.center();
            let color = line_color(i);
            if active || response.hovered() {
                ui.painter()
                    .rect_filled(response.rect, 4., crate::accent().gamma_multiply(0.18));
            }
            ui.painter().circle_stroke(center, 7., (2., color));
            if active {
                ui.painter().circle_filled(center, 4., color);
            }
            if a.curve_changed(i) {
                ui.painter()
                    .circle_filled(center + vec2(9., -9.), 2., color);
            }
            if response.on_hover_text(label).clicked() {
                s.regional = false;
                s.channel = i;
                s.knot = None;
                s.sampled = None;
                s.target_start = None;
            }
        }
        let target = ui.add(
            egui::Button::new("")
                .min_size(vec2(26., 26.))
                .selected(s.drawing),
        );
        target.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                true,
                s.drawing,
                "Target on photo",
            )
        });
        let center = target.rect.center();
        let ink = if s.drawing {
            crate::accent()
        } else {
            crate::fg()
        };
        ui.painter().circle_stroke(center, 6., (1.4, ink));
        ui.painter().circle_filled(center, 1.8, ink);
        for dir in [vec2(1., 0.), vec2(0., 1.), vec2(-1., 0.), vec2(0., -1.)] {
            ui.painter()
                .line_segment([center + dir * 4., center + dir * 9.], (1., ink));
        }
        if target
            .on_hover_text("Target on photo · Click to sample a tone or drag to adjust it")
            .clicked()
        {
            s.drawing = !s.drawing;
        }
    });
    let width = ui.available_width().max(24.);
    let height = (ui.ctx().screen_rect().height() * 0.32).clamp(168., 245.);
    let (hit, response) = ui.allocate_exact_size(
        vec2(width, width.min(height)),
        egui::Sense::click_and_drag(),
    );
    // The full padded rectangle accepts drags, even outside the endpoint circles.
    let r = hit.shrink(if ui.spacing().interact_size.y >= 30. {
        11.
    } else {
        9.
    });
    let pos = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.bottom() - y * r.height());
    let accent = line_color(s.channel);
    let painter = ui.painter();
    painter.rect_filled(r, 2., crate::bg());
    // Reuse the editor's live preview histogram. RGB combines the three
    // channels, while individual channels display just their own bins.
    if ui.is_rect_visible(r) {
        let bins: [f32; 256] = std::array::from_fn(|i| {
            if s.channel == 0 {
                hist.bins.iter().map(|b| b[i] as f32).sum()
            } else {
                hist.bins[s.channel - 1][i] as f32
            }
        });
        let peak = bins[1..255].iter().copied().fold(1_f32, f32::max);
        let mut mesh = egui::Mesh::default();
        for (i, n) in bins.into_iter().enumerate() {
            mesh.add_colored_rect(
                Rect::from_min_max(
                    pos(i as f32 / 256., (n / peak).min(1.).sqrt()),
                    pos((i + 1) as f32 / 256., 0.),
                ),
                crate::fg().gamma_multiply(0.19),
            );
        }
        painter.add(egui::Shape::mesh(mesh));
    }
    for k in 1..4 {
        let t = k as f32 / 4.;
        painter.line_segment(
            [pos(t, 0.), pos(t, 1.)],
            (1_f32, crate::fg().gamma_multiply(0.27)),
        );
        painter.line_segment(
            [pos(0., t), pos(1., t)],
            (1_f32, crate::fg().gamma_multiply(0.27)),
        );
    }
    painter.line_segment([pos(0., 0.), pos(1., 1.)], (1_f32, crate::muted()));
    if s.regional {
        regions::edit(ui, a, s, r, response);
        return;
    }
    for channel in 0..4 {
        if channel == s.channel || !a.curve_changed(channel) {
            continue;
        }
        let spline = a.spline(channel);
        let path = (0..=128)
            .map(|k| {
                let x = k as f32 / 128.;
                pos(x, spline.sample(x))
            })
            .collect();
        painter.add(egui::Shape::line(
            path,
            (1.2, line_color(channel).gamma_multiply(0.6)),
        ));
    }
    point_curve::edit(ui, a, s, r, response, accent);
}

pub(crate) fn reset_wheel(a: &mut Advanced, index: usize) {
    if index == 3 {
        a.global = [0; 2];
    } else {
        a.grade[index] = [0; 2];
    }
    a.lightness[index] = 0;
}
fn wheel_eye(ui: &mut Ui, a: &mut Advanced, s: &mut Controls, index: usize) {
    let pair = if index == 3 { a.global } else { a.grade[index] };
    let changed = pair != [0; 2] || a.lightness[index] != 0;
    if s.eyes
        .button(ui, crate::camera::eyes::Target::Wheel(index), changed, true)
    {
        reset_wheel(a, index);
    }
}
#[test]
fn comparing_one_wheel_retains_all_other_tones_and_blending() {
    let mut recipe = Recipe::default();
    recipe.advanced.grade = [[110, 21], [70, 32], [245, 12]];
    recipe.advanced.global = [50, 34];
    recipe.advanced.lightness = [5, -3, 13, -21];
    recipe.advanced.balance = 42;
    recipe.advanced.blend_offset = -20;
    let original = recipe.clone();
    for index in 0..4 {
        let preview = crate::camera::eyes::Target::Wheel(index).preview(&recipe);
        let mut expected = original.clone();
        if index == 3 {
            expected.advanced.global = [0, 0];
        } else {
            expected.advanced.grade[index] = [0, 0];
        }
        expected.advanced.lightness[index] = 0;
        assert_eq!(preview, expected);
        assert_eq!(recipe, original);
    }
}
fn wheel_value(start: [i16; 2], origin: Vec2, pointer: Vec2, keys: egui::Modifiers) -> [i16; 2] {
    let axis = Vec2::angled(-(start[0] as f32).to_radians());
    let initial = axis * (start[1] as f32 / 100.);
    let delta = if keys.alt {
        initial + (pointer - origin) * 0.2
    } else {
        pointer
    };
    let hue = if keys.shift || delta.length_sq() < 0.000025 {
        start[0]
    } else {
        (-delta.angle().to_degrees()).rem_euclid(360.).round() as i16 % 360
    };
    let saturation = if keys.command || keys.ctrl || origin.length() > 1. {
        start[1]
    } else {
        let radius = if keys.shift {
            delta.dot(axis)
        } else {
            delta.length()
        };
        (radius * 100.).round().clamp(0., 100.) as i16
    };
    [hue, saturation]
}

fn wheel(ui: &mut Ui, h: &mut i16, sat: &mut i16, size: f32) -> bool {
    let width = ui.available_width().min(size).max(1.);
    let (rect, res) = ui.allocate_exact_size(Vec2::splat(width), egui::Sense::click_and_drag());
    let mut mesh = egui::Mesh::default();
    let center = rect.center();
    let radius = (width * 0.5 - 8.).max(1.);
    mesh.colored_vertex(center, C::from_gray(128));
    for i in 0..=90 {
        let hue = i as f32 * 4.;
        let [r, g, b] = rgb(hue, 1., 0.5).map(|v| (v * 255.) as u8);
        mesh.colored_vertex(
            center + Vec2::angled(-hue.to_radians()) * radius,
            C::from_rgb(r, g, b),
        );
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    let id = res.id.with("wheel-drag");
    let down = res.is_pointer_button_down_on();
    if crate::camera::slider_reset(ui, &res, "color grading wheel") {
        *h = 0;
        *sat = 0;
    } else if (down || res.clicked() || res.drag_stopped())
        && let Some(at) = res.interact_pointer_pos()
    {
        let (origin, keys) = ui.input(|i| (i.pointer.press_origin().unwrap_or(at), i.modifiers));
        let (start, from) = ui.data_mut(|d| {
            *d.get_temp_mut_or_insert_with(id, || ([*h, *sat], (origin - center) / radius))
        });
        if from.length() <= 1. + 7. / radius {
            [*h, *sat] = wheel_value(start, from, (at - center) / radius, keys);
        }
    }
    if !down {
        ui.data_mut(|d| d.remove::<([i16; 2], Vec2)>(id));
    }
    if down {
        ui.painter().text(
            rect.center_top(),
            egui::Align2::CENTER_TOP,
            format!("H {h}  S {sat}"),
            egui::FontId::proportional(13.),
            crate::fg(),
        );
    }
    res.clone().on_hover_text("Shift locks hue. Ctrl/Cmd or the rim locks saturation. Alt/Option for fine adjustment. Double-click to reset.");
    let direction = Vec2::angled(-(*h as f32).to_radians());
    let at = center + direction * radius * (*sat as f32 / 100.);
    let edge = center + direction * radius;
    ui.painter()
        .line_segment([center, edge], (1., C::from_black_alpha(120)));
    ui.painter().circle_stroke(center, 2., (1., C::WHITE));
    ui.painter().circle_stroke(edge, 3., (1.5, crate::fg()));
    ui.painter().circle_stroke(at, 5., (3., C::BLACK));
    ui.painter().circle_stroke(at, 5., (1., C::WHITE));
    res.is_pointer_button_down_on() || res.clicked()
}
fn begin_new_repair(a: &Advanced, s: &mut Controls, previous: Spot) {
    s.stop();
    s.spot = a.spots.len();
    s.drawing = true;
    s.move_source = false;
    s.pending_spot = Some(Spot {
        heal: previous.heal, patch: previous.patch, radius: previous.radius,
        opacity: previous.opacity, feather: previous.feather, ..Default::default()
    });
}
fn repair_header(ui: &mut Ui, used: bool) -> Option<egui::Response> {
    let response = ui.horizontal_wrapped(|ui| {
        ui.strong(if used { "Selected correction" } else { "New correction" });
        used.then(|| ui.button("+ New correction")
            .on_hover_text("Start another correction without changing this one"))
    }).inner;
    #[cfg(test)]
    if let Some(response) = &response {
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("repair-test-new"), response.rect));
    }
    response
}
#[test]
fn new_repair_keeps_selected_correction_and_copies_brush_settings() {
    let mut a = Advanced::default();
    let previous = Spot {
        to: Some([10000, 20000]), from: Some([30000, 40000]),
        heal: false, radius: 32, feather: 48, opacity: 66, ..Default::default()
    };
    a.spots[0] = previous;
    let before = a.clone();
    let mut s = Controls { drawing: true, move_source: true, ..Default::default() };
    begin_new_repair(&a, &mut s, previous);
    assert_eq!(a, before);
    assert_eq!(s.spot, 1);
    assert!(s.drawing && !s.move_source);
    let pending = s.pending_spot.unwrap();
    assert_eq!((pending.heal, pending.radius, pending.feather, pending.opacity), (false, 32, 48, 66));
    assert!(pending.to.is_none() && pending.from.is_none());
    let saved: Advanced = serde_json::from_slice(&serde_json::to_vec(&a).unwrap()).unwrap();
    assert_eq!(saved, before);
}
#[test]
fn repair_header_click_starts_a_new_correction() {
    use egui::{Event, Modifiers, PointerButton};
    let ctx = egui::Context::default();
    let mut a = Advanced::default();
    let previous = Spot { to: Some([10000, 20000]), from: Some([30000, 40000]), ..Default::default() };
    a.spots[0] = previous;
    let before = a.clone();
    let mut state = Controls::default();
    let mut at = egui::Pos2::ZERO;
    for pressed in [None, Some(true), Some(false)] {
        let mut events = vec![Event::PointerMoved(at)];
        if let Some(pressed) = pressed {
            events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() });
        }
        let _ = ctx.run(egui::RawInput { events, screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600., 300.))), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if let Some(response) = repair_header(ui, state.spot < a.spots.len()) {
                    at = response.rect.center();
                    if response.clicked() { begin_new_repair(&a, &mut state, previous); }
                }
            });
        });
    }
    assert_eq!(state.spot, 1);
    assert!(state.pending_spot.is_some());
    assert_eq!(a, before);
}
#[test]
fn new_repair_from_first_of_two_keeps_narrow_panel_populated() {
    use egui::{Event, Modifiers, PointerButton};
    let ctx = egui::Context::default();
    let mut a = Advanced::default();
    a.spots[0] = Spot { to: Some([10000, 20000]), from: Some([30000, 40000]), ..Default::default() };
    a.spots[1] = Spot { to: Some([11000, 21000]), from: Some([31000, 41000]), heal: false, ..Default::default() };
    let original = a.clone();
    let mut state = Controls { spot: 0, ..Default::default() };
    let mut at = egui::Pos2::ZERO;
    let mut height = 0.;
    for pressed in [None, Some(true), Some(false)] {
        let mut events = vec![Event::PointerMoved(at)];
        if let Some(pressed) = pressed {
            events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::default() });
        }
        let _ = ctx.run(egui::RawInput { events, screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(260., 600.))), ..Default::default() }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let start_y = ui.next_widget_position().y;
                spots_ui(ui, &mut a, &mut state);
                height = ui.next_widget_position().y - start_y;
            });
        });
        if pressed.is_none() { at = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("repair-test-new"))).unwrap().center(); }
    }
    assert_eq!(state.spot, 2);
    assert!(state.pending_spot.is_some());
    assert_eq!(a, original);
    assert!(height > 100.);
}
fn spots_ui(ui: &mut Ui, a: &mut Advanced, s: &mut Controls) {
    s.spot = s.spot.min(a.spots.len());
    let mut current = s.spot;
    let mut used = a.spots[current].to.is_some();
    // A brush choice on an empty slot is tool state, not an edit.
    let mut draft = if used {
        a.spots[current]
    } else {
        s.pending_spot.unwrap_or(Spot {
            radius: 5,
            ..Default::default()
        })
    };
    let new_repair = repair_header(ui, used).is_some_and(|response| response.clicked());
    if new_repair {
        begin_new_repair(a, s, draft);
        current = s.spot;
        used = false;
        draft = s.pending_spot.unwrap_or_default();
    }
    ui.horizontal_wrapped(|ui| {
        for (patch, heal, title) in [
            (true, true, "Patch"),
            (false, true, "Heal"),
            (false, false, "Clone"),
        ] {
            let active = patch == draft.patch && heal == draft.heal && s.drawing;
            let response = ui.add(
                egui::Button::new("")
                    .frame(false)
                    .min_size(vec2(34., 32.))
                    .selected(active),
            );
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, title)
            });
            let p = ui.painter();
            let center = response.rect.center();
            let color = if active { crate::accent() } else { crate::fg() };
            if active || response.hovered() {
                p.rect_filled(response.rect, 4., crate::accent().gamma_multiply(0.16));
            }
            let at = |x, y| center + vec2(x, y);
            let line = |x, y, u, v| {
                p.line_segment([at(x, y), at(u, v)], (1.6, color));
            };
            if patch {
                p.add(egui::Shape::convex_polygon(
                    vec![
                        at(-9., 3.),
                        at(1., -8.),
                        at(9., -1.),
                        at(1., 7.),
                        at(-5., 7.),
                    ],
                    color,
                    egui::Stroke::NONE,
                ));
                p.line_segment([at(-4., -1.), at(3., 5.)], (2., crate::bg()));
                line(-6., 9., 9., 9.);
            } else if heal {
                p.line_segment([at(-5., 5.), at(5., -5.)], (10., color));
                p.line_segment([at(-5., 5.), at(5., -5.)], (7., crate::bg()));
                line(-5., 0., 0., 5.);
                line(0., -5., 5., 0.);
                for i in [-5., 5.] {
                    p.circle_filled(at(i, -i), 1.2, color);
                }
            } else {
                p.circle_stroke(at(0., -6.), 3.8, (1.6, color));
                line(-2., -3., -3., 2.);
                line(2., -3., 3., 2.);
                p.rect_stroke(
                    egui::Rect::from_center_size(at(0., 4.), vec2(17., 4.)),
                    1.,
                    (1.6, color),
                    egui::StrokeKind::Middle,
                );
                line(-8., 9., 8., 9.);
            }
            if response
                .on_hover_text(if patch {
                    "Patch · Match surrounding edges and blend local color"
                } else if heal {
                    "Heal · Blend the sample with its surroundings"
                } else {
                    "Clone · Copy the source exactly"
                })
                .clicked()
            {
                draft.patch = patch;
                draft.heal = heal;
                s.drawing = true;
                s.move_source = false;
                s.edit_source = false;
            }
        }
        ui.separator();
        let mode = &draft;
        ui.strong(if mode.patch {
            "Patch"
        } else if mode.heal {
            "Heal"
        } else {
            "Clone"
        });
        ui.menu_button("…", |ui| {
            ui.checkbox(&mut s.manual_spot, "Drag to choose source")
                .on_hover_text("Drag from the blemish to the sample instead of painting a stroke");
            ui.checkbox(&mut s.hide_repairs, "Hide pins");
        });
    });
    let spot = &mut draft;
    slider(ui, "Size", &mut spot.radius, 1..=100, 5);
    slider(ui, "Feather", &mut spot.feather, 0..=100, 40);
    slider(ui, "Opacity", &mut spot.opacity, 0..=100, 100);
    if used {
        if a.spots[current] != draft {
            a.spots[current] = draft;
        }
    } else {
        s.pending_spot = Some(draft);
    }
    ui.checkbox(&mut s.dust, "Visualize dust");
    if s.dust {
        slider(
            ui,
            "Sensitivity",
            s.sensitivity.get_or_insert(50),
            0..=100,
            50,
        );
    }
    if a.spots.len() > 0 {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let count = a.spots.len();
            egui::ComboBox::from_id_salt("repair-list")
                .width(110.)
                .selected_text(if used {
                    format!("{} / {}", current + 1, count)
                } else {
                    "New".into()
                })
                .show_ui(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(210.).show_rows(
                        ui,
                        ui.spacing().interact_size.y,
                        count,
                        |ui, range| {
                            for i in range {
                                let v = &a.spots[i];
                                if v.to.is_none() {
                                    continue;
                                }
                                let title = if v.patch {
                                    "Patch"
                                } else if v.heal {
                                    "Heal"
                                } else {
                                    "Clone"
                                };
                                if ui
                                    .selectable_label(i == current, format!("{}  {}", i + 1, title))
                                    .clicked()
                                {
                                    s.stop();
                                    s.spot = i;
                                    s.drawing = true;
                                    s.move_source = false;
                                    ui.close_menu();
                                }
                            }
                        },
                    );
                });
            if used
                && ui
                    .button("Refresh")
                    .on_hover_text("Find another source")
                    .clicked()
            {
                s.drawing = true;
                s.refresh_source = true;
            }
            if used
                && ui
                    .small_button("Delete")
                    .on_hover_text("Delete this correction")
                    .clicked()
            {
                a.spots.remove(current);
                s.spot = a.spots.len();
                s.stop();
                s.move_source = false;
                s.drawing = true;
            }
        });
    }
    let mut source_edit = a.spots[s.spot];
    let spot = &mut source_edit;
    if spot.to.is_some() {
        ui.collapsing("Source", |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.checkbox(&mut s.move_source, "Move source").changed() {
                    s.edit_source = false;
                    s.source_drag = None;
                }
                if spot.used > 0
                    && ui
                        .toggle_value(&mut s.edit_source, "Edit source points")
                        .changed()
                {
                    s.move_source = false;
                    s.source_drag = None;
                    s.drawing = true;
                }
                if spot.source.is_some() && ui.button("Reset source shape").clicked() {
                    spot.source = None;
                    s.source_drag = None;
                }
            });
            if let Some(from) = spot.from {
                ui.horizontal_wrapped(|ui| {
                    ui.small("Nudge source");
                    for (label, x, y) in [
                        ("Left", -1., 0.),
                        ("Right", 1., 0.),
                        ("Up", 0., -1.),
                        ("Down", 0., 1.),
                    ] {
                        if ui.button(label).clicked() {
                            spot.move_to(pack(point(from) + egui::vec2(x, y) * 0.001));
                        }
                    }
                });
            }
        });
    }
    if source_edit != a.spots[s.spot] {
        a.spots[s.spot] = source_edit;
    }
    ui.separator();
    ui.collapsing("Defringe", |ui| {
        if ui.button("Pick fringe colour").clicked() {
            s.section = 6;
            s.drawing = true;
        }
        let f = &mut a.finish;
        slider(ui, "Hue", &mut f.hue, 0..=360, 0);
        slider(ui, "Width", &mut f.width, 0..=100, 0);
        slider(ui, "Amount", &mut f.amount, 0..=100, 0);
    });
}

fn split_band(ui: &mut Ui, title: &str, pair: &mut [i16; 2]) {
    let [h, sat] = pair;
    ui.horizontal(|ui| {
        let [r, g, b] = rgb(*h as f32, *sat as f32 / 100., 0.5).map(|k| (255. * k).round() as u8);
        let (rect, _) = ui.allocate_exact_size(vec2(22., 16.), egui::Sense::hover());
        ui.painter().rect_filled(rect, 3., C::from_rgb(r, g, b));
        ui.strong(title);
        if ui.small_button("Reset").clicked() {
            *h = 0;
            *sat = 0;
        }
    });
    let (bar, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), 17.),
        egui::Sense::click_and_drag(),
    );
    let bar = bar.shrink2(vec2(5., 0.));
    for i in 0..120 {
        let [r, g, b] = rgb(i as f32 * 3., 1., 0.5).map(|k| (255. * k).round() as u8);
        let rect = Rect::from_min_size(
            pos2(bar.left() + i as f32 * bar.width() / 120., bar.top()),
            vec2(bar.width() / 120. + 0.5, bar.height()),
        );
        ui.painter().rect_filled(rect, 0., C::from_rgb(r, g, b));
    }
    if let Some(at) = response.interact_pointer_pos() {
        *h = ((at.x - bar.left()) / bar.width() * 360.)
            .round()
            .clamp(0., 360.) as i16;
        if *sat == 0 {
            *sat = 15;
        }
    }
    let marker = bar.left() + *h as f32 * bar.width() / 360.;
    ui.painter().vline(marker, bar.y_range(), (4., C::BLACK));
    ui.painter().vline(marker, bar.y_range(), (2., C::WHITE));
    global_slider(ui, "Hue", h, 0..=360, 0);
    global_slider(ui, "Saturation", sat, 0..=100, 0);
}
fn grade_mix(ui: &mut Ui, a: &mut Advanced) {
    let mut blend = a.blend_offset + 50;
    global_slider(ui, "Blending", &mut blend, 0..=100, 50);
    a.blend_offset = blend - 50;
    global_slider(ui, "Balance", &mut a.balance, -100..=100, 0);
}
fn split_tone(ui: &mut Ui, a: &mut Advanced) {
    ui.push_id("split-high", |ui| {
        split_band(ui, "Highlights", &mut a.grade[2])
    });
    ui.separator();
    grade_mix(ui, a);
    ui.separator();
    ui.push_id("split-low", |ui| split_band(ui, "Shadows", &mut a.grade[0]));
    ui.horizontal_wrapped(|ui| {
        if ui.button("Swap colors").clicked() {
            a.grade.swap(0, 2);
        }
        if ui.button("Reset split toning").clicked() {
            reset(a, 7);
        }
    });
}
// A reversible local editing session. Do not copy masks for a correction or
// restore unrelated global edits made while a local tool was selected.
pub(crate) struct LocalSnapshot {
    pub(crate) section: usize,
    data: Box<Advanced>,
}
impl LocalSnapshot {
    pub(crate) fn had_corrections(&self) -> bool {
        self.section == 5 && *self.data != Advanced::default()
    }
    pub(crate) fn has_masks(&self) -> bool {
        self.section == 4 && *self.data != Advanced::default()
    }
    pub(crate) fn new(section: usize, source: &Advanced) -> Self {
        let mut data = Box::<Advanced>::default();
        Self::copy(&mut data, source, section);
        Self { section, data }
    }
    pub(crate) fn restore(self, target: &mut Advanced) {
        Self::copy(target, &self.data, self.section)
    }
    fn copy(target: &mut Advanced, source: &Advanced, section: usize) {
        match section {
            4 => {
                target.groups = source.groups.clone();
                target.masks = source.masks;
                target.more = source.more.clone();
                target.depth = source.depth.clone();
            }
            5 => {
                target.spots = source.spots.clone();
                target.finish.hue = source.finish.hue;
                target.finish.amount = source.finish.amount;
                target.finish.width = source.finish.width;
            }
            _ => {}
        }
    }
}
#[test]
fn cancel_one_local_scope_preserves_other_changes() {
    let mut a = Advanced::default();
    let masks = LocalSnapshot::new(4, &a);
    a.masks[0].locked = true;
    a.finish.amount = 25;
    a.effects[0] = 10;
    masks.restore(&mut a);
    assert_eq!(a.masks, Advanced::default().masks);
    assert_eq!(a.finish.amount, 25);
    let repairs = LocalSnapshot::new(5, &a);
    a.finish.amount = 35;
    a.masks[0].locked = true;
    repairs.restore(&mut a);
    assert_eq!(a.finish.amount, 25);
    assert_eq!(a.effects[0], 10);
    assert!(a.masks[0].locked);
}
pub fn modified(a: &Advanced, i: usize) -> bool {
    let mut clean = a.clone();
    reset(&mut clean, i);
    clean != *a
}

pub fn reset(a: &mut Advanced, i: usize) {
    match i {
        0 => {
            a.curves = Default::default();
            a.curve_inputs = Default::default();
            a.free_curves = None;
            a.regions = Default::default();
        }
        1 => {
            a.mixer = Default::default();
            a.point_color = None;
            a.point_samples.clear();
        }
        2 => {
            a.grade = Default::default();
            a.global = [0; 2];
            a.balance = 0;
            a.lightness = [0; 4];
            a.blend_offset = 0;
        }
        3 => {
            let f = a.finish;
            a.finish = Finish {
                hue: f.hue,
                width: f.width,
                amount: f.amount,
                ..Default::default()
            };
            a.effects = [0; 3];
        }
        4 => {
            a.depth = Default::default();
            a.groups = None;
            a.masks = Default::default();
            a.more = Default::default();
        }
        5 | 6 => {
            a.spots = Default::default();
            a.finish.hue = 0;
            a.finish.width = 0;
            a.finish.amount = 0;
        }
        7 => {
            a.grade[0] = [0; 2];
            a.grade[2] = [0; 2];
            a.balance = 0;
            a.blend_offset = 0;
        }
        _ => {}
    }
}

pub fn ui(
    ui: &mut Ui,
    r: &mut Recipe,
    s: &mut Controls,
    hist: &develop::Histogram,
    file: &std::path::Path,
) {
    let a = &mut r.advanced;
    match s.section {
        0 => {
            curves(ui, a, s, hist);
        }
        7 => split_tone(ui, a),
        5 => spots_ui(ui, a, s),
        6 => {
            ui.label("Click a fringe to sample the rendered hue.");
            if ui.button("Cancel").clicked() {
                s.stop();
            }
        }

        1 => {
            const NAMES: [&str; 8] = [
                "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple", "Magenta",
            ];
            const AXES: [&str; 3] = ["Hue", "Saturation", "Luminance"];
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                for (i, label) in ["HSL", "Color", "Point Color"].iter().enumerate() {
                    let active = if s.point_mode {
                        2
                    } else {
                        usize::from(s.per_colour)
                    };
                    if ui.selectable_label(active == i, *label).clicked() {
                        s.point_mode = i == 2;
                        s.replace_sample = false;
                        s.show_range = false;
                        s.per_colour = i == 1;
                        s.drawing = s.point_mode && a.point_color.is_none();
                        s.target_start = None;
                    }
                }
            });
            if s.point_mode {
                point_color::ui(ui, s, a);
                return;
            }
            ui.toggle_value(&mut s.drawing, "Target on photo")
                .on_hover_text("Drag on the photo to adjust the nearest colour.");
            if !s.per_colour || s.drawing {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.;
                    for (i, t) in AXES.iter().enumerate() {
                        if ui
                            .selectable_label((!s.all_axes || s.drawing) && s.target_axis == i, *t)
                            .clicked()
                        {
                            s.all_axes = false;
                            s.target_axis = i;
                        }
                    }
                    if !s.per_colour
                        && !s.drawing
                        && ui.selectable_label(s.all_axes, "All").clicked()
                    {
                        s.all_axes = true;
                    }
                });
            }
            let swatch = |i: usize| {
                let [r, g, b] = rgb(HUES[i], 0.87, 0.55).map(|k| (k * 255.) as u8);
                C::from_rgb(r, g, b)
            };
            if s.per_colour {
                ui.horizontal_wrapped(|ui| {
                    for (i, t) in NAMES.iter().enumerate() {
                        let (rect, res) =
                            ui.allocate_exact_size(vec2(21., 23.), egui::Sense::click());
                        if crate::camera::slider_reset(ui, &res, t) {
                            a.mixer[i] = [0; 3];
                        }
                        if res
                            .on_hover_text(format!("{t}  Double-click to reset this color"))
                            .clicked()
                        {
                            s.color = i;
                        }
                        if a.mixer[i] != [0; 3] {
                            ui.painter()
                                .circle_filled(rect.center_bottom(), 1.6, crate::fg());
                        }
                        ui.painter().circle_filled(rect.center(), 8., swatch(i));
                        if s.color == i {
                            ui.painter()
                                .circle_stroke(rect.center(), 10., (1.5, crate::fg()));
                        }
                    }
                });
                ui.strong(NAMES[s.color]);
                for (axis, (v, t)) in a.mixer[s.color].iter_mut().zip(AXES).enumerate() {
                    mixer_slider(ui, s.color, axis, t, v);
                }
                if ui.button("Reset this color").clicked() {
                    a.mixer[s.color] = [0; 3];
                }
            } else {
                for (axis, name) in AXES.iter().enumerate() {
                    if s.all_axes {
                        ui.separator();
                        ui.strong(*name);
                    } else if axis != s.target_axis {
                        continue;
                    }
                    for (i, t) in NAMES.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let (dot, response) =
                                ui.allocate_exact_size(vec2(16., 20.), egui::Sense::click());
                            if response
                                .on_hover_text(format!("Edit {t} in Color view"))
                                .clicked()
                            {
                                s.color = i;
                                s.per_colour = true;
                                s.drawing = false;
                                s.target_start = None;
                            }
                            ui.painter().circle_filled(dot.center(), 5., swatch(i));
                            if i == s.color && s.drawing && axis == s.target_axis {
                                ui.painter()
                                    .circle_stroke(dot.center(), 7., (1., crate::fg()));
                            }
                            mixer_slider(ui, i, axis, t, &mut a.mixer[i][axis]);
                        });
                    }
                    if ui.small_button(format!("Reset {name}")).clicked() {
                        for m in &mut a.mixer {
                            m[axis] = 0;
                        }
                    }
                }
            }
        }
        2 => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 3.;
                for (i, title) in [
                    "Three wheels",
                    "Shadows",
                    "Midtones",
                    "Highlights",
                    "Global",
                    "Split Toning",
                ]
                .into_iter()
                .enumerate()
                {
                    let active = if s.split {
                        i == 5
                    } else if s.single_wheel {
                        i == s.tone + 1
                    } else {
                        i == 0
                    };
                    let resp = ui.add(egui::Button::new("").min_size(vec2(32., 30.)).frame(false));
                    resp.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::SelectableLabel,
                            ui.is_enabled(),
                            active,
                            title,
                        )
                    });
                    let p = ui.painter();
                    let ink = if active { crate::accent() } else { crate::fg() };
                    if active || resp.hovered() || resp.has_focus() {
                        p.rect_filled(resp.rect, 4., crate::accent().gamma_multiply(0.18));
                    }
                    let c = resp.rect.center();
                    match i {
                        0 => {
                            for offset in [vec2(0., -5.), vec2(-5., 4.), vec2(5., 4.)] {
                                p.circle_stroke(c + offset, 4., (1.4, ink));
                            }
                        }
                        1..=3 => {
                            p.circle(c, 7.5, C::from_gray([26, 128, 238][i - 1]), (1.4, ink));
                        }
                        4 => {
                            p.circle_stroke(c, 8., (1.5, ink));
                            p.circle_stroke(c, 4.5, (1.2, ink));
                        }
                        _ => {
                            p.circle_filled(c - vec2(4., 0.), 6., C::from_rgb(89, 158, 228));
                            p.circle_filled(c + vec2(4., 0.), 6., C::from_rgb(240, 175, 88));
                        }
                    }
                    if resp.on_hover_text(title).clicked() {
                        s.split = i == 5;
                        s.single_wheel = (1..=4).contains(&i);
                        s.tone = if s.single_wheel { i - 1 } else { s.tone.min(2) };
                    }
                }
            });
            if s.split {
                split_tone(ui, a);
                return;
            }
            if !s.single_wheel {
                let width =
                    ((ui.available_width() - ui.spacing().item_spacing.x) / 2.).clamp(64., 134.);
                let mut band = |ui: &mut Ui, index: usize, label: &str| {
                    ui.vertical_centered(|ui| {
                        let [h, sat] = &mut a.grade[index];
                        let selected = ui.selectable_label(s.tone == index, label).clicked();
                        if wheel(ui, h, sat, width) || selected {
                            s.tone = index;
                        }
                        ui.spacing_mut().slider_width = width;
                        let pad = ((ui.available_width() - width) / 2.).max(0.);
                        let slider = ui
                            .horizontal(|ui| {
                                ui.add_space(pad);
                                ui.add(
                                    egui::Slider::new(&mut a.lightness[index], -100..=100)
                                        .show_value(false),
                                )
                            })
                            .inner;
                        if !slider.is_pointer_button_down_on() {
                            slider.clone().on_hover_text(format!(
                                "{label} luminance   {}",
                                a.lightness[index]
                            ));
                        }
                        if slider.dragged() || slider.clicked() {
                            s.tone = index;
                        }
                        if crate::camera::slider_reset(ui, &slider, label) {
                            a.lightness[index] = 0;
                        }
                        wheel_eye(ui, a, s, index);
                    });
                };
                band(ui, 1, "Midtones");
                ui.columns(2, |cols| {
                    band(&mut cols[0], 0, "Shadows");
                    band(&mut cols[1], 2, "Highlights");
                });
                ui.separator();
            }
            let tone = s.tone;
            if s.single_wheel {
                ui.vertical_centered(|ui| {
                    ui.strong(["Shadows", "Midtones", "Highlights", "Global"][tone]);
                    let [h, sat] = if tone == 3 {
                        &mut a.global
                    } else {
                        &mut a.grade[tone]
                    };
                    wheel(ui, h, sat, 215.);
                    wheel_eye(ui, a, s, tone);
                });
                let [h, sat] = if tone == 3 {
                    &mut a.global
                } else {
                    &mut a.grade[tone]
                };
                let (rect, res) = ui.allocate_exact_size(
                    vec2(ui.available_width(), 18.),
                    egui::Sense::click_and_drag(),
                );
                let rect = rect.shrink2(vec2(5., 0.));
                for i in 0..90 {
                    let [r, g, b] = rgb(i as f32 * 4., 1., 0.5).map(|k| (k * 255.) as u8);
                    let x = rect.left() + i as f32 * rect.width() / 90.;
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            pos2(x, rect.top()),
                            vec2(rect.width() / 90. + 0.5, rect.height()),
                        ),
                        0.,
                        C::from_rgb(r, g, b),
                    );
                }
                if let Some(p) = res.interact_pointer_pos() {
                    *h = ((p.x - rect.left()) * 360. / rect.width())
                        .round()
                        .clamp(0., 360.) as i16;
                }
                let x = rect.left() + rect.width() * (*h as f32 / 360.);
                ui.painter().vline(x, rect.y_range(), (4_f32, C::BLACK));
                ui.painter().vline(x, rect.y_range(), (2_f32, C::WHITE));
                global_slider(ui, "Hue", h, 0..=360, 0);
                global_slider(ui, "Saturation", sat, 0..=100, 0);
                global_slider(ui, "Luminance", &mut a.lightness[s.tone], -100..=100, 0);
                ui.separator();
            }
            if !s.single_wheel || tone != 3 {
                grade_mix(ui, a);
            }
            if s.single_wheel && ui.small_button("Reset tone").clicked() {
                reset_wheel(a, s.tone);
            }
        }
        3 => {
            for (v, t) in a.effects.iter_mut().zip(["Texture", "Clarity", "Dehaze"]) {
                global_slider(ui, t, v, -100..=100, 0);
            }
            let f = &mut a.finish;
            global_slider(ui, "Vignette", &mut f.vignette, -100..=100, 0);
            let vignette_options_changed = f.midpoint != 0 || f.feather != 0 || f.preserve != 0 || !r.finish_process;
            egui::CollapsingHeader::new(if vignette_options_changed { "Vignette options *" } else { "Vignette options" })
                .id_salt("vignette-options")
                .default_open(vignette_options_changed)
                .show(ui, |ui| {
                global_slider(ui, "Midpoint", &mut f.midpoint, 0..=100, 0);
                global_slider(ui, "Feather", &mut f.feather, 0..=100, 0);
                global_slider(ui, "Highlights", &mut f.preserve, 0..=100, 0);
                ui.checkbox(&mut r.finish_process, "Highlights affect darkening only")
                    .on_hover_text("Turn off to retain the legacy response for bright vignettes.");
            });
            global_slider(ui, "Grain", &mut f.grain, 0..=100, 0);
            let grain_options_changed = f.size != 0 || f.rough != 0;
            egui::CollapsingHeader::new(if grain_options_changed { "Grain options *" } else { "Grain options" })
                .id_salt("grain-options")
                .default_open(grain_options_changed)
                .show(ui, |ui| {
                global_slider(ui, "Size", &mut f.size, 0..=10, 0);
                global_slider(ui, "Roughness", &mut f.rough, 0..=100, 0);
            });
        }
        _ => {
            if s.mask_picker.is_some()
                || a.layer_refs()
                    .all(|(id, m)| id <= 6 && *m == Mask::default())
            {
                groups_ui::create_panel(ui, a, s, file);
                return;
            }
            groups_ui::mask_list(ui, a, s);
            let mut next_brush = None;
            let mut draft = *a.mask_at(s.mask);
            let m = &mut draft;
            if !ui.ctx().wants_keyboard_input()
                && ui.input(|i| i.modifiers.is_none() && i.key_pressed(egui::Key::O))
            {
                s.toggle_overlay();
            }
            let chooser = ui.horizontal_wrapped(|ui| {
                groups_ui::shape_header(ui, s, m);
                if m.kind != Kind::Off {
                    ui.checkbox(&mut m.invert, "Invert");
                }
            });
            if std::mem::take(&mut s.reveal_tool) && !ui.is_rect_visible(chooser.response.rect) {
                chooser.response.scroll_to_me(Some(egui::Align::Center));
            }
            if m.kind == Kind::Depth {
                a.depth.preview(ui);
                slider(ui, "Map value", &mut m.center, 0..=100, 50);
                slider(ui, "Range", &mut m.range, 1..=100, 25);
            } else if matches!(m.kind, Kind::Eye | Kind::Portrait) {
                portrait::panel(ui, m, s);
            } else if matches!(m.kind, Kind::Foreground | Kind::Sky | Kind::Lasso) {
                selection::guided::panel(ui, m, s);
            } else if m.spatial() {
                // The selected tool above toggles on-canvas editing.
                if matches!(m.kind, Kind::Linear | Kind::Radial)
                    && m.count == 2
                    && ui
                        .selectable_label(s.redraw_gradient == Some(s.mask_id), "Redraw gradient")
                        .clicked()
                {
                    s.redraw_gradient = (s.redraw_gradient != Some(s.mask_id)).then_some(s.mask_id);
                    s.drawing = true;
                }
                if m.kind == Kind::Radial {
                    slider(ui, "Axis ratio %", &mut m.axis, 5..=200, 100);
                }
                if m.kind == Kind::Brush {
                    ui.horizontal_wrapped(|ui| {
                        picker::modes(ui, s);
                        if ui
                            .add_enabled(m.count > 0, egui::Button::new("Undo stroke"))
                            .clicked()
                        {
                            m.undo_stroke();
                        }
                    });
                    let n = m.strokes();
                    if n >= brush::CAPACITY {
                        next_brush = groups_ui::brush_capacity(ui, a, s.mask);
                    }
                    picker::sliders(ui, s);
                    picker::tools(ui, m, s);
                    if m.select.connected || s.edge_aware || m.edge.iter().any(|&v| v != 0) {
                        slider(ui, "Tolerance", &mut m.range, 1..=100, 25);
                    }
                    if m.flow != 100 {
                        slider(ui, "Layer flow", &mut m.flow, 0..=100, 100);
                    }
                }
            } else {
                if m.kind == Kind::Off {
                    s.stop();
                }
                if m.kind.tonal() || m.kind == Kind::Color {
                    ranges::panel(ui, m, s);
                } else if m.kind == Kind::Wand {
                    ui.checkbox(&mut m.select.global, "Include disconnected colors");
                    ui.checkbox(&mut s.loupe, "Contact loupe");
                    slider(ui, "Tolerance", &mut m.range, 1..=100, 25);
                } else if m.kind != Kind::Off {
                    slider(ui, "Range", &mut m.range, 1..=100, 25);
                }
            }
            if m.kind != Kind::Off {
                if m.select.connected
                    || matches!(
                        m.kind,
                        Kind::Wand | Kind::Sky | Kind::Lasso | Kind::Foreground
                    )
                {
                    slider(ui, "Smooth", &mut m.select.smooth, 0..=6, 0);
                    if !ui.ctx().wants_keyboard_input() {
                        let step = ui.input(|i| {
                            if i.modifiers.is_none() {
                                i.key_pressed(egui::Key::ArrowUp) as i8
                                    - i.key_pressed(egui::Key::ArrowDown) as i8
                            } else {
                                0
                            }
                        });
                        m.select.grow = (m.select.grow + step).clamp(-8, 8);
                    }
                    slider(ui, "Expand", &mut m.select.grow, -8..=8, 0);
                }
                if m.kind != Kind::Brush && !m.kind.tonal() {
                    slider(ui, "Feather", &mut m.feather, 0..=100, 50);
                }
                ui.separator();
                // Components define coverage. The group's tonal controls
                // always address its root, even while refining a cutout.
                let owner = (0..=s.mask)
                    .rev()
                    .find(|&slot| a.mask_at(slot).operation == 0)
                    .unwrap_or(s.mask);
                let mut parent;
                {
                    let m = if owner == s.mask {
                        &mut *m
                    } else {
                        parent = *a.mask_at(owner);
                        &mut parent
                    };
                    let before = (m.exposure, m.light, m.saturation, m.local);
                    m.local.amount_slider(ui);
                    let id = a.layer_refs().nth(owner).unwrap().0;
                    local::panel(ui, m, id, &mut s.eyes);
                    if before != (m.exposure, m.light, m.saturation, m.local) {
                        if owner != s.mask {
                            *a.mask_mut(owner) = *m;
                        }
                        s.overlay_hidden = true;
                        if s.overlay_mode() == 2 {
                            s.matte = None;
                        }
                    }
                    if s.mask_hist {
                        ui.checkbox(&mut s.mask_clip, "Show source clipping");
                        let (rect, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 58.),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(rect, 3., C::from_gray(31));
                        let peak = s.bins.iter().copied().max().unwrap_or(1).max(1) as f32;
                        for (i, &v) in s.bins.iter().enumerate() {
                            let x = rect.left() + rect.width() * (i as f32 + 0.5) / 32.;
                            ui.painter().vline(
                                x,
                                rect.bottom() - rect.height() * (v as f32 / peak).sqrt()
                                    ..=rect.bottom(),
                                (rect.width() / 34., C::LIGHT_BLUE),
                            );
                        }
                        ui.interact(rect,ui.id().with("local-hist"),egui::Sense::hover()).on_hover_text("Source luminance for the visible selection. Enable drawing and overlay to update.");
                    }
                }
            } else {
                ui.small("Choose a mask tool to begin.");
            }
            if *a.mask_at(s.mask) != draft {
                if a.groups.is_none() {
                    a.replace_layers(a.layers());
                }
                *a.mask_mut(s.mask) = draft;
            }
            if let Some(subtract) = next_brush {
                groups_ui::continue_brush(a, s, subtract);
            }
            if !a.depth.empty() && !a.layer_refs().any(|(_, v)| v.kind == Kind::Depth) {
                a.depth = Default::default();
            }
        }
    }
    if matches!(s.section, 4 | 5)
        && modified(a, s.section)
        && ui
            .button(if s.section == 4 {
                "Reset all masks"
            } else {
                "Reset corrections"
            })
            .clicked()
    {
        reset(a, s.section);
        s.stop();
    }
}
// Scalar coverage is evaluated in the renderer's order, starting at the
// preceding New layer. The selected component can be isolated for inspection.
fn overlay_group(a: &Advanced, slot: usize, solo: bool) -> Vec<&Mask> {
    let masks: Vec<_> = a.layer_refs().map(|(_, m)| m).collect();
    if slot >= masks.len() {
        return vec![];
    }
    if solo {
        return vec![masks[slot]];
    }
    let Some(start) = masks[..=slot].iter().rposition(|m| m.operation == 0) else {
        return vec![];
    };
    if masks[start].hidden || masks[start].kind == Kind::Off {
        return vec![];
    }
    masks[start..]
        .iter()
        .copied()
        .enumerate()
        .take_while(|(i, m)| *i == 0 || m.operation != 0)
        .map(|(_, m)| m)
        .filter(|m| !m.hidden && m.kind != Kind::Off)
        .collect()
}
#[cfg(test)]
fn overlay_weight(group: &[&Mask], sensor: Vec2, aspect: Vec2, c: [f32; 3]) -> f32 {
    let fields: Vec<_> = group
        .iter()
        .map(|_| selection::Prepared::Other(None))
        .collect();
    overlay_colors(group, &fields, sensor, aspect, c, c)
}
fn overlay_colors(
    group: &[&Mask],
    fields: &[selection::Prepared],
    sensor: Vec2,
    aspect: Vec2,
    c: [f32; 3],
    raw: [f32; 3],
) -> f32 {
    group.iter().enumerate().fold(0., |w, (i, m)| {
        let next = fields[i].sample(m, sensor, aspect, if m.locked { raw } else { c })
            * m.flow as f32
            * 0.01;
        if i == 0 {
            next
        } else {
            combine(w, next, m.operation)
        }
    })
}
impl Controls {
    fn adjusted_base(&mut self, src: &Linear, mut recipe: Recipe) -> &Linear {
        recipe.advanced.finish = Default::default();
        let source_key = src.as_ptr() as usize;
        let entry = self
            .mask_base
            .take_if(|v| v.0 != source_key || v.1 != recipe);
        drop(entry);
        &self
            .mask_base
            .get_or_insert_with(|| {
                Box::new((
                    source_key,
                    recipe.clone(),
                    develop::render(src, recipe, 768),
                ))
            })
            .2
    }
}
impl Mask {
    fn needs_source(&self) -> bool {
        self.locked
            && (matches!(self.kind, Kind::Eye | Kind::Portrait)
                || !self.spatial()
                || self.edge.iter().any(|&v| v != 0))
    }
}
// Read the unmodified sensor neighbourhood only for matching hues.
// Source coordinates keep native tiles independent of tile boundaries.
fn fringe_edge(src: &Linear, p: Vec2) -> f32 {
    let step = vec2(2. / src.width() as f32, 2. / src.height() as f32);
    let center = luma(source_color(src, p));
    let mut contrast = 0f32;
    for offset in [vec2(step.x, 0.), vec2(0., step.y)] {
        let a = luma(source_color(src, p - offset));
        let b = luma(source_color(src, p + offset));
        contrast = contrast
            .max((a - b).abs())
            .max((center - a).abs())
            .max((center - b).abs());
    }
    smooth((contrast - 0.055) / 0.18)
}

#[test]
fn defringe_preserves_flat_colour_and_limits_the_change_to_edges() {
    let src = Linear::from_fn(24, 16, |x, _| {
        image::Rgb(if x < 12 {
            [1500, 1000, 12000]
        } else {
            [50000; 3]
        })
    });
    let color = [0.3, 0.2, 0.8];
    let f = Finish {
        hue: hsl(color)[0].round() as u16,
        width: 20,
        amount: 70,
        ..Default::default()
    };
    let apply = |x| {
        f.apply(color, Vec2::ZERO, Vec2::splat(1.), 1., true, || {
            fringe_edge(&src, vec2(x, 0.5))
        })
    };
    assert_eq!(apply(0.1), color);
    assert!(apply(0.47)[2] < 0.6);
    assert_eq!(
        Finish::default().apply(color, Vec2::ZERO, Vec2::splat(1.), 1., true, || panic!()),
        color
    );
}

#[test]
#[ignore = "uses the local public Nikon RAW sample"]
fn vignette_process_on_camera_sample_matches_native_tile() {
    let path = std::path::Path::new("samples/Nikon D40X.NEF");
    let source = crate::decode::linear(path, &Default::default()).unwrap();
    let source = image::imageops::resize(&source, 320, 214, image::imageops::FilterType::Triangle);
    let mut legacy = Recipe::default();
    legacy.finish_process = false;
    legacy.advanced.finish = Finish { vignette: 80, preserve: 100, ..Default::default() };
    let old = crate::develop::render(&source, legacy.clone(), u32::MAX);
    let mut modern = legacy.clone();
    modern.finish_process = true;
    let new = crate::develop::render(&source, modern.clone(), u32::MAX);
    assert_ne!(old, new);
    let tile = crate::develop::native_tile(&source, modern.clone(), [0, 0, 80, 60]);
    assert_eq!(tile, image::imageops::crop_imm(&new, 0, 0, 80, 60).to_image());
    legacy.advanced.finish.vignette = -80;
    modern.advanced.finish.vignette = -80;
    assert_eq!(crate::develop::render(&source, legacy, u32::MAX), crate::develop::render(&source, modern, u32::MAX));
}

fn source_color(src: &Linear, p: Vec2) -> [f32; 3] {
    let x = (p.x * src.width() as f32) as u32;
    let y = (p.y * src.height() as f32) as u32;
    let lut = develop::transfer();
    src[(x.min(src.width() - 1), y.min(src.height() - 1))]
        .0
        .map(|v| lut[v as usize] as f32 / 65535.)
}
fn base_color(src: &Linear, at: Vec2) -> [f32; 3] {
    let uv = at.clamp(Vec2::ZERO, Vec2::splat(1.))
        * vec2((src.width() - 1) as f32, (src.height() - 1) as f32);
    src[(uv.x.round() as u32, uv.y.round() as u32)]
        .0
        .map(|v| v as f32 / 65535.)
}
pub fn canvas(
    ui: &mut Ui,
    response: &Response,
    image: Rect,
    r: &mut Recipe,
    s: &mut Controls,
    source: [u32; 2],
    original: Option<&Linear>,
) {
    if s.section == 4 && !source.contains(&0) && !s.thumbs.requested.is_empty() {
        s.thumbs.refresh(ui.ctx(), r, source, original);
    }
    if source.contains(&0) || !s.drawing() || !image.is_positive() {
        s.matte = None;
        s.mask_base = None;
        return;
    }
    let projection = Projection::borrowed(r, source);
    if matches!(s.section, 0 | 1 | 6) {
        let click = response.clicked();
        let pressed =
            response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
        // A fast press and move can arrive in one frame. Lock the original tone
        // for the gesture and consume the release position even between frames.
        let fast_press =
            if response.contains_pointer() && ui.input(|i| i.pointer.primary_released()) {
                ui.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            ..
                        } if response.rect.contains(*pos) => Some(*pos),
                        _ => None,
                    })
                })
            } else {
                None
            };
        let start = pressed
            || (click || response.drag_started() || fast_press.is_some())
                && s.target_start.is_none();
        if start
            && let Some(p) = fast_press
                .or_else(|| ui.input(|i| i.pointer.press_origin()))
                .or_else(|| response.interact_pointer_pos())
                .filter(|p| image.contains(*p))
            && let Some(src) = original
        {
            let at = (p - image.min) / image.size();
            let mut recipe = r.clone();
            recipe.advanced = Default::default();
            let dims = (projection.oriented * projection.extent)
                .round()
                .max(Vec2::splat(1.));
            let px = (at * dims).floor().min(dims - Vec2::splat(1.));
            let radius = if s.section == 6 { 0 } else { 1 };
            let x = (px.x as u32).saturating_sub(radius);
            let y = (px.y as u32).saturating_sub(radius);
            let w = (px.x as u32 + radius + 1).min(dims.x as u32) - x;
            let h = (px.y as u32 + radius + 1).min(dims.y as u32) - y;
            let sample = develop::render_part(src, recipe, u32::MAX, Some([x, y, w, h]));
            let mut c = [0.; 3];
            for pixel in sample.pixels() {
                for (sum, v) in c.iter_mut().zip(pixel.0) {
                    *sum += v as f32;
                }
            }
            let mut c =
                c.map(|sum| sum / (65535. * sample.width() as f32 * sample.height() as f32));
            if s.section == 1 {
                let a = &r.advanced;
                let master = a.spline(0);
                c = std::array::from_fn(|i| {
                    a.spline(i + 1).sample(master.sample(a.regions.map(c[i])))
                });
            }
            if s.section == 1 && s.point_mode {
                let a = &mut r.advanced;
                let mut color = c;
                if a.mixer != [[0; 3]; 8] {
                    color = mixer(color, &a.mixer);
                }
                if hsl(color)[1] > 0.015 {
                    point_color::pick(a, s, color);
                    s.stop();
                }
            } else if s.section == 1 {
                let [h, sat, _] = hsl(c);
                if sat > 0.015 {
                    s.color = nearest_color(h);
                    s.target_start = Some((p.y, r.advanced.mixer[s.color][s.target_axis] as i16));
                }
            } else if s.section == 6 {
                let [h, sat, _] = hsl(c);
                if sat > 0.02 {
                    let f = &mut r.advanced.finish;
                    f.hue = h.round() as u16;
                    if f.width == 0 {
                        f.width = 20;
                    }
                    if f.amount == 0 {
                        f.amount = 70;
                    }
                }
            } else if s.regional {
                let band = r.advanced.regions.band(luma(c));
                s.sampled = Some(band);
                s.target_start = Some((p.y, r.advanced.regions.amount[band] as i16));
            } else {
                let v = if s.channel == 0 {
                    luma(c)
                } else {
                    c[s.channel - 1]
                };
                let v = r.advanced.regions.map(v);
                let v = if s.channel == 0 {
                    v
                } else {
                    r.advanced.spline(0).sample(v)
                };
                let mut points = r.advanced.points(s.channel);
                let index = points
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, p)| p.x.abs_diff((v * 256.).round() as u16))
                    .filter(|(_, p)| (p.x as f32 - v * 256.).abs() <= 2.)
                    .map(|(i, _)| i)
                    .unwrap_or_else(|| {
                        point_curve::insert(&mut points, v, r.advanced.spline(s.channel).sample(v))
                    });
                let base = points[index].y;
                r.advanced.save_points(s.channel, points);
                s.sampled = Some(index);
                s.target_start = Some((p.y, base as i16));
            }
            if s.section == 6 {
                s.stop();
            }
        }
        if let Some((y, base)) = s.target_start
            && let Some(p) = response
                .interact_pointer_pos()
                .or_else(|| ui.input(|i| i.pointer.interact_pos()))
            && (response.dragged()
                || response.drag_stopped()
                || ui.input(|i| i.pointer.primary_released() && (p.y - y).abs() > 3.))
        {
            let dy = y - p.y;
            if s.section == 1 {
                if ui.input(|i| i.modifiers.alt) {
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(egui::Id::new("mixer-range"), 8 + s.color as u8)
                    });
                }
                r.advanced.mixer[s.color][s.target_axis] =
                    (base as f32 + dy * 0.65).round().clamp(-100., 100.) as i8;
            } else if s.regional {
                if let Some(i) = s.sampled.filter(|&i| i < 4) {
                    r.advanced.regions.amount[i] =
                        (base as f32 + dy).round().clamp(-100., 100.) as i8;
                }
            } else if let Some(index) = s.sampled {
                let mut points = r.advanced.points(s.channel);
                if let Some(pt) = points.get_mut(index) {
                    pt.y = (base as f32 + dy).round().clamp(0., 256.) as u16;
                    r.advanced.save_points(s.channel, points);
                }
            }
        }
        if !response.is_pointer_button_down_on() {
            s.target_start = None;
        }
        return;
    }
    if s.section == 5 {
        // History navigation can restore a different stroke while a button
        // is still held. Never continue the previous gesture into it.
        if ui.input(|i| {
            i.modifiers.command && (i.key_pressed(egui::Key::Z) || i.key_pressed(egui::Key::Y))
        }) {
            s.stop();
            return;
        }
        let selected = &r.advanced.spots[s.spot];
        let source_center = selected
            .from
            .and_then(|p| projection.unmap(point(p)))
            .map(|uv| image.min + uv * image.size());
        let grab_radius =
            (selected.radius as f32 * 0.001 * projection.size.min_elem() * image.width()
                / (projection.oriented.x * projection.extent.x))
                .max(10.);
        let grab = |at: egui::Pos2| {
            source_center
                .filter(|c| !s.hide_repairs && !s.edit_source && c.distance(at) <= grab_radius + 2.)
                .map(|c| c - at)
        };
        let over = response.hover_pos().and_then(grab).is_some();
        if response.drag_started() || response.clicked() {
            let offset = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos())
                .and_then(grab);
            let alt = ui.input(|i| i.modifiers.alt);
            s.moving_drag = offset.is_some() || alt;
            s.source_grab = if alt || s.move_source {
                Vec2::ZERO
            } else {
                offset.unwrap_or_default()
            };
        }
        if over || s.moving_drag {
            response.clone().on_hover_and_drag_cursor(if s.moving_drag {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }
        let start_new = !s.moving_drag
            && (response.drag_started() || response.clicked())
            && !s.move_source
            && !s.edit_source
            && !ui.input(|i| i.modifiers.alt);
        if start_new && r.advanced.spots[s.spot].to.is_some() {
            let old = r.advanced.spots[s.spot];
            s.spot = r.advanced.spots.len();
            s.pending_spot = Some(Spot {
                heal: old.heal,
                patch: old.patch,
                radius: old.radius,
                opacity: old.opacity,
                feather: old.feather,
                ..Default::default()
            });
        }
        s.spot = s.spot.min(r.advanced.spots.len());
        let stored = r.advanced.spots[s.spot];
        let mut draft = if stored.to.is_some() {
            stored
        } else {
            s.pending_spot.unwrap_or(Spot {
                radius: 5,
                ..Default::default()
            })
        };
        let spot = &mut draft;
        if std::mem::take(&mut s.refresh_source)
            && let Some(src) = original
        {
            spot.match_source(src, true);
        }

        let radius = spot.radius as f32 * 0.001 * projection.size.min_elem() * image.width()
            / (projection.oriented.x * projection.extent.x);
        let painter = ui.painter_at(response.rect.intersect(image));
        if !over
            && !s.moving_drag
            && let Some(at) = response.hover_pos()
        {
            painter.circle_stroke(at, radius, (1., C::WHITE));
        }
        let sensor = |p| pack(projection.map((image.clamp(p) - image.min) / image.size()));
        if spot.used == 0 {
            s.edit_source = false;
            s.source_drag = None;
        }
        let moving =
            s.move_source || s.moving_drag || (response.clicked() && ui.input(|i| i.modifiers.alt));
        let editing = s.edit_source && !moving;
        if editing && response.drag_started() {
            s.source_drag = ui.input(|i| i.pointer.press_origin()).and_then(|press| {
                (0..=spot.used as usize)
                    .filter_map(|i| {
                        let at = image.min + projection.unmap(spot.source_at(i)?)? * image.size();
                        let d = at.distance_sq(press);
                        (d <= 144.).then_some((i, d))
                    })
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i)
            });
        }
        if (moving || editing || !s.manual_spot || response.clicked())
            && (response.dragged() || response.drag_stopped() || response.clicked())
            && let Some(end) = response.interact_pointer_pos()
        {
            let p = sensor(end);
            if editing {
                if let Some(i) = s.source_drag {
                    spot.reshape(i, p);
                }
            } else if moving {
                if spot.to.is_some() {
                    spot.move_to(if s.moving_drag {
                        sensor(end + s.source_grab)
                    } else {
                        p
                    });
                }
            } else {
                if response.drag_started() || response.clicked() || spot.to.is_none() {
                    let start = sensor(ui.input(|i| i.pointer.press_origin()).unwrap_or(end));
                    spot.to = Some(start);
                    let mut source = point(start);
                    let dx = spot.radius as f32 * 0.003;
                    source.x += if source.x > 0.5 { -dx } else { dx };
                    spot.from = Some(pack(source));
                    spot.path = Default::default();
                    spot.source = None;
                    spot.used = 0;
                }
                spot.append(p);
                if (response.clicked() || response.drag_stopped())
                    && let Some(src) = original
                {
                    spot.match_source(src, false);
                }
            }
        }
        if !response.is_pointer_button_down_on() {
            s.source_drag = None;
            s.moving_drag = false;
        }
        if !s.hide_repairs
            && let (Some(to), Some(from)) = (spot.to, spot.from)
        {
            if let (Some(a), Some(b)) = (projection.unmap(point(from)), projection.unmap(point(to)))
            {
                let a = image.min + a * image.size();
                let b = image.min + b * image.size();
                if a.distance(b) > 2. * radius {
                    let dir = (b - a).normalized();
                    painter.arrow(a + dir * radius, b - a - dir * radius * 2., (1., C::WHITE));
                }
            }
            for (source, col) in [(false, C::YELLOW), (true, C::LIGHT_BLUE)] {
                let mut last = None;
                for (i, pos) in std::iter::once(to)
                    .chain(spot.path.iter().copied().take(spot.used as usize))
                    .enumerate()
                {
                    let p = if source {
                        spot.source_at(i).unwrap_or_else(|| point(pos))
                    } else {
                        point(pos)
                    };
                    if let Some(uv) = projection.unmap(p) {
                        let at = image.min + uv * image.size();
                        if let Some(prev) = last {
                            painter.line_segment([prev, at], (2., col));
                        } else {
                            painter.circle_stroke(at, radius, (1., col));
                            // Distinguish the two endpoints even without relying on colour.
                            painter.text(
                                at + vec2(radius + 4., 0.),
                                egui::Align2::LEFT_CENTER,
                                if source { "Source" } else { "Target" },
                                egui::FontId::proportional(11.),
                                col,
                            );
                            if source && !editing {
                                let hot = over || s.moving_drag;
                                painter.circle_filled(
                                    at,
                                    if hot { 5. } else { 3.5 },
                                    if hot { C::WHITE } else { col },
                                );
                                painter.circle_stroke(
                                    at,
                                    if hot { 5. } else { 3.5 },
                                    (1., C::BLACK),
                                );
                            }
                        }
                        if source && editing {
                            painter.circle_filled(
                                at,
                                4.,
                                if s.source_drag == Some(i) {
                                    C::WHITE
                                } else {
                                    col
                                },
                            );
                            painter.circle_stroke(at, 4., (1., C::BLACK));
                        }
                        last = Some(at);
                    }
                }
            }
        }
        if spot.to.is_some() {
            if stored != *spot {
                r.advanced.spots[s.spot] = *spot;
            }
        }
        if moving || editing || !s.manual_spot {
            return;
        }
        if (response.dragged() || response.drag_stopped())
            && let Some(start) = ui.input(|i| i.pointer.press_origin()).or(s.spot_origin)
            && image.contains(start)
            && let Some(end) = response.interact_pointer_pos()
        {
            s.spot_origin = Some(start);
            let at = image.clamp(end);
            painter.circle_stroke(start, radius, (1., C::YELLOW));
            painter.line_segment([start, at], (1., C::WHITE));
            if response.drag_stopped() {
                spot.used = 0;
                spot.path = Default::default();
                spot.source = None;
                spot.to = Some(pack(projection.map((start - image.min) / image.size())));
                spot.from = Some(pack(projection.map((at - image.min) / image.size())));
                if stored != *spot {
                    r.advanced.spots[s.spot] = *spot;
                }
                s.spot_origin = None;
            }
        }
        return;
    }

    let sensor = |p: egui::Pos2| projection.map((p - image.min) / image.size());
    if let Some(i) = r.advanced.layer_refs().position(|(id, _)| id == s.mask_id) {
        s.mask = i;
    } else if s.mask_id != 0 || s.mask >= r.advanced.layer_refs().count() {
        s.stop();
        return;
    }
    let mut draft = *r.advanced.mask_at(s.mask);
    let m = &mut draft;
    if m.kind == Kind::Off {
        s.stop();
        return;
    }
    let area = image.intersect(response.rect).intersect(ui.clip_rect());
    if !area.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(area);
    // Reserve the coverage layer before drawing the cursor, loupe, pins and guides.
    // Cached and newly generated textures must share the same stacking order.
    let coverage = painter.add(egui::Shape::Noop);
    if m.kind == Kind::Brush {
        response.context_menu(|ui| {
            ui.strong("Brush");
            picker::modes(ui, s);
            picker::presets(ui, s);
            picker::sliders(ui, s);
        });
    }
    let alt = ui.input(|i| i.modifiers.alt);
    let erase = s.erase || alt;
    let [tip_radius, tip_feather, tip_flow] = s.brushes.tip(erase);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        if m.kind == Kind::Brush
            && let Some(pos) = response.hover_pos()
        {
            let live_radius = if s.pen_pressure && s.painting && m.count > 0 {
                brush::radius(m.starts[m.count as usize - 1], tip_radius)
            } else {
                tip_radius
            };
            let radius = live_radius as f32
                * 0.01
                * projection.size.min_elem()
                * projection.zoom
                * image.width()
                / (projection.oriented.x * projection.extent.x);
            painter.circle_stroke(pos, radius, (3., C::from_black_alpha(150)));
            painter.circle_stroke(pos, radius, (1., C::WHITE));
            painter.circle_stroke(
                pos,
                radius * (1. - tip_feather as f32 * 0.01),
                (1., C::from_white_alpha(150)),
            );
            painter.text(
                pos,
                egui::Align2::CENTER_CENTER,
                if erase { "âˆ’" } else { "+" },
                egui::FontId::proportional(17.),
                C::WHITE,
            );
        }
    }
    let down = response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
    if down || response.clicked() {
        s.overlay_hidden = false;
    }
    let gradient = matches!(m.kind, Kind::Linear | Kind::Radial);
    let grip_area = if gradient {
        response.rect.intersect(ui.clip_rect())
    } else {
        area
    };
    if m.kind == Kind::Linear && !down && !response.dragged() {
        crate::guidance::first_use(ui.ctx(), "Gradient", response.rect);
    }
    let touch = ui.input(|i| i.any_touches());
    // egui clears press_origin on release. A quick stroke may also arrive
    // entirely inside one frame and never raise drag_started/drag_stopped.
    // Respect canvas ownership and use the actual release, not a later hover.
    let (press, release, pointer, focused, moves) = ui.input(|input| {
        let mut press = None;
        let mut release = None;
        let mut moves = 0..input.events.len();
        for (index, event) in input.events.iter().enumerate() {
            if let egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                ..
            } = event
            {
                if *pressed {
                    press = Some(*pos);
                    release = None;
                    moves = index + 1..input.events.len();
                } else {
                    release = Some(*pos);
                    moves.end = index;
                }
            }
        }
        (
            press,
            release,
            input.pointer.interact_pos(),
            input.focused,
            moves,
        )
    });
    let quick = press.is_some() && release.is_some() && response.hovered();
    if !focused {
        s.cancel_drag();
    } else if let Some(at) = press {
        s.mask_press = ((down || quick || response.clicked())
            && response.rect.contains(at)
            && (gradient || image.contains(at)))
        .then_some(at);
    }
    let fresh = press.is_some();
    let released = release.is_some() && !response.clicked();
    if (down || release.is_some())
        && let Some(start) = s.mask_press
    {
        if let Some(end) = release.or(pointer) {
            let p = pack(sensor(image.clamp(end)));
            if s.loupe
                && down
                && let Some(src) = original
            {
                picker::magnify(&painter, src, point(p), end, area);
            }
            if matches!(m.kind, Kind::Portrait | Kind::Eye)
                && original.is_some_and(|src| {
                    portrait::handle(
                        m,
                        s,
                        src,
                        sensor(start),
                        point(p),
                        response.clicked(),
                        released,
                    )
                })
            {
                if down && s.face_mode == 3 {
                    painter.rect_stroke(
                        Rect::from_two_pos(start, end),
                        2.,
                        (1.5, C::WHITE),
                        egui::StrokeKind::Inside,
                    );
                }
            } else if matches!(m.kind, Kind::Foreground | Kind::Sky | Kind::Lasso) {
                if m.kind == Kind::Foreground
                    && (s.guide == 0 || m.count < 2 || s.guide_origin.is_some())
                {
                    if m.count < 2 {
                        s.guide = 0;
                    }
                    selection::guided::box_drag(m, s, &projection, image, start, end, touch);
                } else if let Some(src) = original {
                    selection::guided::draw(
                        m,
                        s,
                        src,
                        sensor(start),
                        p,
                        fresh,
                        response.clicked(),
                        alt,
                    );
                }
            } else if m.kind == Kind::Wand {
                if response.clicked() {
                    m.points[0] = p;
                    m.count = 1;
                }
            } else if m.kind == Kind::Brush {
                if fresh || (response.clicked() && !s.painting) {
                    let saved = m.radius;
                    if m.count > 0 && m.starts[0] == 0 {
                        m.starts[0] = saved as i8;
                    }
                    let size = tip_radius;
                    m.radius = size;
                    if s.pen_pressure
                        && let Some(width) = ui.input(|input| {
                            input
                                .events
                                .iter()
                                .find_map(|e| brush::force(e, egui::TouchPhase::Start, start, size))
                        })
                    {
                        m.radius = width;
                    }
                    s.painting = m.begin(pack(sensor(start)), erase);
                    m.radius = saved;
                    if s.painting {
                        m.stroke_v1[m.strokes() - 1] = [tip_feather + 1, tip_flow];
                    }
                    if s.painting
                        && s.edge_aware
                        && let Some(src) = original
                    {
                        let c = if m.locked {
                            source_color(src, sensor(start))
                        } else {
                            base_color(
                                s.adjusted_base(src, matte::unmasked(r)),
                                (start - image.min) / image.size(),
                            )
                        };
                        m.edge[m.strokes() - 1] = brush::encode(c);
                    }
                }
                if s.painting {
                    // A fast turn can arrive entirely between two frames.
                    // Exclude hover before the press and after the release.
                    ui.input(|input| {
                        // egui-winit emits the pressure sample immediately before
                        // its matching pointer move, including coalesced turns.
                        for i in moves {
                            if let egui::Event::PointerMoved(pos) = input.events[i] {
                                let marker = if s.pen_pressure && i > 0 {
                                    brush::force(
                                        &input.events[i - 1],
                                        egui::TouchPhase::Move,
                                        pos,
                                        tip_radius,
                                    )
                                    .map_or(0, |width| 50 + width as i8)
                                } else {
                                    0
                                };
                                m.append_point(pack(sensor(image.clamp(pos))), marker);
                            }
                        }
                    });
                    m.append_point(p, 0)
                }
            } else if m.spatial() && (down || released) {
                let id = r.advanced.layer_refs().nth(s.mask).unwrap().0;
                let (drag, active, _) = s.gradient.get_or_insert_with(|| {
                    (
                        if (gradient && s.redraw_gradient.take() == Some(s.mask_id))
                            || (m.kind == Kind::Eye && s.refit_eye == Some(s.mask_id))
                        {
                            handles::Drag::New(sensor(start))
                        } else {
                            handles::Drag::begin(
                                m,
                                handles::handles(m, &projection, image)
                                    .map(|p| handles::visible_grips(m, p, grip_area)),
                                start,
                                sensor(start),
                                touch,
                            )
                        },
                        id,
                        Box::new(*m),
                    )
                });
                if id == *active
                    && ((!gradient && m.kind != Kind::Eye) || response.dragged() || released)
                {
                    if m.kind == Kind::Eye && !matches!(*drag, handles::Drag::Miss) {
                        s.refit_eye = None;
                        s.fit_note.clear();
                    }
                    let mut target = if gradient { sensor(end) } else { point(p) };
                    let aspect = projection.aspect();
                    if let handles::Drag::New(origin) = *drag
                        && ui.input(|i| i.modifiers.shift)
                    {
                        let d = (target - origin) * aspect;
                        if m.kind == Kind::Radial {
                            let r = d.abs().max_elem();
                            target = origin + vec2(r.copysign(d.x), r.copysign(d.y)) / aspect;
                        } else if m.kind == Kind::Linear {
                            if d.x.abs() > d.y.abs() {
                                target.y = origin.y;
                            } else {
                                target.x = origin.x;
                            }
                        }
                    }
                    drag.update(m, target, aspect);
                }
            } else if (m.kind.tonal() || m.kind == Kind::Color)
                && m.locked
                && let Some(src) = original
            {
                let sample = Rect::from_two_pos(image.clamp(start), image.clamp(end));
                if down {
                    painter.rect_stroke(sample, 0., (1.5, C::WHITE), egui::StrokeKind::Inside);
                }
                if release.is_some() {
                    ranges::sample(m, sample, ui.input(|i| i.modifiers.shift), |at| {
                        source_color(src, sensor(at))
                    });
                }
            } else if m.kind == Kind::Depth && response.clicked() {
                m.center = r.advanced.depth.sample(point(p));
            } else if !m.spatial()
                && response.clicked()
                && let Some(src) = original
            {
                let c = if m.locked {
                    source_color(src, sensor(end))
                } else {
                    let dims = (projection.oriented * projection.extent)
                        .round()
                        .max(Vec2::splat(1.));
                    let px = ((end - image.min) / image.size() * dims)
                        .floor()
                        .min(dims - Vec2::splat(1.));
                    let mut sample_recipe = matte::unmasked(r);
                    let mut sample = develop::render_part(
                        src,
                        sample_recipe.clone(),
                        u32::MAX,
                        Some([px.x as u32, px.y as u32, 1, 1]),
                    );
                    sample_recipe.advanced.finish = Default::default();
                    sample_recipe.advanced.effects[0..2].fill(0);
                    apply(
                        &mut sample,
                        sample_recipe.clone(),
                        1.,
                        [px.x as u32, px.y as u32, 1, 1],
                        source,
                        [dims.x as u32, dims.y as u32],
                    );
                    sample[(0, 0)].0.map(|v| v as f32 / 65535.)
                };
                if m.kind == Kind::Color {
                    let [h, sat, _] = hsl(c);
                    if sat >= 0.015 {
                        m.center = h.round() as u16;
                    }
                } else {
                    if m.kind.tonal() {
                        ranges::sample(m, Rect::from_min_max(end, end), false, |_| c);
                    } else {
                        m.center = (luma(c) * 100.).round() as u16;
                    }
                }
            }
        }
    }
    if !down {
        s.mask_press = None;
        s.guide_origin = None;
        s.painting = false;
        s.gradient = None;
    }
    let changed = *r.advanced.mask_at(s.mask) != *m;
    if changed {
        *r.advanced.mask_mut(s.mask) = *m;
    }
    if m.kind == Kind::Foreground {
        selection::guided::paint(
            &painter,
            m,
            s,
            &projection,
            image,
            response.hover_pos(),
            alt,
        );
    }
    if let Some(pins) = handles::handles(m, &projection, image) {
        handles::paint(
            &ui.painter_at(grip_area),
            m,
            pins,
            response.hover_pos(),
            touch,
            s.gradient.as_ref().map(|g| g.0),
        );
    }
    if s.overlay_mode() == 2 {
        s.matte = None;
        s.mask_base = None;
        return;
    }
    // A stationary box press should retain the refined texture. Continue using
    // the live size through pauses once an actual drag has started.
    let down = down
        && (m.kind != Kind::Foreground
            || s.guide != 0
            || changed
            || s.matte.as_ref().is_some_and(|(key, _)| key.view.live));
    let blue = s.overlay == 1;
    let view = MatteView {
        map: s.range_map && m.kind.tonal(),
        image,
        area,
        source: original.map_or(0, |v| v.as_ptr() as usize),
        dimensions: source,
        slot: s.mask,
        solo: s.component_only,
        blue,
        histogram: s.mask_hist,
        clip: s.mask_clip,
        edges: s.overlay == 3,
        live: down,
    };
    let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
    let display = |texture: &egui::TextureHandle| {
        painter.set(
            coverage,
            egui::Shape::image(texture.id(), area, uv, C::WHITE),
        )
    };
    if let Some((old, texture)) = &s.matte
        && old.view == view
        && old.recipe == *r
    {
        display(texture);
        return;
    }
    let group = overlay_group(&r.advanced, s.mask, s.component_only);
    if group.is_empty() {
        s.matte = None;
        s.mask_base = None;
        return;
    }
    let needs_base = original.is_some()
        && group
            .iter()
            .any(|m| !m.locked && (!m.spatial() || m.edge.iter().any(|&v| v != 0)));
    if !needs_base {
        s.mask_base = None;
    }
    if let Some((old, texture)) = &mut s.matte
        && old.view == view
        && matte::reusable(&old.recipe, r, &view, &group, needs_base)
    {
        old.recipe.clone_from(r);
        display(texture);
        return;
    }
    let fields: Vec<_> = group
        .iter()
        .map(|m| selection::Prepared::new(m, &r.advanced, projection.aspect(), original, None))
        .collect();
    let (histogram, clip) = (s.mask_hist, s.mask_clip);
    let raw = original.filter(|_| s.mask_hist || group.iter().any(|m| m.needs_source()));
    let base = if needs_base {
        original.map(|src| s.adjusted_base(src, matte::unmasked(r)))
    } else {
        None
    };
    // Sample just the visible area. Refine on release and reuse the GPU
    // texture as the cursor moves. A full-size matte is never required.
    let limit = if down { 144. } else { 512. };
    let dims = (area.size() * (limit / area.size().max_elem()).min(1.))
        .ceil()
        .max(Vec2::splat(1.));
    let size = [dims.x as usize, dims.y as usize];
    let mut matte = egui::ColorImage::new(size, C::TRANSPARENT);
    let aspect = projection.aspect();
    s.bins = matte::raster(&mut matte.pixels, size[0], |x, y, bins| {
        let pos = area.min + area.size() * vec2(x as f32 + 0.5, y as f32 + 0.5) / dims;
        let p = sensor(pos);
        let c = base
            .map(|src| base_color(src, (pos - image.min) / image.size()))
            .unwrap_or([0.; 3]);
        let rgb = raw.map(|v| source_color(v, p)).unwrap_or(c);
        let w = overlay_colors(&group, &fields, p, aspect, c, rgb);
        if histogram && w > 0. {
            let bin = (luma(rgb) * 31.).round() as usize;
            bins[bin.min(31)] += (w * 100.).round() as u32;
            if clip {
                return if rgb.iter().any(|&v| v >= 0.9999) {
                    C::RED
                } else if rgb.iter().all(|&v| v < 0.001) {
                    C::BLUE
                } else {
                    C::TRANSPARENT
                };
            }
        }
        if view.map {
            let gray = luma(if m.locked { rgb } else { c }) * 255.;
            let tint = if blue {
                [40., 150., 255.]
            } else {
                [255., 45., 38.]
            };
            let [r, g, b] = tint.map(|v| (gray + (v - gray) * w * 0.55) as u8);
            return C::from_rgb(r, g, b);
        }
        if blue {
            C::from_rgba_unmultiplied(40, 150, 255, (w * 100.) as u8)
        } else {
            C::from_rgba_unmultiplied(255, 45, 38, (w * 100.) as u8)
        }
    });
    if s.overlay == 3 && !view.map && !(s.mask_hist && s.mask_clip) {
        let copy = matte.pixels.clone();
        for (i, pixel) in matte.pixels.iter_mut().enumerate() {
            let a = copy[i].a();
            *pixel = if (i % size[0] != 0 && a.abs_diff(copy[i - 1].a()) > 8)
                || (i >= size[0] && a.abs_diff(copy[i - size[0]].a()) > 8)
            {
                C::YELLOW
            } else {
                C::TRANSPARENT
            };
        }
    }
    let options = egui::TextureOptions::LINEAR;
    let key = MatteKey {
        recipe: r.clone(),
        view,
    };
    if let Some((old, texture)) = &mut s.matte {
        texture.set(matte, options);
        **old = key;
        display(texture);
    } else {
        let texture = ui.ctx().load_texture("mask coverage", matte, options);
        display(&texture);
        s.matte = Some((Box::new(key), texture));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn panel_reset_keeps_other_adjustments() {
        let mut a = Advanced::default();
        a.curves[2][4] = 18;
        a.finish.grain = 45;
        a.finish.amount = 76;
        a.grade[1] = [180, 35];
        a.grade[0] = [310, 40];
        assert!(modified(&a, 7));
        reset(&mut a, 7);
        assert!(!modified(&a, 7));
        assert!(modified(&a, 2));
        reset(&mut a, 3);
        assert_eq!(a.finish.amount, 76);
        assert_eq!(a.finish.grain, 0);
        reset(&mut a, 5);
        assert_eq!(a.curves[2][4], 18);
        assert_eq!(a.grade[1], [180, 35]);
        reset(&mut a, 2);
        reset(&mut a, 0);
        assert!(neutral(&a));
    }
    use super::*;
    use image::{Rgb, imageops::crop_imm};
    #[test]
    fn mixer_is_selective_across_all_eight_bands() {
        for i in 0..8 {
            let original = rgb(HUES[i], 0.7, 0.5);
            let opposite = rgb(HUES[(i + 4) % 8], 0.7, 0.5);
            for axis in 0..3 {
                let mut mix = [[0; 3]; 8];
                mix[i][axis] = -50;
                let changed = mixer(original, &mix);
                assert!(
                    changed
                        .iter()
                        .zip(original)
                        .any(|(x, y)| (x - y).abs() > 0.05)
                );
                assert!(
                    mixer(opposite, &mix)
                        .iter()
                        .zip(opposite)
                        .all(|(x, y)| (x - y).abs() < 0.00001)
                );
                assert_eq!(mixer([0.5; 3], &mix), [0.5; 3]);
            }
        }
    }
    #[test]
    fn split_toning_changes_shadows_and_highlights_independently() {
        let mut r = Recipe::default();
        r.advanced.grade[0] = [240, 50];
        r.advanced.grade[2] = [30, 50];
        let mut img = Linear::from_fn(2, 1, |x, _| Rgb([if x == 0 { 12000 } else { 53000 }; 3]));
        apply(&mut img, r.clone(), 1., [0, 0, 2, 1], [2, 1], [2, 1]);
        assert!(img[(0, 0)][2] > img[(0, 0)][0]);
        assert!(img[(1, 0)][0] > img[(1, 0)][2]);
        assert_eq!(r.advanced.grade[1], [0, 0]);
    }
    #[test]
    fn separate_channels_and_master() {
        for channel in 0..4 {
            let mut r = Recipe::default();
            r.advanced.curves[channel][4] = 40;
            let mut img = Linear::from_pixel(2, 2, Rgb([32768; 3]));
            apply(&mut img, r.clone(), 1., [0, 0, 2, 2], [2, 2], [2, 2]);
            for (k, v) in img[(0, 0)].0.into_iter().enumerate() {
                if channel == 0 || k + 1 == channel {
                    assert!(v > 42000)
                } else {
                    assert_eq!(v, 32768)
                }
            }
        }
    }
    #[test]
    fn wheel_gestures_preserve_locks_and_use_counterclockwise_hue() {
        let start = [90, 50];
        let from = vec2(0., -0.5);
        let to = vec2(0.6, -0.8);
        use egui::Modifiers as M;
        assert_eq!(wheel_value(start, from, to, M::NONE), [53, 100]);
        assert_eq!(wheel_value(start, from, to, M::SHIFT), [90, 80]);
        assert_eq!(wheel_value(start, from, to, M::CTRL), [53, 50]);
        assert_eq!(wheel_value(start, from, to, M::COMMAND), [53, 50]);
        assert_eq!(wheel_value(start, from, vec2(0., -1.), M::ALT), [90, 60]);
        assert_eq!(wheel_value(start, from, Vec2::ZERO, M::NONE), [90, 0]);
        assert_eq!(wheel_value(start, from * 2.1, Vec2::Y, M::NONE), [270, 50]);
    }
    #[test]
    fn full_blending_keeps_tonal_order_and_balance() {
        for balance in [-100, 0, 81, 100] {
            let mut last = [1., 0., 0.];
            for i in 0..=100 {
                let w = grade_weights(i as f32 / 100., balance, 50);
                assert!(w[0] <= last[0] + 1e-6 && w[2] >= last[2] - 1e-6);
                assert!((w.iter().sum::<f32>() - 1.).abs() < 1e-6);
                last = w;
            }
            assert_eq!(last, [0., 0., 1.]);
        }
        let render = |balance| {
            let mut r = Recipe::default();
            r.advanced.grade[0] = [227, 58];
            r.advanced.blend_offset = 50;
            r.advanced.balance = balance;
            let mut img = Linear::from_pixel(1, 1, Rgb([32768; 3]));
            apply(&mut img, r, 1., [0, 0, 1, 1], [1, 1], [1, 1]);
            img[(0, 0)][2]
        };
        assert!(render(0) > render(81));
    }
    #[test]
    fn midtones_balance_blending_and_old_edits() {
        assert_eq!(grade_weights(0.5, 0, 0), [0.25, 0.5, 0.25]);
        assert!(grade_weights(0.5, 0, -50)[1] > 0.5);
        assert!(grade_weights(0.5, 0, 50)[1] < 0.5);
        assert!(grade_weights(0.5, 45, 0)[2] > grade_weights(0.5, -45, 0)[2]);
        let mut r = Recipe {
            advanced: serde_json::from_str::<Advanced>(r#"{"grade":[[0,0],[0,0],[0,0]]}"#).unwrap(),
            ..Default::default()
        };
        assert!(neutral(&r.advanced));
        r.advanced.lightness[1] = 40;
        let mut img = Linear::from_fn(3, 1, |x, _| Rgb([[0, 32768, 65535][x as usize]; 3]));
        apply(&mut img, r.clone(), 1., [0, 0, 3, 1], [3, 1], [3, 1]);
        assert_eq!(img[(0, 0)].0, [0; 3]);
        assert!(img[(1, 0)][0] > 36000);
        assert_eq!(img[(2, 0)].0, [65535; 3]);
        r.advanced.global = [200, 60];
        r.advanced.balance = -22;
        r.advanced.blend_offset = 20;
        assert_eq!(
            serde_json::from_slice::<Recipe>(&serde_json::to_vec(&r).unwrap()).unwrap(),
            r
        );
        assert!(r.validate().is_ok());
    }
    #[test]
    fn compact_valid_and_well_bounded() {
        // Each added vertex needs two coordinates and one signed stroke marker.
        let extra = 4 * ((brush::VERTICES - 14) * 4 + brush::VERTICES + 6 + brush::CAPACITY * 2)
            + std::mem::size_of::<point_curve::Inputs>()
            + std::mem::size_of::<Option<point_color::PointColor>>()
            + 2 * (412 + brush::CAPACITY * 2) // inlined legacy masks include per-stroke styles
            + 6 * 50
            + 6 * std::mem::size_of::<Option<[[u16; 2]; 12]>>();
        assert!(std::mem::size_of::<Advanced>() <= 640 + extra);
        assert!(std::mem::size_of::<Recipe>() <= 768 + extra + 20); // Q12 camera matrix and alignment
        let mut a = Advanced::default();
        assert!(neutral(&a) && valid(&a));
        a.masks[0].count = 255;
        assert!(!valid(&a));
        a.masks[0].count = 0;
        a.curves[2][8] = 1;
        assert!(!valid(&a));
    }
    #[test]
    fn panning_source_drag_keeps_offset_and_destination() {
        let mut s = Controls::default();
        s.open(5);
        let mut r = Recipe::default();
        r.advanced.spots[0] = Spot {
            to: Some(pack(vec2(0.7, 0.5))),
            from: Some(pack(vec2(0.3, 0.5))),
            radius: 50,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut frame = |x, button: Option<bool>| {
            let pos = pos2(x, 300.);
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = button {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000., 600.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ctx, |ui| {
                            let (area, hit) = ui.allocate_exact_size(
                                ui.available_size(),
                                egui::Sense::click_and_drag(),
                            );
                            canvas(ui, &hit, area, &mut r, &mut s, [1000, 600], None);
                        });
                },
            );
        };
        frame(320., None);
        frame(320., Some(true));
        frame(400., None);
        frame(400., Some(false));
        assert_eq!(r.advanced.spots.len(), 1);
        let spot = r.advanced.spots[0];
        assert_eq!(spot.to, Some(pack(vec2(0.7, 0.5))));
        assert!((point(spot.from.unwrap()).x - 0.38).abs() < 0.001);
    }
    #[test]
    fn extra_components_and_repair_paths() {
        let mut a: Advanced = serde_json::from_str(r#"{"more":[{},{}]}"#).unwrap();
        a.mask_mut(4).kind = Kind::Brush;
        a.mask_mut(5).kind = Kind::Luminance;
        a.mask_mut(5).operation = 3;
        assert_eq!(overlay_group(&a, 5, false).len(), 2);
        let s = &mut a.spots[0];
        s.to = Some([1000, 1000]);
        s.from = Some([1000, 9000]);
        for i in 1..=50 {
            s.append([i * 1000, 1000]);
        }
        assert_eq!(s.path[s.used as usize - 1], [50000, 1000]);
        assert!(valid(&a));
        assert_eq!(
            serde_json::from_slice::<Advanced>(&serde_json::to_vec(&a).unwrap()).unwrap(),
            a
        );
    }
    #[test]
    fn independent_clone_path_and_legacy_restore() {
        let mut a = Advanced::default();
        let s = &mut a.spots[0];
        s.to = Some(pack(vec2(0.25, 0.5)));
        s.from = Some(pack(vec2(0.25, 0.2)));
        s.heal = false;
        s.radius = 40;
        s.append(pack(vec2(0.5, 0.5)));
        s.append(pack(vec2(0.75, 0.5)));
        let before = a.clone();
        let s = &mut a.spots[0];
        s.reshape(1, pack(vec2(0.5, 0.8)));
        assert_eq!(s.path, before.spots[0].path);
        assert_eq!(s.to, before.spots[0].to);
        assert_eq!(s.from, before.spots[0].from);
        assert!((s.source_at(2).unwrap().y - 0.2).abs() < 0.0001);
        let src = Linear::from_fn(100, 100, |_, y| Rgb([y as u16 * 600; 3]));
        let sample = |a: &Advanced, x: f32| {
            let mut c = [0.; 3];
            retouch(&prepare_spots(&src, a), &src, [x, 50.], &mut c, [1.; 3], 1.);
            c[0] * 65535. / 600. + 0.5
        };
        assert!((sample(&before, 50.) - 20.).abs() < 0.01);
        assert!((sample(&a, 50.) - 80.).abs() < 0.01);
        assert!((sample(&a, 37.5) - 50.).abs() < 0.01);
        assert!((sample(&a, 75.) - 20.).abs() < 0.01);
        let mut healed = a.clone();
        healed.spots[0].heal = true;
        for x in [25., 37.5, 50., 62.5, 75.] {
            assert!((sample(&healed, x) - 50.).abs() < 0.01);
        }
        assert!(valid(&a));
        let restored: Advanced = serde_json::from_slice(&serde_json::to_vec(&a).unwrap()).unwrap();
        assert_eq!(a, restored);
        assert!(a.has_source_paths());
        assert!(!before.has_source_paths());
        assert_eq!(
            Recipe {
                advanced: a.clone(),
                finish_process: false,
                ..Default::default()
            }
            .storage_version(),
            8
        );
        assert_eq!(
            Recipe {
                advanced: before.clone(),
                finish_process: false,
                ..Default::default()
            }
            .storage_version(),
            7
        );
        let s = &mut a.spots[0];
        let shape = s.source_at(1).unwrap() - s.source_at(0).unwrap();
        s.move_to([65535, 65535]);
        assert!((s.source_at(1).unwrap() - s.source_at(0).unwrap() - shape).length() < 0.0001);
        assert_eq!(s.source_at(1).unwrap().y, 1.);
        assert_eq!(s.source_at(2).unwrap().x, 1.);
        a = before;
        assert!(a.spots[0].source.is_none());
        assert!((sample(&a, 50.) - 20.).abs() < 0.01);
    }
    // Repeatable full-resolution holdout. The decoder reads only. A dark
    // blemish is injected in memory, then the original pixels are restored.
    #[test]
    #[ignore = "set FB_REPAIR_FILES to a path list of local test photographs"]
    fn repair_quality_local() {
        let files = std::env::var_os("FB_REPAIR_FILES").unwrap();
        for path in std::env::split_paths(&files) {
            let mut src = crate::decode::linear(&path, &Default::default()).unwrap();
            let (w, h) = src.dimensions();
            let size = vec2(w as f32, h as f32);
            let mut sites = Vec::new();
            for iy in 3..17 {
                for ix in 3..17 {
                    let (x, y) = (ix * w / 20, iy * h / 20);
                    let mut sum = 0.;
                    let mut sq = 0.;
                    for j in y - 10..=y + 10 {
                        for i in x - 10..=x + 10 {
                            let l = src[(i, j)][1] as f64 / 65535.;
                            sum += l;
                            sq += l * l;
                        }
                    }
                    if (0.02..0.85).contains(&(sum / 441.)) {
                        sites.push((sq - sum * sum / 441., x, y));
                    }
                }
            }
            sites.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert!(sites.len() >= 24);
            for (name, group) in [
                ("smooth", &sites[..12]),
                ("texture", &sites[sites.len() - 12..]),
            ] {
                let mut err = [0f64; 4];
                let mut n = 0;
                for &(_, x, y) in group {
                    let mut original = Vec::new();
                    for j in y - 5..=y + 5 {
                        for i in x - 5..=x + 5 {
                            if i.abs_diff(x).pow(2) + j.abs_diff(y).pow(2) <= 25 {
                                original.push((i, j, src[(i, j)]));
                                src[(i, j)] = image::Rgb([0; 3]);
                            }
                        }
                    }
                    for (mode, (patch, heal)) in [(false, false), (false, true), (true, true)]
                        .into_iter()
                        .enumerate()
                    {
                        let mut a = Advanced::default();
                        let mut spot = Spot {
                            patch,
                            heal,
                            to: Some(pack((vec2(x as f32, y as f32) + Vec2::splat(0.5)) / size)),
                            radius: 3,
                            ..Default::default()
                        };
                        spot.match_source(&src, false);
                        a.spots[0] = spot;
                        let patches = prepare_spots(&src, &a);
                        for &(i, j, pixel) in &original {
                            let mut c = [0.; 3];
                            retouch(
                                &patches,
                                &src,
                                [i as f32 + 0.5, j as f32 + 0.5],
                                &mut c,
                                [1.; 3],
                                1.,
                            );
                            for k in 0..3 {
                                let v = pixel[k] as f64 / 65535.;
                                err[mode] += (c[k] as f64 - v).abs();
                                if mode == 0 {
                                    err[3] += v;
                                    n += 1;
                                }
                            }
                        }
                    }
                    for (i, j, pixel) in original {
                        src[(i, j)] = pixel;
                    }
                }
                println!(
                    "{:?} {name} MAE clone heal patch damaged {:.6?}",
                    path.file_name().unwrap(),
                    err.map(|v| v / n as f64)
                );
                assert!(err.iter().all(|e| e.is_finite()));
            }
        }
    }
    #[test]
    fn repair_finds_clean_texture_beyond_repeating_marks() {
        let src = Linear::from_fn(160, 160, |x, y| {
            let dot = (x as i32 - 80).pow(2) + (y as i32 - 80).pow(2) < 16;
            let nearby = (x as i32 - 80).abs().max((y as i32 - 80).abs());
            image::Rgb(
                [if dot || (10..=36).contains(&nearby) {
                    500u16
                } else {
                    32000
                }; 3],
            )
        });
        for (patch, heal) in [(true, true), (false, true), (false, false)] {
            let mut spot = Spot {
                patch,
                heal,
                to: Some(pack(Vec2::splat(0.5))),
                radius: 38,
                ..Default::default()
            };
            spot.match_source(&src, false);
            let at = point(spot.from.unwrap()) * 160.;
            assert!((at - Vec2::splat(80.)).abs().max_elem() > 36.);
        }
    }
    #[test]
    fn many_repairs_roundtrip_and_render_in_order() {
        let src = Linear::from_fn(160, 160, |x, _| image::Rgb([x as u16 * 300; 3]));
        let mut a = Advanced::default();
        for i in 0..120 {
            a.spots[i] = Spot {
                to: Some(pack(vec2(
                    (i % 10) as f32 * 0.08 + 0.1,
                    (i / 10) as f32 * 0.07 + 0.1,
                ))),
                from: Some(pack(vec2(0.75, 0.5))),
                heal: false,
                radius: 14,
                ..Default::default()
            };
        }
        let undo = a.clone();
        a.spots.remove(6);
        assert_eq!(undo.spots.len(), 120);
        assert_eq!(a.spots.len(), 119);
        assert_eq!(a.spots[6], undo.spots[7]);
        let b: Advanced = serde_json::from_slice(&serde_json::to_vec(&a).unwrap()).unwrap();
        assert_eq!(a, b);
        assert!(valid(&b));
        assert_eq!(Compact::from(b.clone()).expand(), b);
        let patches = prepare_spots(&src, &b);
        for spot in b.spots.iter() {
            let mut c = [0.; 3];
            retouch(
                &patches,
                &src,
                (point(spot.to.unwrap()) * 160.).into(),
                &mut c,
                [1.; 3],
                1.,
            );
            assert!((c[0] - 0.547).abs() < 0.005);
        }
        let legacy: Advanced = serde_json::from_str(r#"{"spots":[{},{},{},{},{},{}]}"#).unwrap();
        assert_eq!(legacy, Advanced::default());
    }
    #[test]
    fn patch_matches_sky_and_keeps_source_after_serialization() {
        let src = Linear::from_fn(160, 100, |x, y| {
            image::Rgb(
                [if y >= 60 || (x == 80 && (35..54).contains(&y)) {
                    500u16
                } else {
                    32000
                }; 3],
            )
        });
        let mut a = Advanced::default();
        let s = &mut a.spots[0];
        s.patch = true;
        s.radius = 60;
        s.to = Some(pack(vec2(0.5, 0.35)));
        s.append(pack(vec2(0.5, 0.53)));
        s.match_source(&src, false);
        let first = s.from.unwrap();
        s.match_source(&src, true);
        assert_ne!(s.from.unwrap(), first);
        let b: Advanced = serde_json::from_slice(&serde_json::to_vec(&a).unwrap()).unwrap();
        assert_eq!(a, b);
        let patches = prepare_spots(&src, &b);
        let mut c = [0.; 3];
        retouch(&patches, &src, [80.5, 45.5], &mut c, [1.; 3], 1.);
        assert!((c[0] - 32000. / 65535.).abs() < 0.01);
        let mut roof = [0.; 3];
        retouch(&patches, &src, [80.5, 61.5], &mut roof, [1.; 3], 1.);
        assert_eq!(roof, [0.; 3]);
    }
    #[test]
    fn clone_heal_and_mask_math() {
        let src = Linear::from_fn(101, 101, |x, y| {
            Rgb([if x == 50 && y == 50 { 0 } else { 24000 }; 3])
        });
        let mut recipe = Recipe::default();
        let old = develop::render(&src, recipe.clone(), 101);
        for heal in [true, false] {
            recipe.advanced.spots[0] = Spot {
                to: Some(pack(vec2(0.5, 0.5))),
                from: Some(pack(vec2(0.2, 0.2))),
                radius: 60,
                heal,
                ..Default::default()
            };
            let processed = develop::render(&src, recipe.clone(), 101);
            assert_eq!(processed[(50, 50)], old[(20, 20)]);
            assert_eq!(processed[(0, 0)], old[(0, 0)]);
            assert_eq!(src[(50, 50)][0], 0);
        }
        assert_eq!(combine(0.5, 0.5, 1), 0.75);
        assert_eq!(combine(0.5, 0.5, 2), 0.25);
        assert_eq!(combine(0.5, 0.5, 3), 0.25);
        let legacy: Advanced = serde_json::from_str(r#"{"masks":[{},{}]}"#).unwrap();
        assert!(neutral(&legacy));
    }
    #[test]
    fn rgb_and_curve_identity() {
        for c in [
            [0., 0., 0.],
            [1., 1., 1.],
            [0.2, 0.5, 0.6],
            [0.88, 0.4, 0.45],
            [0.4, 0.4, 0.9],
        ] {
            let [h, s, l] = hsl(c);
            for (src, res) in c.into_iter().zip(rgb(h, s, l)) {
                assert!((src - res).abs() < 0.00001);
                assert!((src - curve(&[0; 9], src)).abs() < 0.00001);
            }
        }
    }
    #[test]
    fn spatial_masks_remain_anchored_and_strokes_are_bounded() {
        let p = Projection::new(Recipe::default(), [800, 600]);
        let q = Projection::new(
            Recipe {
                turns: 1,
                crop: [0.1, 0., 0.1, 0.],
                ..Default::default()
            },
            [800, 600],
        );
        let a = p.map(vec2(0.25, 0.7));
        let b = q.map(vec2(0.25, 0.25));
        assert!((a - b).length() < 0.0001);
        let mut mask = Mask {
            kind: Kind::Brush,
            ..Default::default()
        };
        for i in 0..=200 {
            mask.append_point(pack(vec2(i as f32 / 200., 0.7)), 0);
        }
        assert_eq!(mask.count as usize, brush::VERTICES);
        assert!(mask.weight(b, p.aspect(), [0.; 3]) > 0.99);
        for kind in [Kind::Linear, Kind::Radial] {
            let gradient = Mask {
                kind,
                points: [pack(a); brush::VERTICES],
                count: 2,
                ..Default::default()
            };
            let mut g = gradient;
            g.points[1] = pack(a + vec2(0.15, 0.));
            assert!(g.weight(b, p.aspect(), [0.; 3]) > 0.99);
            assert!(g.weight(b + vec2(0.2, 0.), p.aspect(), [0.; 3]) < 0.01);
        }
    }
    #[test]
    fn selective_color_and_brightness() {
        assert_eq!(nearest_color(355.), 0);
        assert_eq!(nearest_color(110.), 3);
        let mut m = Mask {
            kind: Kind::Color,
            center: 0,
            ..Default::default()
        };
        let weight = |m: &Mask, c| m.weight(Vec2::ZERO, Vec2::splat(1.), c);
        assert_eq!(weight(&m, [1., 0., 0.]), 1.);
        assert_eq!(weight(&m, [0., 1., 0.]), 0.);
        m.kind = Kind::Luminance;
        m.center = 50;
        assert_eq!(weight(&m, [0.5; 3]), 1.);
        assert_eq!(weight(&m, [0.; 3]), 0.);
    }
    #[test]
    fn combined_overlay_tracks_hidden_subtraction_and_solo() {
        let mut r = Recipe::default();
        let p = Vec2::splat(0.5);
        let mut root = Mask {
            kind: Kind::Brush,
            exposure: 100,
            ..Default::default()
        };
        root.begin(pack(p), false);
        r.advanced.masks = [
            root,
            Mask {
                operation: 2,
                flow: 60,
                ..root
            },
        ];
        let at = |r: &Recipe, solo| {
            overlay_weight(
                &overlay_group(&r.advanced, 1, solo),
                p,
                Vec2::splat(1.),
                [0.5; 3],
            )
        };
        assert!((at(&r, false) - 0.4).abs() < 0.0001);
        assert!((at(&r, true) - 0.6).abs() < 0.0001);
        let mut img = Linear::from_pixel(1, 1, Rgb([20000; 3]));
        apply(&mut img, r.clone(), 1., [0, 0, 1, 1], [1, 1], [1, 1]);
        let expected = 20000. * (1. + ((100_f32 / 220.).exp2() - 1.) * at(&r, false));
        assert!((img[(0, 0)][0] as f32 - expected).abs() < 1.1);
        r.advanced.masks[1].hidden = true;
        assert_eq!(at(&r, false), 1.);
        r.advanced.masks[0].hidden = true;
        assert_eq!(at(&r, false), 0.);
    }
    #[test]
    fn effects_and_masks_match_overlapping_tiles() {
        let mut r = Recipe {
            turns: 1,
            distortion: 22.,
            horizontal: -8.,
            angle: -2.,
            ..Default::default()
        };
        r.advanced.curves[0][4] = 25;
        r.advanced.effects = [70, -30, 42];
        r.advanced.finish = Finish {
            grain: 30,
            rough: 15,
            vignette: -40,
            amount: 50,
            width: 20,
            ..Default::default()
        };
        assert_eq!(halo(&r.advanced), 12);
        r.advanced.mixer[1] = [25, 60, 10];
        r.advanced.grade[1] = [185, 33];
        let mut m = Mask {
            kind: Kind::Radial,
            axis: 63,
            light: [22, -50, 20, 12, -5],
            exposure: 75,
            count: 2,
            ..Default::default()
        };
        m.points[0] = pack(vec2(0.3, 0.35));
        m.points[1] = pack(vec2(0.8, 0.5));
        r.advanced.masks[0] = m;
        assert!(valid(&r.advanced));
        let mut full = Linear::from_fn(81, 91, |x, y| {
            Rgb([(x * 511) as u16, (y * 640) as u16, ((x + y) * 333) as u16])
        });
        let mut tile = crop_imm(&full, 7, 10, 62, 81).to_image();
        apply(&mut full, r.clone(), 1., [0, 0, 81, 91], [91, 81], [81, 91]);
        apply(&mut tile, r, 1., [7, 10, 62, 81], [91, 81], [81, 91]);
        assert!(
            crop_imm(&tile, 12, 12, 38, 69).to_image()
                == crop_imm(&full, 19, 22, 38, 69).to_image()
        );
    }
}

impl Advanced {
    pub(crate) fn uses_depth(&self) -> bool {
        !self.depth.empty()
    }
    pub(crate) fn transfer(&mut self, src: &Self, p: [bool; 13]) {
        if p[4] {
            self.curves = src.curves;
            self.curve_inputs = src.curve_inputs;
            self.free_curves = src.free_curves.clone();
            self.regions = src.regions;
        }
        if p[5] {
            self.mixer = src.mixer;
            self.point_color = src.point_color;
            self.point_samples.clone_from(&src.point_samples);
        }
        if p[6] {
            self.grade = src.grade;
            self.global = src.global;
            self.lightness = src.lightness;
            self.balance = src.balance;
            self.blend_offset = src.blend_offset;
        }
        if p[7] {
            self.effects = src.effects;
            let old = self.finish;
            self.finish = Finish {
                hue: old.hue,
                width: old.width,
                amount: old.amount,
                ..src.finish
            };
        }
        if p[10] && !src.uses_depth() {
            self.groups = src.groups.clone();
            self.masks = src.masks;
            self.more = src.more.clone();
            self.depth = Default::default();
        }
        if p[11] {
            self.spots = src.spots.clone();
        }
        if p[12] {
            self.finish.hue = src.finish.hue;
            self.finish.width = src.finish.width;
            self.finish.amount = src.finish.amount;
        }
    }
}
