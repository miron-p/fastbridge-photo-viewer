//! Sparse user marks and a deterministic seeded watershed.
use super::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

pub(in crate::advanced) fn panel(ui: &mut Ui, m: &mut Mask, s: &mut Controls) {
    ui.toggle_value(&mut s.drawing, "Draw on photo");
    match m.kind {
        Kind::Foreground => {
            if m.count < 2 {
                s.guide = 0;
            }
            ui.horizontal_wrapped(|ui| {
                for (i, name) in ["Box", "Keep", "Remove"].iter().enumerate() {
                    if ui
                        .add_enabled(
                            i == 0 || m.count >= 2,
                            egui::SelectableLabel::new(s.guide == i, *name),
                        )
                        .clicked()
                    {
                        s.guide = i;
                        s.drawing = true;
                        s.overlay_hidden = false;
                        s.hide_guides = false;
                    }
                }
                ui.checkbox(&mut s.hide_guides, "Hide guides");
            });
            if s.guide == 0 {
                ui.small("Drag a loose box. Drag a corner to resize. Redrawing keeps your marks.");
            } else {
                ui.small("Green keeps pixels. Orange removes them. Hold Alt / Option to remove.");
            }
            ui.checkbox(&mut m.select.texture, "Textured surface")
                .on_hover_text(
                    "Follow repeating detail. Mark both Keep and Remove to guide colour matching.",
                );
            slider(ui, "Mark size", &mut m.radius, 1..=15, 2);
            if m.count > 2 {
                ui.horizontal_wrapped(|ui| {
                    ui.small(format!(
                        "{} / {} marks",
                        m.strokes() - 1,
                        brush::CAPACITY - 1
                    ));
                    if ui.button("Undo mark").clicked() {
                        m.undo_stroke();
                        m.count = m.count.max(2);
                    }
                    if ui.button("Clear marks").clicked() {
                        m.count = 2;
                        m.starts.fill(0);
                        m.points[2..].fill([0; 2]);
                    }
                });
                if m.strokes() >= brush::CAPACITY {
                    ui.small("Mark limit reached. Undo a mark or add a mask component.");
                }
            }
        }
        Kind::Sky => {
            ui.small("Click open sky. If the selection crosses a reflection, lower tolerance or subtract a brush.");
            if ui.button("Seed from top").clicked() {
                m.count = 1;
                m.points[0] = pack(vec2(0.5, 0.015));
                s.drawing = true;
            }
        }
        _ => {
            ui.small("Trace the outline. Nearby contrast attracts the path. Release to close.");
        }
    }
    slider(ui, "Tolerance", &mut m.range, 1..=100, 25);
    ui.checkbox(&mut s.loupe, "Contact loupe");
}
fn corners(m: &Mask) -> [Vec2; 4] {
    let a = point(m.points[0]);
    let b = point(m.points[1]);
    [a, vec2(b.x, a.y), b, vec2(a.x, b.y)]
}
fn screen(projection: &Projection, image: Rect, p: Vec2) -> Option<egui::Pos2> {
    projection.unmap(p).map(|uv| image.min + image.size() * uv)
}

pub(in crate::advanced) fn box_drag(
    m: &mut Mask,
    s: &mut Controls,
    projection: &Projection,
    image: Rect,
    start: egui::Pos2,
    end: egui::Pos2,
    touch: bool,
) {
    // Defer changes until movement so a tap cannot collapse an existing box.
    if s.guide_origin.is_none() {
        let mut origin = projection.map((image.clamp(start) - image.min) / image.size());
        if m.count >= 2 && !s.hide_guides && s.overlay_mode() != 2 {
            let pts = corners(m);
            let mut best = if touch { 22. } else { 10. };
            for (i, p) in pts.iter().enumerate() {
                if let Some(at) = screen(projection, image, *p) {
                    let dist = at.distance(start);
                    if dist < best {
                        best = dist;
                        origin = pts[(i + 2) % 4];
                    }
                }
            }
        }
        s.guide_origin = Some(origin);
    }
    let a = s.guide_origin.unwrap();
    let b = projection.map((image.clamp(end) - image.min) / image.size());
    if start.distance(end) < 2. || (a - b).abs().min_elem() < 0.0001 {
        return;
    }
    m.points[0] = pack(a);
    m.points[1] = pack(b);
    m.count = m.count.max(2);
}

pub(in crate::advanced) fn paint(
    painter: &egui::Painter,
    m: &Mask,
    s: &Controls,
    projection: &Projection,
    image: Rect,
    hover: Option<egui::Pos2>,
    alt: bool,
) {
    if m.count < 2 {
        return;
    }
    let project = |p| screen(projection, image, p);
    let colour = |remove| {
        if remove {
            C::from_rgb(255, 157, 72)
        } else {
            C::from_rgb(96, 248, 179)
        }
    };
    if !s.hide_guides && s.overlay_mode() != 2 {
        let pts = corners(m).map(project);
        for i in 0..4 {
            if let (Some(a), Some(b)) = (pts[i], pts[(i + 1) % 4]) {
                painter.line_segment([a, b], (3., C::from_black_alpha(145)));
                painter.line_segment([a, b], (1., C::WHITE));
            }
        }
        if s.guide == 0 {
            for at in pts.into_iter().flatten() {
                let r = if hover.is_some_and(|p| at.distance(p) < 10.) {
                    6.
                } else {
                    4.
                };
                painter.circle(at, r, C::WHITE, (1., C::BLACK));
            }
        }
        let mut last = None;
        let mut remove = false;
        for i in 2..m.count as usize {
            let next = project(point(m.points[i]));
            if m.starts[i] != 0 {
                remove = m.starts[i] < 0;
                last = None;
            }
            if let Some(p) = next {
                if let Some(a) = last {
                    painter.line_segment([a, p], (4., C::from_black_alpha(175)));
                    painter.line_segment([a, p], (2., colour(remove)));
                }
            }
            last = next;
        }
        // Paint the signs over the paths, including any later crossing strokes.
        for i in 2..m.count as usize {
            if m.starts[i] != 0
                && let Some(p) = project(point(m.points[i]))
            {
                let ink = colour(m.starts[i] < 0);
                painter.circle(p, 7., C::BLACK, (1.5, ink));
                painter.line_segment([p - Vec2::X * 3.5, p + Vec2::X * 3.5], (1.7, ink));
                if m.starts[i] > 0 {
                    painter.line_segment([p - Vec2::Y * 3.5, p + Vec2::Y * 3.5], (1.7, ink));
                }
            }
        }
    }
    if s.guide != 0
        && let Some(p) = hover
    {
        let remove = if s.painting {
            m.starts[..m.count as usize]
                .iter()
                .rev()
                .find(|&&x| x != 0)
                .is_some_and(|&x| x < 0)
        } else {
            s.guide == 2 || alt
        };
        let radius =
            m.radius as f32 * 0.01 * projection.size.min_elem() * projection.zoom * image.width()
                / (projection.oriented.x * projection.extent.x);
        painter.circle_stroke(p, radius, (3., C::BLACK));
        painter.circle_stroke(p, radius, (1.5, colour(remove)));
        painter.text(
            p,
            egui::Align2::CENTER_CENTER,
            if remove { "-" } else { "+" },
            egui::FontId::proportional(17.),
            colour(remove),
        );
    }
}
fn snap(src: &Linear, p: Vec2, range: u8) -> Vec2 {
    let d = vec2(1. / src.width() as f32, 1. / src.height() as f32);
    let mut best = (0., p);
    for y in -5..=5 {
        for x in -5..=5 {
            let offset = vec2(x as f32, y as f32);
            let q = p + offset * d;
            let score = (distance(
                source_color(src, q - Vec2::X * d),
                source_color(src, q + Vec2::X * d),
            ) + distance(
                source_color(src, q - Vec2::Y * d),
                source_color(src, q + Vec2::Y * d),
            )) * (range as f32 / 25.)
                - offset.length() * 0.02;
            if score > best.0 {
                best = (score, q);
            }
        }
    }
    best.1
}
pub(in crate::advanced) fn draw(
    m: &mut Mask,
    s: &mut Controls,
    src: &Linear,
    start: Vec2,
    at: [u16; 2],
    fresh: bool,
    click: bool,
    erase: bool,
) {
    match m.kind {
        Kind::Sky => {
            if click {
                m.count = 1;
                m.points[0] = at;
            }
        }
        Kind::Lasso => {
            if fresh {
                m.count = 0;
                m.starts.fill(0);
                m.append_point(pack(snap(src, point(pack(start)), m.range)), 0);
            }
            m.append_point(pack(snap(src, point(at), m.range)), 0);
        }
        _ => {
            if fresh || click && !s.painting {
                s.painting = m.begin(pack(start), s.guide == 2 || erase);
            }
            if s.painting {
                m.append_point(at, 0);
            }
        }
    }
}
fn polygon(f: &mut Field, m: &Mask) {
    let n = m.count as usize;
    if n < 3 {
        return;
    }
    let mut hits = Vec::new();
    for y in 0..f.height {
        let v = (y as f32 + 0.5) / f.height as f32;
        hits.clear();
        for i in 0..n {
            let a = point(m.points[i]);
            let b = point(m.points[(i + 1) % n]);
            if (a.y > v) != (b.y > v) {
                hits.push(a.x + (b.x - a.x) * (v - a.y) / (b.y - a.y));
            }
        }
        hits.sort_by(f32::total_cmp);
        for pair in hits.chunks_exact(2) {
            let left = (pair[0] * f.width as f32).round() as usize;
            let right = (pair[1] * f.width as f32).round() as usize;
            f.data[y * f.width + left..y * f.width + right].fill(255);
        }
    }
}
fn marks(f: &Field, m: &Mask) -> Vec<u8> {
    let mut labels = vec![0; f.data.len()];
    let (a, b) = (point(m.points[0]), point(m.points[1]));
    let lo = a.min(b);
    let hi = a.max(b);
    let mid = (lo + hi) * 0.5;
    for (i, v) in labels.iter_mut().enumerate() {
        let p = f.pos(i);
        if p.x < lo.x
            || p.y < lo.y
            || p.x > hi.x
            || p.y > hi.y
            || i % f.width == 0
            || i % f.width == f.width - 1
            || i < f.width
            || i >= f.data.len() - f.width
        {
            *v = 1;
        }
    }
    if !m.starts[2..m.count as usize].iter().any(|&v| v > 0) {
        labels[f.index(mid)] = 2;
    }
    let dim = vec2(f.width as f32, f.height as f32);
    let mut radius = 1i8;
    for i in 2..m.count as usize {
        let b = point(m.points[i]) * dim;
        if m.starts[i] != 0 {
            radius = m.starts[i];
        }
        let a = if m.starts[i] != 0 {
            b
        } else {
            point(m.points[i - 1]) * dim
        };
        let r = (dim.min_elem() * radius.unsigned_abs() as f32 * 0.01)
            .ceil()
            .max(1.) as i32;
        super::super::seed_stamp::stamp(
            &mut labels,
            f.width,
            f.height,
            a,
            b,
            r,
            if radius < 0 { 1 } else { 2 },
        );
    }
    labels
}
pub(super) fn build(m: &Mask, src: &Linear, cancel: impl Fn() -> bool) -> Option<Field> {
    let d = vec2(src.width() as f32, src.height() as f32);
    let size = (d * (384. / d.max_elem()).min(1.))
        .ceil()
        .max(Vec2::splat(1.));
    let (width, height) = (size.x as usize, size.y as usize);
    let n = width * height;
    let mut f = Field {
        width,
        height,
        origin: Vec2::ZERO,
        span: Vec2::splat(1.),
        data: vec![0; n],
        guide: vec![],
    };
    if m.kind == Kind::Lasso {
        polygon(&mut f, m);
        f.refine(m);
        return Some(f);
    }
    if m.count < 2 {
        return Some(f);
    }
    let seeds = marks(&f, m);
    let colors: Vec<_> = (0..n).map(|i| source_color(src, f.pos(i))).collect();
    f.guide = colors
        .iter()
        .map(|rgb| rgb.map(|v| (v * 255.).round() as u8))
        .collect();
    let texture = if m.select.texture {
        let detail = texture::contrast(&colors, width, &cancel)?;
        let preference = texture::preference(m, &f, &colors, &detail, &seeds, &cancel)?;
        Some((detail, preference))
    } else {
        None
    };
    let mut label = flood(&seeds, width, &colors, m.range, texture.as_ref(), &cancel)?;
    if texture.is_some() {
        // A 5x5 neighbourhood straddles both sides of the silhouette. Resolve
        // just that band on original colours, preserving all explicit seeds.
        let mut band = label.clone();
        for _ in 0..3 {
            if cancel() {
                return None;
            }
            for i in 0..n {
                if seeds[i] == 0 && neighbors(i, width, n).any(|j| label[i] != label[j]) {
                    band[i] = 0;
                }
            }
            label.copy_from_slice(&band);
        }
        label = flood(&band, width, &colors, m.range, None, &cancel)?;
    }
    for (v, k) in f.data.iter_mut().zip(label) {
        *v = if k == 2 { 255 } else { 0 };
    }
    f.refine(m);
    for (v, k) in f.data.iter_mut().zip(seeds) {
        if k != 0 {
            *v = if k == 2 { 255 } else { 0 };
        }
    }
    Some(f)
}
fn flood(
    seeds: &[u8],
    width: usize,
    colors: &[[f32; 3]],
    range: u8,
    texture: Option<&(Vec<f32>, Vec<i8>)>,
    cancel: &impl Fn() -> bool,
) -> Option<Vec<u8>> {
    let n = seeds.len();
    let mut label = seeds.to_vec();
    let mut cost = vec![u32::MAX; n];
    let mut heap = BinaryHeap::new();
    for i in 0..n {
        if seeds[i] != 0 {
            cost[i] = 0;
            if neighbors(i, width, n).any(|j| seeds[j] == 0) {
                heap.push(Reverse((0u32, i)));
            }
        }
    }
    let mut done = 0usize;
    while let Some(Reverse((value, i))) = heap.pop() {
        if cost[i] != value {
            continue;
        }
        done += 1;
        if done % 2048 == 0 && cancel() {
            return None;
        }
        for j in neighbors(i, width, n) {
            if seeds[j] != 0 {
                continue;
            }
            let raw = distance(colors[i], colors[j]);
            let (boundary, bias) = texture.map_or((raw, 0), |(t, preference)| {
                (texture::edge(raw, t[i], t[j]), preference[j] as i32)
            });
            let edge = (boundary * 12000.) as u32;
            let step = if label[i] == 2 {
                (100 - range) as i32 / 10 + 1 - bias
            } else {
                7 + bias
            };
            let next = value.max(edge) + step.max(1) as u32;
            if next < cost[j] {
                cost[j] = next;
                label[j] = label[i];
                heap.push(Reverse((next, j)));
            }
        }
    }
    Some(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keep_remove_and_box() {
        let src = Linear::from_fn(81, 81, |x, y| {
            image::Rgb(
                [if (20..61).contains(&x) && (20..61).contains(&y) {
                    50000
                } else {
                    3000
                }; 3],
            )
        });
        let mut m = Mask {
            kind: Kind::Foreground,
            count: 2,
            ..Default::default()
        };
        m.points[0] = pack(Vec2::splat(0.15));
        m.points[1] = pack(Vec2::splat(0.85));
        let f = build(&m, &src, || false).unwrap();
        assert!(f.sample(vec2(0.35, 0.5)) > 0.99);
        assert_eq!(f.sample(vec2(0.2, 0.5)), 0.);
        m.count = 4;
        m.points[2] = pack(Vec2::splat(0.1));
        m.points[3] = pack(Vec2::splat(0.5));
        m.starts[2] = 2;
        m.starts[3] = -2;
        let f = build(&m, &src, || false).unwrap();
        assert_eq!(f.sample(Vec2::splat(0.1)), 1.);
        assert_eq!(f.sample(Vec2::splat(0.5)), 0.);
    }
    #[test]
    fn lasso_closes() {
        let src = Linear::new(80, 40);
        let mut m = Mask {
            kind: Kind::Lasso,
            count: 4,
            ..Default::default()
        };
        m.points[..4].copy_from_slice(
            &[
                vec2(0.1, 0.1),
                vec2(0.9, 0.1),
                vec2(0.9, 0.9),
                vec2(0.1, 0.9),
            ]
            .map(pack),
        );
        let f = build(&m, &src, || false).unwrap();
        assert_eq!(f.sample(Vec2::splat(0.5)), 1.);
        assert_eq!(f.sample(Vec2::splat(0.01)), 0.);
    }
}
// Tiny exhaustive cut oracle. The four-neighbour edge cost is deliberately
// fixed, with no fitting or training. Larger grids use the seeded flood.
#[test]
fn watershed_matches_minimum_cut_on_separated_object() {
    let src = Linear::from_fn(5, 5, |x, y| {
        image::Rgb(
            [if x > 0 && x < 4 && y > 0 && y < 4 {
                54000
            } else {
                1000
            }; 3],
        )
    });
    let mut m = Mask {
        kind: Kind::Foreground,
        count: 2,
        ..Default::default()
    };
    m.points[1] = pack(Vec2::splat(1.));
    m.feather = 0;
    let f = build(&m, &src, || false).unwrap();
    let seeds = marks(&f, &m);
    let free: Vec<_> = (0..25).filter(|&i| seeds[i] == 0).collect();
    assert_eq!(free.len(), 8);
    let mut best = (u32::MAX, vec![]);
    for code in 0..(1 << free.len()) {
        let mut labels = seeds.clone();
        for (k, &i) in free.iter().enumerate() {
            labels[i] = 1 + ((code >> k) & 1) as u8;
        }
        let mut energy = 0;
        for i in 0..25 {
            for j in neighbors(i, 5, 25) {
                if j > i && labels[i] != labels[j] {
                    energy +=
                        if distance(source_color(&src, f.pos(i)), source_color(&src, f.pos(j)))
                            > 0.2
                        {
                            1
                        } else {
                            80
                        };
                }
            }
        }
        if energy < best.0 {
            best = (energy, labels);
        }
    }
    assert!(
        f.data
            .iter()
            .zip(best.1)
            .all(|(&v, k)| (v >= 128) == (k == 2))
    );
}
#[test]
fn sky_excludes_reflection() {
    let src = Linear::from_fn(120, 80, |_, y| {
        image::Rgb(if (37..40).contains(&y) {
            [600; 3]
        } else {
            [12000, 27000, 52000]
        })
    });
    let mut m = Mask {
        kind: Kind::Sky,
        count: 1,
        ..Default::default()
    };
    m.points[0] = pack(vec2(0.5, 0.02));
    let f = prepare(&m, Some(&src)).unwrap();
    assert_eq!(f.sample(vec2(0.5, 0.2)), 1.);
    assert_eq!(f.sample(vec2(0.5, 0.8)), 0.);
}
