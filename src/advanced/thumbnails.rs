//! Coverage previews are requested only for the visible mask list rows.
//! Small source proxies keep connected and guided fields out of full-resolution work.
use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Strip {
    pub requested: Vec<u64>,
    pub images: BTreeMap<u64, egui::TextureHandle>,
    last: Option<Box<(Recipe, [u32; 2], usize)>>,
}
impl Strip {
    pub fn refresh(
        &mut self,
        ctx: &egui::Context,
        r: &Recipe,
        source: [u32; 2],
        original: Option<&Linear>,
    ) {
        let addr = original.map_or(0, |v| v.as_ptr() as usize);
        let same = self
            .last
            .as_deref()
            .is_some_and(|(recipe, dims, id)| recipe == r && *dims == source && *id == addr);
        if same
            && self.images.len() == self.requested.len()
            && self.requested.iter().all(|id| self.images.contains_key(id))
        {
            return;
        }
        // Avoid regenerating previews over every intermediate pointer sample.
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let prior = self.last.as_deref().and_then(|(old, dims, id)| {
            (*dims == source && *id == addr && same_geometry(old, r)).then_some(old)
        });
        let mut projection = None;
        let mut proxy = None;
        let mut changed = false;
        self.images.retain(|id, _| self.requested.contains(id));
        for &id in &self.requested {
            if same && self.images.contains_key(&id) {
                continue;
            }
            let Some((slot, (_, mask))) = r
                .advanced
                .layer_refs()
                .enumerate()
                .find(|(_, row)| row.0 == id)
            else {
                continue;
            };
            let group = overlay_group(&r.advanced, slot, mask.operation != 0);
            // The thumbnail shows coverage, not the adjusted result. An edit to
            // another layer or a tone slider must not re-rasterize this group.
            if self.images.contains_key(&id)
                && prior.is_some_and(|old| {
                    let Some((old_slot, (_, previous))) = old
                        .advanced
                        .layer_refs()
                        .enumerate()
                        .find(|(_, row)| row.0 == id)
                    else {
                        return false;
                    };
                    let before = overlay_group(&old.advanced, old_slot, previous.operation != 0);
                    before.len() == group.len()
                        && before.iter().zip(&group).all(|(a, b)| same_coverage(a, b))
                        && (!group.iter().any(|m| m.kind == Kind::Depth)
                            || old.advanced.depth == r.advanced.depth)
                })
            {
                continue;
            }
            let projection = projection.get_or_insert_with(|| Projection::borrowed(r, source));
            let proxy = proxy.get_or_insert_with(|| {
                original.map(|src| {
                    let scale = 64. / src.width().max(src.height()) as f32;
                    let w = (src.width() as f32 * scale).round().max(1.) as u32;
                    let h = (src.height() as f32 * scale).round().max(1.) as u32;
                    Linear::from_fn(w, h, |x, y| {
                        src[(x * src.width() / w, y * src.height() / h)]
                    })
                })
            });
            let image = preview(&group, projection, proxy.as_ref(), &r.advanced.depth);
            changed = true;
            let options = egui::TextureOptions::LINEAR;
            if let Some(texture) = self.images.get_mut(&id) {
                texture.set(image, options);
            } else {
                self.images
                    .insert(id, ctx.load_texture("mask thumbnail", image, options));
            }
        }
        if !same {
            if let Some(last) = &mut self.last {
                **last = (r.clone(), source, addr);
            } else {
                self.last = Some(Box::new((r.clone(), source, addr)));
            }
        }
        if changed {
            ctx.request_repaint();
        }
    }
}

fn preview(
    group: &[&Mask],
    projection: &Projection,
    proxy: Option<&Linear>,
    depth: &depth::Map,
) -> egui::ColorImage {
    let fields: Vec<_> = group.iter().map(|m| selection::prepare(m, proxy)).collect();
    let mut image = egui::ColorImage::new([36, 24], C::BLACK);
    for (i, pixel) in image.pixels.iter_mut().enumerate() {
        let uv = vec2(((i % 36) as f32 + 0.5) / 36., ((i / 36) as f32 + 0.5) / 24.);
        let p = projection.map(uv);
        let c = proxy.map(|src| source_color(src, p)).unwrap_or_default();
        let coverage = group
            .iter()
            .zip(&fields)
            .enumerate()
            .fold(0., |w, (index, (m, field))| {
                let amount = if m.kind == Kind::Depth {
                    let d = depth.sample(p).abs_diff(m.center) as f32 / m.range.max(1) as f32;
                    let weight = smooth((1. - d) / (m.feather as f32 * 0.01).max(0.001));
                    if m.invert { 1. - weight } else { weight }
                } else {
                    selection::weight(m, field.as_ref(), p, projection.aspect(), c)
                };
                let next = amount * m.flow as f32 * 0.01;
                if index == 0 {
                    next
                } else {
                    combine(w, next, m.operation)
                }
            });
        *pixel = C::from_gray((coverage * 255.).round() as u8);
    }
    image
}
#[test]
fn miniature_preserves_subtraction() {
    let mut m = Mask {
        kind: Kind::Linear,
        feather: 0,
        count: 2,
        ..Default::default()
    };
    m.set_anchor(0, vec2(-0.2, 0.5));
    m.set_anchor(1, vec2(1.2, 0.5));
    let cut = Mask { operation: 2, ..m };
    let projection = Projection::new(Recipe::default(), [900, 600]);
    let a = preview(&[&m], &projection, None, &Default::default());
    let b = preview(&[&m, &cut], &projection, None, &Default::default());
    assert_eq!(a.pixels[0], C::WHITE);
    assert_eq!(a.pixels[35], C::BLACK);
    assert_eq!(b.pixels[0], C::BLACK);
}

#[test]
fn refresh_only_uploads_changed_coverage_and_its_parent() {
    let ctx = egui::Context::default();
    let mut strip = Strip::default();
    strip.requested = vec![7, 8, 9];
    let mut r = Recipe::default();
    let mut m = Mask {
        kind: Kind::Linear,
        count: 2,
        ..Default::default()
    };
    m.set_anchor(0, vec2(0., 0.5));
    m.set_anchor(1, vec2(1., 0.5));
    let mut layers = vec![(7, m), (8, Mask { operation: 2, ..m }), (9, m)];
    r.advanced.replace_layers(layers.clone());
    let mut uploads = |r: &Recipe| {
        let out = ctx.run(Default::default(), |ctx| {
            strip.refresh(ctx, r, [1600, 1200], None)
        });
        out.textures_delta
            .set
            .iter()
            .filter(|(id, _)| strip.images.values().any(|t| t.id() == *id))
            .count()
    };
    assert_eq!(uploads(&r), 3);
    assert_eq!(uploads(&r), 0);
    layers[0].1.exposure = 25;
    r.advanced.replace_layers(layers.clone());
    r.exposure = 0.25;
    assert_eq!(uploads(&r), 0);
    layers[1].1.invert = true;
    r.advanced.replace_layers(layers.clone());
    assert_eq!(uploads(&r), 2);
    layers[2].1.feather = 42;
    r.advanced.replace_layers(layers);
    assert_eq!(uploads(&r), 1);
    r.turns = 1;
    assert_eq!(uploads(&r), 3);
}
