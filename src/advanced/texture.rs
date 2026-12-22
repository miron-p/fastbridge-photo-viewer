//! Contrast measured over a small neighbourhood of the bounded selection grid.
//! All scratch space belongs to the current guided selection.
use super::*;

pub(super) fn contrast(
    colors: &[[f32; 3]],
    width: usize,
    cancel: &impl Fn() -> bool,
) -> Option<Vec<f32>> {
    let n = colors.len();
    let height = n / width;
    let mut result = vec![0.; n];
    let mut rows = vec![0.; n];
    let mut line = vec![0.; width + 1];
    // Average adjacent differences instead of intensity variance. A single
    // boundary then contributes less than many edges on the same surface.
    for y in 0..height {
        if y % 32 == 0 && cancel() {
            return None;
        }
        for x in 0..width {
            let i = y * width + x;
            let right = if x + 1 < width { i + 1 } else { i };
            let below = if y + 1 < height { i + width } else { i };
            let value =
                (distance(colors[i], colors[right]) + distance(colors[i], colors[below])) * 0.5;
            line[x + 1] = line[x] + value;
        }
        for x in 0..width {
            let a = x.saturating_sub(2);
            let b = (x + 3).min(width);
            rows[y * width + x] = (line[b] - line[a]) / (b - a) as f32;
        }
    }
    for y in 0..height {
        let a = y.saturating_sub(2);
        let b = (y + 3).min(height);
        for x in 0..width {
            let average = (a..b).map(|k| rows[k * width + x]).sum::<f32>() / (b - a) as f32;
            result[y * width + x] = average / (average + 0.025);
        }
    }
    Some(result)
}

pub(super) fn edge(raw: f32, a: f32, b: f32) -> f32 {
    // Keep an isolated boundary strong while discounting repeating detail.
    raw * (1. - a.min(b)).powi(2) + (a - b).abs() * 0.7
}

// Only the photographed colours and detail under explicit user marks inform
// this comparison. The box is a limit, not a sample of background colour.
pub(super) fn preference(
    m: &Mask,
    f: &Field,
    colors: &[[f32; 3]],
    contrast: &[f32],
    seeds: &[u8],
    cancel: &impl Fn() -> bool,
) -> Option<Vec<i8>> {
    let mut examples = [Vec::new(), Vec::new()];
    let mut side = 1;
    for i in 2..m.count as usize {
        if m.starts[i] != 0 {
            side = usize::from(m.starts[i] > 0);
        }
        let index = f.index(point(m.points[i]));
        if seeds[index] as usize == side + 1 {
            examples[side].push(index);
        }
    }
    let mut preference = vec![0; colors.len()];
    if examples.iter().any(Vec::is_empty) {
        return Some(preference);
    }
    for (i, bias) in preference.iter_mut().enumerate() {
        if i % 4096 == 0 && cancel() {
            return None;
        }
        if seeds[i] != 0 {
            continue;
        }
        let nearest = |indices: &[usize]| {
            indices
                .iter()
                .map(|&k| distance(colors[i], colors[k]) + 0.32 * (contrast[i] - contrast[k]).abs())
                .fold(f32::INFINITY, f32::min)
        };
        let fg = nearest(&examples[1]);
        let bg = nearest(&examples[0]);
        *bias = ((bg - fg) * 14. / (fg + bg + 0.04)).round() as i8;
    }
    Some(preference)
}

#[test]
fn contrast_is_bounded_and_cancellable() {
    for (w, h) in [(1, 1), (3, 1), (1, 7), (100, 70)] {
        let flat = vec![[0.33; 3]; w * h];
        assert!(
            contrast(&flat, w, &|| false)
                .unwrap()
                .iter()
                .all(|&x| x == 0.)
        );
        assert!(contrast(&flat, w, &|| true).is_none());
    }
}

#[test]
fn legacy_masks_keep_original_edges() {
    let old: Options = serde_json::from_str(r#"{"smooth":1}"#).unwrap();
    assert!(!old.texture);
    assert!(!serde_json::to_string(&old).unwrap().contains("texture"));
    let mut m = Mask {
        kind: Kind::Foreground,
        count: 2,
        locked: true,
        ..Default::default()
    };
    m.points[1] = [65535; 2];
    m.select.texture = true;
    let restored: Mask = serde_json::from_slice(&serde_json::to_vec(&m).unwrap()).unwrap();
    assert_eq!(m, restored);
}
#[test]
fn striped_panel_reopens_and_renders_in_tiles() {
    // A repeating panel whose internal edges are stronger than its silhouette.
    let inside = |x: u32, y: u32| (27..117).contains(&x) && (21..75).contains(&y);
    let src = Linear::from_fn(144, 96, |x, y| {
        let v = if inside(x, y) {
            if x % 4 < 2 { 7000 } else { 33000 }
        } else {
            18000
        };
        image::Rgb([v; 3])
    });
    let mut m = Mask {
        kind: Kind::Foreground,
        count: 2,
        locked: true,
        exposure: 70,
        radius: 2,
        ..Default::default()
    };
    m.points[0] = pack(vec2(0.06, 0.07));
    m.points[1] = pack(vec2(0.94, 0.92));
    assert!(m.begin(pack(vec2(0.46, 0.49)), false));
    m.append_point(pack(vec2(0.54, 0.52)), 0);
    assert!(m.begin(pack(vec2(0.42, 0.13)), true));
    let correct = |m: &Mask| {
        let field = prepare(m, Some(&src)).unwrap();
        src.enumerate_pixels()
            .filter(|(x, y, _)| {
                let p = vec2((*x as f32 + 0.5) / 144., (*y as f32 + 0.5) / 96.);
                inside(*x, *y) == (field.sample(p) >= 0.5)
            })
            .count()
    };
    let original = correct(&m);
    m.select.texture = true;
    let textured = correct(&m);
    assert!(
        textured > original && textured * 10 > src.len() / 3 * 9,
        "plain={original} textured={textured}"
    );
    let mut r = Recipe::default();
    r.advanced.masks[0] = m;
    let saved: Recipe = serde_json::from_slice(&serde_json::to_vec(&r).unwrap()).unwrap();
    let full = develop::render(&src, r, u32::MAX);
    let tile = develop::native_tile(&src, saved, [11, 12, 120, 70]);
    assert!(tile == image::imageops::crop_imm(&full, 11, 12, 120, 70).to_image());
    let plain = develop::render(&src, Recipe::default(), u32::MAX);
    assert!(full[(69, 48)][0] > plain[(69, 48)][0]);
    assert_eq!(full[(59, 12)], plain[(59, 12)]);
}
