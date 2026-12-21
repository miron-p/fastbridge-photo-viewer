//! Sparse user marks and a deterministic seeded watershed.
use super::*;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

pub(in crate::advanced) fn panel(ui: &mut Ui, m: &mut Mask, s: &mut Controls) {
    ui.toggle_value(&mut s.drawing, "Draw on photo");
    match m.kind {
        Kind::Foreground => {
            ui.horizontal_wrapped(|ui| {
                for (i, name) in ["Box", "Keep", "Remove"].iter().enumerate() {
                    if ui.selectable_value(&mut s.guide, i, *name).clicked() {
                        s.drawing = true;
                    }
                }
            });
            ui.small("Drag a loose box. Add Keep and Remove strokes if the outline is ambiguous. Invert for background.");
            slider(ui, "Mark size", &mut m.radius, 1..=15, 2);
            if m.count > 2 && ui.button("Undo mark").clicked() {
                m.undo_stroke();
                m.count = m.count.max(2);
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
        _ if s.guide == 0 || m.count < 2 => {
            if fresh || m.count < 2 {
                m.points[0] = pack(start);
            }
            m.count = 2;
            m.points[1] = at;
            m.starts.fill(0);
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
        let n = (b - a).length().ceil().max(1.) as usize;
        let r = (dim.min_elem() * radius.unsigned_abs() as f32 * 0.01)
            .ceil()
            .max(1.) as i32;
        for k in 0..=n {
            let c = a + (b - a) * k as f32 / n as f32;
            for dy in -r..=r {
                for dx in -r..=r {
                    let (x, y) = (c.x as i32 + dx, c.y as i32 + dy);
                    if dx * dx + dy * dy <= r * r
                        && (0..f.width as i32).contains(&x)
                        && (0..f.height as i32).contains(&y)
                    {
                        labels[y as usize * f.width + x as usize] = if radius < 0 { 1 } else { 2 };
                    }
                }
            }
        }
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
    let mut label = seeds.clone();
    let colors: Vec<_> = (0..n).map(|i| source_color(src, f.pos(i))).collect();
    f.guide = colors
        .iter()
        .map(|rgb| rgb.map(|v| (v * 255.).round() as u8))
        .collect();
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
            let edge = (distance(colors[i], colors[j]) * 12000.) as u32;
            let next = value.max(edge)
                + if label[i] == 2 {
                    (100 - m.range) as u32 / 10 + 1
                } else {
                    7
                };
            if next < cost[j] {
                cost[j] = next;
                label[j] = label[i];
                heap.push(Reverse((next, j)));
            }
        }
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
