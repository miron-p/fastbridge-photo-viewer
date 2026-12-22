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
