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
        let projection = Projection::new(r.clone(), source);
        let proxy = original.map(|src| {
            let scale = 64. / src.width().max(src.height()) as f32;
            let w = (src.width() as f32 * scale).round().max(1.) as u32;
            let h = (src.height() as f32 * scale).round().max(1.) as u32;
            Linear::from_fn(w, h, |x, y| {
                src[(x * src.width() / w, y * src.height() / h)]
            })
        });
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
            let image = preview(&group, &projection, proxy.as_ref(), &r.advanced.depth);
            let options = egui::TextureOptions::LINEAR;
            if let Some(texture) = self.images.get_mut(&id) {
                texture.set(image, options);
            } else {
                self.images
                    .insert(id, ctx.load_texture("mask thumbnail", image, options));
            }
        }
        self.last = Some(Box::new((r.clone(), source, addr)));
        ctx.request_repaint();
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
