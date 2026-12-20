//! Canon HDR PQ CR3 stores its PRVW image as HEVC rather than JPEG.
//! Expose just that bounded sample to our HEIF decoder. Never use it for edits.
use super::{DynamicImage, Orientation};
use std::{io::Read, path::Path};

fn be(b: &[u8]) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize)
}
fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    [&((body.len() + 8) as u32).to_be_bytes()[..], kind, body].concat()
}
fn take_box<'a>(input: &mut &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let n = be(input)?;
    if input.get(4..8)? != kind {
        return None;
    }
    let body = input.get(8..n)?;
    *input = input.get(n..)?;
    Some(body)
}

fn heif(prvw: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    if prvw.get(..6)? != [1, 0, 0, 0, 0, 2] {
        return None;
    }
    let width = u16::from_be_bytes(prvw.get(6..8)?.try_into().ok()?) as u32;
    let height = u16::from_be_bytes(prvw.get(8..10)?.try_into().ok()?) as u32;
    let mut data = prvw.get(16..)?;
    let size = take_box(&mut data, b"CISZ")?;
    let (w, h) = (be(size.get(4..)?)?, be(size.get(8..)?)?);
    if width == 0
        || height == 0
        || w > 4096
        || h > 4096
        || width as usize > w
        || height as usize > h
    {
        return None;
    }
    let config = take_box(&mut data, b"hvcC")?;
    let color = take_box(&mut data, b"colr")?;
    if color.get(..10)? != b"nclx\0\x09\0\x10\0\x09" {
        return None;
    }
    let depths = take_box(&mut data, b"pixi")?;
    let sample = take_box(&mut data, b"IMGD")?;
    let stream = sample.get(4..)?;
    if stream.len() != be(sample)? || stream.is_empty() {
        return None;
    }
    // ISO BMFF: one hvc1 item with an idat-relative extent.
    let mut file = atom(b"ftyp", b"heic\0\0\0\0mif1heic");
    let mut meta = vec![0; 4];
    meta.extend(atom(b"hdlr", &[&[0; 8][..], b"pict", &[0; 13]].concat()));
    meta.extend(atom(b"pitm", &[0, 0, 0, 0, 0, 1]));
    let mut info = vec![0, 0, 0, 0, 0, 1];
    info.extend(atom(b"infe", b"\x02\0\0\0\0\x01\0\0hvc1\0"));
    meta.extend(atom(b"iinf", &info));
    let mut location = vec![
        1, 0, 0, 0, 0x44, 0, 0, 1, 0, 1, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0,
    ];
    location.extend((stream.len() as u32).to_be_bytes());
    meta.extend(atom(b"iloc", &location));
    let properties = [
        atom(b"ispe", size),
        atom(b"hvcC", config),
        atom(b"colr", color),
        atom(b"pixi", depths),
    ]
    .concat();
    let mapping = atom(b"ipma", &[0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 4, 1, 130, 3, 4]);
    meta.extend(atom(
        b"iprp",
        &[atom(b"ipco", &properties), mapping].concat(),
    ));
    meta.extend(atom(b"idat", stream));
    file.extend(atom(b"meta", &meta));
    Some((file, width, height))
}

// Inverse ST 2084, linear BT.2020 to sRGB and a soft shoulder above diffuse gray.
fn sdr(img: &mut image::RgbImage) {
    let pq: [f32; 256] = std::array::from_fn(|i| {
        let p = (i as f32 / 255.).powf(32. / 2523.);
        ((p - 3424. / 4096.).max(0.) / (2413. / 128. - 2392. / 128. * p)).powf(16384. / 2610.)
            * 100.
    });
    let lut = crate::develop::transfer();
    for px in img.pixels_mut() {
        let [r, g, b] = px.0.map(|v| pq[v as usize]);
        let rgb = [
            1.66049 * r - 0.58764 * g - 0.07285 * b,
            -0.12455 * r + 1.1329 * g - 0.00835 * b,
            -0.01815 * r - 0.10058 * g + 1.11873 * b,
        ];
        let peak = rgb.into_iter().fold(0f32, f32::max);
        let scale = if peak > 0.75 {
            (1. - 0.0625 / (peak - 0.5)) / peak
        } else {
            1.
        };
        px.0 = rgb.map(|v| (lut[(v * scale * 65535.).clamp(0., 65535.) as usize] >> 8) as u8);
    }
}
pub(super) fn load(path: &Path) -> Option<DynamicImage> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = Vec::new();
    (&mut f).take(512 * 1024).read_to_end(&mut head).ok()?;
    if head.get(4..12)? != b"ftypcrx " {
        return None;
    }
    let uuid = b"uuid\xea\xf4\x2b\x5e\x1c\x98\x4b\x88\xb9\xfb\xb7\xdc\x40\x6e\x4d\x16";
    let offset = head.windows(uuid.len()).position(|v| v == uuid)? + 28;
    let n = be(head.get(offset..)?)?;
    if !(24..=4 << 20).contains(&n) {
        return None;
    }
    let end = offset + n;
    if end > head.len() {
        f.take((end - head.len()) as u64)
            .read_to_end(&mut head)
            .ok()?;
    }
    let mut slice = head.get(offset..end)?;
    let (file, w, h) = heif(take_box(&mut slice, b"PRVW")?)?;
    let frame = std::panic::catch_unwind(|| super::container_image(&file, false, false))
        .ok()?
        .ok()?;
    if frame.width() < w || frame.height() < h {
        return None;
    }
    let mut rgb = frame.crop_imm(0, 0, w, h).into_rgb8();
    sdr(&mut rgb);
    let mut out = DynamicImage::ImageRgb8(rgb);
    let flip = super::migration_header(path)
        .map(|p| p.0)
        .unwrap_or_default();
    out.apply_orientation(match flip {
        3 => Orientation::Rotate180,
        5 => Orientation::Rotate270,
        6 => Orientation::Rotate90,
        _ => Orientation::NoTransforms,
    });
    Some(out)
}
#[test]
fn rejects_broken_preview() {
    for size in 0..96 {
        assert!(heif(&vec![0; size]).is_none());
    }
    assert!(take_box(&mut &b"\xff\xff\xff\xffPRVW"[..], b"PRVW").is_none());
}
