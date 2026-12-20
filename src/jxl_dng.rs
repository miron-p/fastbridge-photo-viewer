//! DNG 1.7 compression 52546. Re-wrap a single 16-bit LinearRaw strip in
//! memory, keeping the DNG profile, metadata and original preview offsets.
use crate::speed::{Cancel, cancelled};

fn layout(data: &[u8]) -> Option<(usize, usize, usize, u32, u32)> {
    if data.get(..4)? != b"II*\0" {
        return None;
    }
    let u16at = |i: usize| Some(u16::from_le_bytes(data.get(i..i + 2)?.try_into().ok()?));
    let u32at = |i: usize| Some(u32::from_le_bytes(data.get(i..i + 4)?.try_into().ok()?));
    let dir = u32at(4)? as usize;
    let count = u16at(dir)? as usize;
    if dir < 8 || count > 4096 {
        return None;
    }
    let fields = data.get(dir + 2..dir + 2 + count * 12)?;
    let value = |tag: u16, kind: u16, n: u32| {
        let mut matches = fields
            .chunks_exact(12)
            .enumerate()
            .filter(|(_, r)| r[..2] == tag.to_le_bytes());
        let (i, r) = matches.next()?;
        if matches.next().is_some() || r[2..4] != kind.to_le_bytes() || r[4..8] != n.to_le_bytes() {
            return None;
        }
        Some(dir + 2 + i * 12 + 8)
    };
    let scalar = |tag| u16at(value(tag, 3, 1)?);
    let long = |tag| u32at(value(tag, 4, 1)?);
    let compression = value(259, 3, 1)?;
    let offset = value(273, 4, 1)?;
    let length = value(279, 4, 1)?;
    let (w, h) = (long(256)?, long(257)?);
    let bits = u32at(value(258, 3, 3)?)? as usize;
    value(50706, 1, 4)?;
    if u16at(compression)? != 52546
        || scalar(262)? != 34892
        || scalar(277)? != 3
        || scalar(284)? != 1
        || data.get(bits..bits + 6)? != [16, 0, 16, 0, 16, 0]
        || long(278)? != h
        || w == 0
        || h == 0
        || w > 20000
        || h > 20000
        || u64::from(w) * u64::from(h) > 52_000_000
    {
        return None;
    }
    Some((compression, offset, length, w, h))
}

pub(super) fn expand(mut data: Vec<u8>, cancel: &Cancel) -> Result<Vec<u8>, String> {
    let (compression, offset, length, w, h) =
        layout(&data).ok_or("Unsupported DNG encoding or strip layout")?;
    let read = |i| u32::from_le_bytes(data[i..i + 4].try_into().unwrap()) as usize;
    let (start, size) = (read(offset), read(length));
    let strip = data
        .get(start..start + size)
        .ok_or("Truncated JPEG XL strip")?;
    let image = jxl_oxide::JxlImage::builder()
        .alloc_tracker(jxl_oxide::AllocTracker::with_limit(768 << 20))
        .read(strip)
        .map_err(|e| format!("DNG JPEG XL: {e}"))?;
    let meta = &image.image_header().metadata;
    if image.width() != w
        || image.height() != h
        || meta.orientation != 1
        || meta.animation.is_some()
        || meta.bit_depth.bits_per_sample() != 16
        || meta.xyb_encoded
        || image.pixel_format().channels() != 3
    {
        return Err("Unsupported JPEG XL sensor layout".into());
    }
    if cancelled(cancel) {
        return Err("Superseded".into());
    }
    let render = image
        .render_frame(0)
        .map_err(|e| format!("DNG JPEG XL: {e}"))?;
    let mut stream = render.stream();
    if (stream.width(), stream.height(), stream.channels()) != (w, h, 3) {
        return Err("Incorrect JPEG XL dimensions".into());
    }
    if data.len() % 2 == 1 {
        data.push(0)
    }
    let base = data.len() as u32;
    let bytes = w * h * 6;
    data.try_reserve_exact(bytes as usize)
        .map_err(|_| "Insufficient memory for DNG")?;
    data[compression..compression + 2].copy_from_slice(&1u16.to_le_bytes());
    data[offset..offset + 4].copy_from_slice(&base.to_le_bytes());
    data[length..length + 4].copy_from_slice(&bytes.to_le_bytes());
    let mut row = vec![0u16; w as usize * 3];
    for _ in 0..h {
        if cancelled(cancel) {
            return Err("Superseded".into());
        }
        if stream.write_to_buffer(&mut row) != row.len() {
            return Err("Short JPEG XL row".into());
        }
        data.extend(row.iter().flat_map(|v| v.to_le_bytes()));
    }
    Ok(data)
}
#[test]
fn rejects_truncated_directories() {
    for bytes in [
        &b"II*\0\xff\xff\xff\xff"[..],
        b"II*\0\x08\0\0\0\xff\xff",
        b"MM\0*",
    ] {
        assert!(layout(bytes).is_none());
    }
}
