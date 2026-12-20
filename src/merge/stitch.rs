use super::*;
fn cylinder(img: Linear, fov: f32) -> Linear {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let half = fov.to_radians() * 0.5;
    let f = 0.5 * w / half.tan();
    let cols = (2. * f * half).floor() as u32;
    let rows = (h * half.cos()).floor() as u32;
    // Inverse cylindrical reprojection. Trim top and bottom to the largest
    // rectangle with valid samples at both lateral edges.
    let table: Vec<_> = (0..cols)
        .map(|x| {
            let theta = (x as f32 + 0.5 - cols as f32 * 0.5) / f;
            (w * 0.5 + f * theta.tan() - 0.5, 1. / theta.cos())
        })
        .collect();
    Linear::from_fn(cols, rows, |x, y| {
        let (u, scale) = table[x as usize];
        let v = (y as f32 + 0.5 - rows as f32 * 0.5) * scale + h * 0.5 - 0.5;
        let u = u.clamp(0., w - 1.);
        let v = v.clamp(0., h - 1.);
        let x = u as u32;
        let y = v as u32;
        let right = (x + 1).min(img.width() - 1);
        let bottom = (y + 1).min(img.height() - 1);
        Rgb(std::array::from_fn(|k| {
            let sample = |j| {
                img[(x, j)][k] as f32 * (1. - u.fract()) + img[(right, j)][k] as f32 * u.fract()
            };
            (sample(y) * (1. - v.fract()) + sample(bottom) * v.fract()).round() as u16
        }))
    })
}
fn join(
    a: Linear,
    b: &Linear,
    origin: (i32, i32),
    gain: f32,
    feather: f32,
    token: &speed::Cancel,
) -> Result<(Linear, i32), String> {
    let (dx, dy) = origin;
    let w = dx + b.width() as i32;
    let top = dy.max(0);
    let bottom = (dy + b.height() as i32).min(a.height() as i32);
    let h = bottom - top;
    if h < 16 || dx < 0 || dx >= a.width() as i32 || w < a.width() as i32 {
        return Err("Insufficient common panorama area.".into());
    }
    if w as i64 * h as i64 > 100_000_000 {
        return Err(
            "Panorama exceeds 100 MP. Reduce the input edge or select fewer frames.".into(),
        );
    }
    let overlap = a.width() as f32 - dx as f32;
    // Compact vertically, then widen from bottom to top so each source row
    // remains intact until it is moved. No second full-size mosaic.
    let old = a.width() as usize * 3;
    let row = w as usize * 3;
    let len = row * h as usize;
    let mut data = a.into_raw();
    if len > data.len() {
        data.try_reserve_exact(len - data.len())
            .map_err(|_| "Insufficient memory. Reduce the input edge.")?;
    }
    if top > 0 {
        data.copy_within(top as usize * old..bottom as usize * old, 0);
    }
    data.resize(len, 0);
    for j in (0..h as usize).rev() {
        check(token)?;
        data.copy_within(j * old..(j + 1) * old, j * row);
        let y = j as i32 + top - dy;
        let pixels = &mut data[j * row..(j + 1) * row];
        for x in dx as usize..w as usize {
            let q = b[(x as u32 - dx as u32, y as u32)]
                .0
                .map(|v| v as f32 * gain);
            let p = &mut pixels[x * 3..x * 3 + 3];
            if x * 3 >= old {
                p.copy_from_slice(&q.map(|v| v.round() as u16));
                continue;
            }
            let t = (((x as f32 - dx as f32 + 0.5) / overlap - 0.5) / feather + 0.5).clamp(0., 1.);
            let t = t * t * (3. - 2. * t);
            for k in 0..3 {
                p[k] = (p[k] as f32 * (1. - t) + q[k] * t).round() as u16;
            }
        }
    }
    let out = Linear::from_raw(w as u32, h as u32, data).ok_or("Invalid panorama crop.")?;
    Ok((out, dy - top))
}
pub(super) fn panorama(
    paths: &[PathBuf],
    s: Settings,
    token: &speed::Cancel,
) -> Result<Linear, String> {
    let frame = |p: &Path| {
        load(p, s, token).map(|img| {
            if s.projection == Projection::Cylindrical {
                cylinder(img, s.fov)
            } else {
                img
            }
        })
    };
    let mut last = frame(&paths[0])?;
    let mut mosaic = None;
    let mut origin = (0, 0);
    let mut gain = 1f32;
    for path in &paths[1..] {
        let current = frame(path)?;
        let (dx, dy) = align::find(&last, &current, true)?;
        check(token)?;
        gain = (gain * align::ratio(&last, &current, dx, dy).unwrap_or(1.)).clamp(0.5, 2.);
        let x = origin.0 + dx;
        let (next, y) = join(
            mosaic.unwrap_or(last),
            &current,
            (x, origin.1 + dy),
            gain,
            s.feather,
            token,
        )?;
        origin = (x, y);
        mosaic = Some(next);
        last = current;
    }
    mosaic.ok_or("Choose at least two frames.".into())
}
#[test]
fn wide_merge_retains_rows_across_two_seams() {
    let sample = |x: u32, y: u32| Rgb([x as u16, y as u16, 127]);
    let frame = |dx: u32, dy: u32| Linear::from_fn(4300, 88, |x, y| sample(x + dx, y + dy));
    let token = speed::Cancel::default();
    let (a, dy) = join(frame(0, 0), &frame(1300, 4), (1300, 4), 1., 0.7, &token).unwrap();
    assert_eq!(dy, 0);
    let (b, dy) = join(a, &frame(2840, 2), (2840, -2), 1., 0.7, &token).unwrap();
    assert_eq!(dy, -2);
    assert_eq!(b.dimensions(), (7140, 84));
    assert!(b.enumerate_pixels().all(|(x, y, p)| *p == sample(x, y + 4)));
}
#[test]
fn panorama_edges_and_projection() {
    let a = Linear::from_pixel(100, 80, Rgb([1000; 3]));
    let b = Linear::from_pixel(100, 80, Rgb([2000; 3]));
    let (result, y) = join(a.clone(), &b, (60, -3), 0.5, 1., &Default::default()).unwrap();
    assert_eq!(y, -3);
    assert_eq!(result.dimensions(), (160, 77));
    assert!(result.pixels().all(|p| p.0 == [1000; 3]));
    let projected = cylinder(a, 85.);
    assert!(projected.width() < 100 && projected.height() < 80);
    assert!(projected.pixels().all(|p| p.0 == [1000; 3]));
}
