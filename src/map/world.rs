//! Natural Earth 1:110m. See prepare-map.py for source and projection.
use super::*;
type World = (Vec<Vec<[f64; 2]>>, Vec<(String, [f64; 2], u8)>);
fn data() -> &'static World {
    static DATA: std::sync::OnceLock<World> = std::sync::OnceLock::new();
    DATA.get_or_init(|| serde_json::from_str(include_str!("world.json")).expect("embedded map"))
}
const LAND: Color32 = Color32::from_rgb(60, 95, 88);
const SEA: Color32 = Color32::from_rgb(25, 41, 49);
pub(super) fn render((z, x, y): Tile) -> egui::ColorImage {
    let scale = (1u32 << z) as f64 * 256.;
    let mut rows = vec![Vec::<f64>::new(); 256];
    for ring in &data().0 {
        for edge in ring.windows(2) {
            let [ax, ay] = edge[0];
            let [bx, by] = edge[1];
            let a = ay * scale - y as f64 * 256. - 0.5;
            let b = by * scale - y as f64 * 256. - 0.5;
            let start = a.min(b).ceil().clamp(0., 256.) as usize;
            let end = a.max(b).ceil().clamp(0., 256.) as usize;
            for (j, hits) in rows[start..end].iter_mut().enumerate() {
                hits.push(
                    (ax + (bx - ax) * (((j + start) as f64 - a) / (b - a))) * scale
                        - x as f64 * 256.,
                );
            }
        }
    }
    let mut pixels = vec![SEA; 256 * 256];
    for (row, hits) in pixels
        .as_chunks_mut::<256>()
        .0
        .iter_mut()
        .zip(rows.iter_mut())
    {
        hits.sort_unstable_by(f64::total_cmp);
        for span in hits.as_chunks::<2>().0 {
            let start = span[0].round().clamp(0., 256.) as usize;
            let end = span[1].round().clamp(0., 256.) as usize;
            row[start..end].fill(LAND);
            if z >= 3 && span[0] >= 0. && start < end {
                row[start] = Color32::from_rgb(86, 125, 114);
            }
        }
    }
    egui::ColorImage {
        size: [256, 256],
        pixels,
    }
}
pub(super) fn labels(p: &egui::Painter, r: egui::Rect, center: [f64; 2], z: u8) {
    let scale = (1u32 << z) as f64 * 256.;
    let mut used = Vec::<egui::Rect>::new();
    for (name, [x, y], rank) in &data().1 {
        if *rank > z + 1 {
            break;
        }
        let pt = r.center()
            + Vec2::new(
                (((x - center[0] + 0.5).rem_euclid(1.) - 0.5) * scale) as f32,
                ((y - center[1]) * scale) as f32,
            );
        if !r.contains(pt) {
            continue;
        }
        let galley = p.layout_no_wrap(
            name.clone(),
            egui::FontId::proportional(11.),
            Color32::WHITE,
        );
        let bounds = egui::Rect::from_min_size(pt + Vec2::new(4., -7.), galley.size()).expand(2.);
        if used.iter().any(|b| b.intersects(bounds)) || !r.contains_rect(bounds) {
            continue;
        }
        used.push(bounds.expand(5.));
        p.circle_filled(pt, 1.8, Color32::WHITE);
        p.rect_filled(bounds, 2., Color32::from_black_alpha(95));
        p.galley(bounds.min + Vec2::splat(2.), galley, Color32::WHITE);
    }
}
#[test]
fn world_contains_land_water_and_cities() {
    let img = render((0, 0, 0));
    for (lat, lon, expected) in [(0., -30., SEA), (15., 15., LAND)] {
        let [x, y] = project(lat, lon).map(|p| (p * 256.) as usize);
        assert_eq!(img.pixels[y * 256 + x], expected);
    }
    assert!(data().1.len() > 100);
}
