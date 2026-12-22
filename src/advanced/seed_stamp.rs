use super::*;

// Keep the sampled centres and integer disc boundaries of saved marks.
// Each scanline is contiguous, so clip once and fill the whole span.
pub(super) fn stamp(
    labels: &mut [u8],
    width: usize,
    height: usize,
    a: egui::Vec2,
    b: egui::Vec2,
    radius: i32,
    label: u8,
) {
    let delta = b - a;
    let n = delta.length().ceil().max(1.) as usize;
    let mut previous = None;
    for k in 0..=n {
        let c = a + delta * k as f32 / n as f32;
        let (x, y) = (c.x as i32, c.y as i32);
        if previous == Some((x, y)) {
            continue;
        }
        previous = Some((x, y));
        let mut half = radius;
        for dy in 0..=radius {
            while half * half + dy * dy > radius * radius {
                half -= 1;
            }
            let left = (x - half).max(0) as usize;
            let right = (x + half + 1).min(width as i32);
            if right <= left as i32 {
                continue;
            }
            let mut fill = |row: i32| {
                if (row as usize) < height {
                    let start = row as usize * width;
                    labels[start + left..start + right as usize].fill(label);
                }
            };
            fill(y + dy);
            if dy != 0 {
                fill(y - dy);
            }
        }
    }
}

#[test]
fn stamped_segments_match_scalar_discs() {
    for (width, height) in [(1, 1), (19, 37), (96, 64), (384, 256)] {
        let d = vec2(width as f32, height as f32);
        let p = d * vec2(0.13, 0.63);
        let q = d * vec2(0.97, 0.21);
        for (a, b) in [
            (p, p),
            (d, d),
            (Vec2::ZERO, d),
            (p, q),
            (q, p),
            (d, d * Vec2::X),
            (d * Vec2::Y, d),
        ] {
            for r in [1i32, 2, 5, 13, 32] {
                let mut expected = vec![2; width * height];
                let mut actual = expected.clone();
                let n = (b - a).length().ceil().max(1.) as usize;
                for k in 0..=n {
                    let c = a + (b - a) * k as f32 / n as f32;
                    for dy in -r..=r {
                        for dx in -r..=r {
                            let (x, y) = (c.x as i32 + dx, c.y as i32 + dy);
                            if dx * dx + dy * dy <= r * r
                                && (0..width as i32).contains(&x)
                                && (0..height as i32).contains(&y)
                            {
                                expected[y as usize * width + x as usize] = 1;
                            }
                        }
                    }
                }
                stamp(&mut actual, width, height, a, b, r, 1);
                assert!(actual == expected, "{width}x{height} {a:?} to {b:?} r={r}");
            }
        }
    }
}
