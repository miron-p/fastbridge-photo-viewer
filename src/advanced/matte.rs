use super::*;

// Keep all tool parameters by default. Local corrections are applied after
// coverage has been evaluated and do not change the selected pixels.
pub(super) fn same_coverage(a: &Mask, b: &Mask) -> bool {
    *a == Mask {
        name: a.name,
        light: a.light,
        local: a.local,
        exposure: a.exposure,
        saturation: a.saturation,
        ..*b
    }
}

pub(super) fn same_geometry(a: &Recipe, b: &Recipe) -> bool {
    a.angle == b.angle
        && a.crop == b.crop
        && a.turns == b.turns
        && a.horizontal == b.horizontal
        && a.vertical == b.vertical
        && a.distortion == b.distortion
        && a.ca_red == b.ca_red
        && a.ca_blue == b.ca_blue
        && a.vignette == b.vignette
}

pub(super) fn unmasked(r: &Recipe) -> Recipe {
    let mut sample = r.clone();
    sample.advanced.groups = None;
    sample.advanced.masks = Default::default();
    sample.advanced.more = Default::default();
    sample
}

// Called only after a recipe change, never on a stationary frame. An unlocked
// colour selection also depends on the adjusted sample below all local edits.
pub(super) fn reusable(
    old: &Recipe,
    current: &Recipe,
    view: &MatteView,
    group: &[&Mask],
    needs_base: bool,
) -> bool {
    if !same_geometry(old, current) || old.advanced.depth != current.advanced.depth {
        return false;
    }
    let previous = overlay_group(&old.advanced, view.slot, view.solo);
    previous.len() == group.len()
        && previous.iter().zip(group).all(|(a, b)| same_coverage(a, b))
        && (!needs_base || unmasked(old) == unmasked(current))
}

// Live brush textures are small. Split only the refined overlay into
// disjoint rows, keeping integer histograms local until all pixels are ready.
pub(super) fn raster(
    pixels: &mut [C],
    width: usize,
    sample: impl Fn(usize, usize, &mut [u32; 32]) -> C + Sync,
) -> [u32; 32] {
    let bands = if pixels.len() < 65_536 {
        1
    } else {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4)
    };
    raster_bands(pixels, width, bands, sample)
}

fn raster_bands(
    pixels: &mut [C],
    width: usize,
    bands: usize,
    sample: impl Fn(usize, usize, &mut [u32; 32]) -> C + Sync,
) -> [u32; 32] {
    let rows = (pixels.len() / width).div_ceil(bands);
    let fill = |index: usize, band: &mut [C], bins: &mut [u32; 32]| {
        for (dy, row) in band.chunks_exact_mut(width).enumerate() {
            for (x, pixel) in row.iter_mut().enumerate() {
                *pixel = sample(x, index * rows + dy, bins);
            }
        }
    };
    let mut total = [0; 32];
    if bands == 1 {
        fill(0, pixels, &mut total);
        return total;
    }
    let mut partial = [[0; 32]; 4];
    std::thread::scope(|scope| {
        let mut jobs = pixels
            .chunks_mut(rows * width)
            .zip(&mut partial)
            .enumerate();
        let (_, (first, bins)) = jobs.next().unwrap();
        let fill = &fill;
        for (index, (band, bins)) in jobs {
            scope.spawn(move || fill(index, band, bins));
        }
        fill(0, first, bins);
    });
    for bins in partial {
        for (sum, n) in total.iter_mut().zip(bins) {
            *sum += n;
        }
    }
    total
}

#[test]
fn bands_preserve_overlay_and_histogram_across_odd_boundaries() {
    let sample = |x: usize, y: usize, bins: &mut [u32; 32]| {
        bins[(x + y) % 32] += ((x * y) % 101) as u32;
        C::from_rgb(x as u8, y as u8, (x ^ y) as u8)
    };
    for (width, height) in [(511, 341), (339, 511), (512, 512), (3, 2)] {
        let mut expected = vec![C::TRANSPARENT; width * height];
        let reference = raster_bands(&mut expected, width, 1, sample);
        for n in 2..=4 {
            let mut actual = vec![C::TRANSPARENT; width * height];
            assert_eq!(raster_bands(&mut actual, width, n, sample), reference);
            assert_eq!(actual, expected);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coverage_uploads_follow_shape_not_slider_edits() {
        let ctx = egui::Context::default();
        let mut r = Recipe::default();
        let mut controls = Controls {
            drawing: true,
            section: 4,
            mask_id: 1,
            ..Default::default()
        };
        for (i, m) in r.advanced.masks.iter_mut().enumerate() {
            m.kind = if i == 0 { Kind::Linear } else { Kind::Radial };
            m.count = 2;
            m.operation = if i == 0 { 0 } else { 2 };
            m.set_anchor(0, vec2(0.3, 0.25));
            m.set_anchor(1, vec2(0.6, 0.7));
        }
        let frame = |r: &mut Recipe, c: &mut Controls| {
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(96., 64.), egui::Sense::click_and_drag());
                    canvas(ui, &response, rect, r, c, [600, 400], None);
                });
            });
            let id = c.matte.as_ref().unwrap().1.id();
            (
                id,
                output
                    .textures_delta
                    .set
                    .iter()
                    .filter(|(k, _)| *k == id)
                    .count(),
            )
        };
        let (id, uploads) = frame(&mut r, &mut controls);
        assert_eq!(uploads, 1);
        for i in 1..=64 {
            r.advanced.masks[0].exposure = i;
            r.advanced.masks[0].light[0] = i as i8;
            assert_eq!(frame(&mut r, &mut controls), (id, 0));
        }
        r.advanced.masks[1].feather = 17;
        assert_eq!(frame(&mut r, &mut controls), (id, 1));
        r.horizontal = 15.;
        assert_eq!(frame(&mut r, &mut controls), (id, 1));
        controls.overlay = 1;
        assert_eq!(frame(&mut r, &mut controls), (id, 1));
        assert_eq!(frame(&mut r, &mut controls), (id, 0));
        controls.stop();
        assert!(controls.matte.is_none() && controls.mask_base.is_none());
    }
    #[test]
    fn adjusted_colour_rejects_changed_sampling_base() {
        let mut r = Recipe::default();
        r.advanced.masks[0].kind = Kind::Color;
        let view = MatteView {
            map: false,
            image: Rect::NOTHING,
            area: Rect::NOTHING,
            source: 1,
            dimensions: [42, 42],
            slot: 0,
            solo: false,
            blue: false,
            histogram: false,
            clip: false,
            edges: false,
            live: false,
        };
        let mut changed = r.clone();
        changed.advanced.masks[0].exposure = 30;
        let hit = |c: &Recipe| reusable(&r, c, &view, &overlay_group(&c.advanced, 0, false), true);
        assert!(hit(&changed));
        changed.temperature = 30.;
        assert!(!hit(&changed));
    }
}

#[test]
fn overlay_reuse_matches_rendered_masks_and_respects_group_boundaries() {
    let paint = |r: &Recipe| {
        let mut img = Linear::from_pixel(41, 41, image::Rgb([20000; 3]));
        apply(&mut img, r.clone(), 1., [0, 0, 41, 41], [41, 41], [41, 41]);
        img
    };
    let mut m = Mask {
        kind: Kind::Brush,
        radius: 14,
        ..Default::default()
    };
    m.begin(pack(Vec2::splat(0.5)), false);
    let mut plain = Recipe::default();
    let mut drawn = plain.clone();
    drawn.advanced.masks[0] = m;
    assert!(overlay_only(&plain, &drawn));
    assert_eq!(paint(&plain), paint(&drawn));
    plain.exposure = 0.1;
    assert!(!overlay_only(&plain, &drawn));
    let root = Mask { exposure: 100, ..m };
    let mut edited = drawn.clone();
    edited.advanced.replace_layers(vec![(1, root), (2, m)]);
    assert!(!overlay_only(&drawn, &edited));
    assert_ne!(paint(&drawn), paint(&edited));
    let mut next = edited.clone();
    next.advanced
        .mask_mut(1)
        .append_point(pack(Vec2::splat(0.9)), 55);
    assert!(overlay_only(&edited, &next));
    assert_eq!(paint(&edited), paint(&next));
    next.advanced.mask_mut(1).operation = 2;
    assert!(!overlay_only(&edited, &next));
    assert_ne!(paint(&edited), paint(&next));
    let mut moved = next.clone();
    moved.advanced.mask_mut(1).points[0] = pack(Vec2::splat(0.8));
    assert!(!overlay_only(&next, &moved));
    assert_ne!(paint(&next), paint(&moved));
    moved.advanced.mask_mut(1).hidden = true;
    assert!(overlay_only(&edited, &moved));
    assert_eq!(paint(&edited), paint(&moved));
    moved.advanced.mask_mut(0).local.linear = true;
    assert!(!overlay_only(&edited, &moved));
    let mut changed = edited.clone();
    changed.advanced.effects[0] = 7;
    assert!(!overlay_only(&edited, &changed));
}
