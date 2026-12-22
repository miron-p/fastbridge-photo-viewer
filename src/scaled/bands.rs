//! Independent, equal-height WIC bands for single-scan 4:2:2 previews.
use super::*;

fn halves(data: &[u8], w: u32, h: u32) -> Option<[Vec<u8>; 2]> {
    if !data.starts_with(&[255, 216])
        || !data.ends_with(&[255, 217])
        || w % 16 != 0
        || h % 16 != 0
        || w.min(h) == 0
        || w.max(h) > 8192
    {
        return None;
    }
    let mut pos = 2;
    let mut height = None;
    let mut interval = None;
    // Skip complete segments, including EXIF thumbnails. Accept only the
    // canonical YCbCr layout with no vertical chroma interpolation.
    for _ in 0..64 {
        let &[255, marker, a, b] = data.get(pos..pos + 4)? else {
            return None;
        };
        let end = pos + 2 + usize::from(u16::from_be_bytes([a, b]));
        let body = data.get(pos + 4..end)?;
        match marker {
            0xe0..=0xef | 0xfe | 0xdb | 0xc4 => (),
            0xc0 if height.is_none()
                && body.len() == 15
                && body[0] == 8
                && body[1..3] == (h as u16).to_be_bytes()
                && body[3..5] == (w as u16).to_be_bytes()
                && body[5..] == [3, 1, 0x21, 0, 2, 0x11, 1, 3, 0x11, 1] =>
            {
                height = Some(pos + 5)
            }
            0xdd if interval.is_none() => {
                interval = Some(u16::from_be_bytes(body.try_into().ok()?) as usize)
            }
            0xda if body == [3, 1, 0, 2, 17, 3, 17, 0, 63, 0] => {
                let offset = height?;
                let period = interval?;
                // Each MCU covers 16 by 8 source pixels. The midpoint must
                // coincide with both a complete row and a predictor reset.
                let units = (w as usize / 16) * (h as usize / 16);
                if period == 0 || units % period != 0 {
                    return None;
                }
                let per_half = units / period;
                let mut first = data[..end].to_vec();
                first[offset..offset + 2].copy_from_slice(&((h / 2) as u16).to_be_bytes());
                let mut second = first.clone();
                second.reserve((data.len() - end) / 2);
                // The second scan starts fresh at RST0, regardless of the
                // marker number immediately before the cut.
                let mut start = end;
                let mut count = 0;
                let mut cursor = end;
                while cursor < data.len() - 2 {
                    if data[cursor] != 255 {
                        cursor += 1;
                        continue;
                    }
                    let tag = data[cursor + 1];
                    if tag == 0 {
                        cursor += 2;
                        continue;
                    }
                    if cursor == start || tag != 0xd0 + (count % 8) as u8 {
                        return None;
                    }
                    count += 1;
                    if count == per_half {
                        first.extend_from_slice(&data[end..cursor]);
                        first.extend_from_slice(&[255, 217]);
                    } else if count > per_half {
                        second.extend_from_slice(&data[start..cursor]);
                        second.extend_from_slice(&[255, 0xd0 + ((count - per_half - 1) % 8) as u8]);
                    }
                    cursor += 2;
                    start = cursor;
                }
                if count + 1 != per_half * 2 || start >= data.len() - 2 {
                    return None;
                }
                second.extend_from_slice(&data[start..]);
                return Some([first, second]);
            }
            _ => return None,
        }
        pos = end;
    }
    None
}

pub(super) fn try_split(
    data: &[u8],
    w: u32,
    h: u32,
    width: u32,
    height: u32,
) -> Option<DynamicImage> {
    use std::sync::{Mutex, OnceLock};
    static SLOT: Mutex<()> = Mutex::new(());
    static CAPABLE: OnceLock<bool> = OnceLock::new();
    if !(512 * 1024..=4 * 1024 * 1024).contains(&data.len())
        || width.max(height) != 1024
        || height % 2 != 0
        || !*CAPABLE
            .get_or_init(|| std::thread::available_parallelism().is_ok_and(|n| n.get() >= 6))
    {
        return None;
    }
    // Never queue a foreground request behind another preview.
    let _slot = SLOT.try_lock().ok()?;
    split(data, w, h, width, height)
}

fn split(data: &[u8], w: u32, h: u32, width: u32, height: u32) -> Option<DynamicImage> {
    let [a, b] = halves(data, w, h)?;
    let mut pixels = RgbaImage::new(width, height);
    let (top, bottom) = pixels
        .as_mut()
        .split_at_mut(width as usize * height as usize * 2);
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .spawn_scoped(scope, || {
                super::scaled_into(&b, w, h / 2, width, height / 2, bottom)
            })
            .ok()?;
        let result = super::scaled_into(&a, w, h / 2, width, height / 2, top);
        worker.join().ok()??;
        result
    })?;
    Some(DynamicImage::ImageRgba8(pixels))
}

#[test]
#[ignore = "requires public RAW fixtures"]
fn compare_bands() {
    for name in ["Olympus E-P3.ORF", "Pentax K-7.DNG"] {
        let data = crate::decode::profile_thumbnail(&std::path::Path::new("samples").join(name));
        let (w, h) = image::ImageReader::new(std::io::Cursor::new(&data))
            .with_guessed_format()
            .unwrap()
            .into_dimensions()
            .unwrap();
        let height = (1024. * h as f64 / w as f64).round() as u32;
        let mut times = [Vec::new(), Vec::new()];
        for i in 0..12 {
            let mut out = [None, None];
            for j in [i % 2, 1 - i % 2] {
                let now = std::time::Instant::now();
                out[j] = if j == 0 {
                    super::scaled(&data, w, h, 1024, height)
                } else {
                    split(&data, w, h, 1024, height)
                };
                if i > 0 {
                    times[j].push(now.elapsed().as_micros());
                }
            }
            let a = out[0].as_ref().unwrap().as_bytes();
            let b = out[1].as_ref().unwrap().as_bytes();
            assert!(a == b, "Pixel mismatch for {name}");
        }
        println!(
            "{name} {:?}",
            times.map(|mut v| {
                v.sort();
                v[5]
            })
        );
    }
}

#[test]
fn require_complete_restart_intervals() {
    // Four 16x8 units. Each band has two units and a single restart.
    let mut scan = vec![
        255, 216, 255, 192, 0, 17, 8, 0, 16, 0, 32, 3, 1, 33, 0, 2, 17, 1, 3, 17, 1, 255, 221, 0,
        4, 0, 1, 255, 218, 0, 12, 3, 1, 0, 2, 17, 3, 17, 0, 63, 0,
    ];
    let head = scan.len();
    scan.extend_from_slice(&[1, 255, 0, 255, 208, 2, 255, 209, 3, 255, 210, 4, 255, 217]);
    let [a, b] = halves(&scan, 32, 16).unwrap();
    assert_eq!(a[8], 8);
    assert_eq!(&a[head..], &[1, 255, 0, 255, 208, 2, 255, 217]);
    assert_eq!(&b[head..], &[3, 255, 208, 4, 255, 217]);
    for end in 0..scan.len() {
        assert!(halves(&scan[..end], 32, 16).is_none());
    }
    for (index, value) in [
        (3, 194),
        (5, 1),
        (13, 34),
        (26, 0),
        (26, 3),
        (head + 7, 213),
        (head + 10, 218),
    ] {
        let mut bad = scan.clone();
        bad[index] = value;
        assert!(halves(&bad, 32, 16).is_none());
    }
}
