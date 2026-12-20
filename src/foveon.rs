//! Bound the X3F section directory before reading any image payload.
//! Browsing seeks straight to a JPEG. Sensor development uses x3f-core.
use super::{DynamicImage, Orientation, RawSettings};
use crate::speed::{Cancel, cancelled};
use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
fn at<const N: usize>(r: &mut (impl Read + Seek), off: u64) -> Result<[u8; N], String> {
    let mut buf = [0; N];
    r.seek(SeekFrom::Start(off))
        .and_then(|_| r.read_exact(&mut buf))
        .map_err(|_| "Truncated X3F section")?;
    Ok(buf)
}
#[derive(Default)]
struct Index {
    jpeg: Option<(u64, usize)>,
    rotation: u32,
}
fn index(r: &mut (impl Read + Seek), len: u64, edge: u32) -> Result<Index, String> {
    if len < 56 {
        return Err("Truncated X3F".into());
    }
    let head = at::<40>(r, 0)?;
    if &head[..4] != b"FOVb" {
        return Err("Expected Sigma X3F".into());
    }
    let base = u64::from(word(&at::<4>(r, len - 4)?, 0));
    let dir = at::<12>(r, base)?;
    let count = u64::from(word(&dir, 8));
    if &dir[..4] != b"SECd" || !(1..=128).contains(&count) || base + 12 + count * 12 > len - 4 {
        return Err("Invalid X3F directory".into());
    }
    let mut info = Index {
        rotation: word(&head, 36),
        ..Default::default()
    };
    let mut best = 0;
    let mut sensor = false;
    for i in 0..count {
        let rec = at::<12>(r, base + 12 + i * 12)?;
        let off = u64::from(word(&rec, 0));
        let size = u64::from(word(&rec, 4));
        if off + size > base || size < 4 {
            return Err("Invalid X3F section bounds".into());
        }
        if !matches!(&rec[8..], b"IMAG" | b"IMA2") {
            continue;
        }
        if size < 28 {
            return Err("Truncated X3F image".into());
        }
        let h = at::<28>(r, off)?;
        if &h[..4] != b"SECi" {
            return Err("Invalid X3F image".into());
        }
        let (w, hgt) = (word(&h, 16), word(&h, 20));
        if w == 0 || hgt == 0 || w > 20000 || hgt > 20000 || w.saturating_mul(hgt) > 100_000_000 {
            return Err("Unsupported X3F dimensions".into());
        }
        match (word(&h, 8), word(&h, 12)) {
            (1 | 3, _) => sensor = true,
            (2, 18 | 25) if size > 30 && size <= 32 << 20 => {
                let side = w.max(hgt);
                if (best < edge && side > best) || (side >= edge && side < best) {
                    info.jpeg = Some((off + 28, (size - 28) as usize));
                    best = side;
                }
            }
            _ => {}
        }
    }
    if !sensor {
        return Err("Missing X3F sensor image".into());
    }
    Ok(info)
}

pub(super) fn decode(
    path: &Path,
    mut file: std::fs::File,
    len: u64,
    preview: bool,
    cancel: &Cancel,
    limit: Option<(u32, &mut Option<(u32, u32)>)>,
    sensor: Option<RawSettings>,
) -> Result<(DynamicImage, String), String> {
    let idx = index(&mut file, len, limit.as_ref().map_or(u32::MAX, |l| l.0))?;
    if preview {
        let (off, size) = idx.jpeg.ok_or("Missing X3F JPEG preview")?;
        let mut bytes = vec![0; size];
        file.seek(SeekFrom::Start(off))
            .and_then(|_| file.read_exact(&mut bytes))
            .map_err(|e| e.to_string())?;
        if !bytes.starts_with(&[255, 216, 255]) {
            return Err("Invalid X3F preview".into());
        }
        let rotation = match idx.rotation {
            90 => Orientation::Rotate90,
            180 => Orientation::Rotate180,
            270 => Orientation::Rotate270,
            _ => Orientation::NoTransforms,
        };
        let (img, warning) = super::standard(&bytes, rotation, limit)?;
        return Ok((
            img,
            warning.unwrap_or_else(|| "Sigma X3F · embedded JPEG".into()),
        ));
    }
    drop(file);
    // Foveon scenes require multiple planes. Never queue simultaneous full
    // decodes during prefetch. The independent JPEG path takes no lock.
    static SENSOR: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = SENSOR.lock().unwrap_or_else(|e| e.into_inner());
    if cancelled(cancel) {
        return Err("Superseded".into());
    }
    let opts = x3f_core::SceneLinearOptions {
        denoise_intensity: 0,
        highlight_recovery: sensor.is_some_and(|s| s.recover),
        ..Default::default()
    };
    let scene =
        std::panic::catch_unwind(|| x3f_core::prepare_scene_linear(path, &opts, cancel, |_| {}))
            .map_err(|_| "Damaged Sigma X3F")?
            .map_err(|e| format!("Sigma X3F: {e}"))?;
    let pixels = u64::from(scene.width) * u64::from(scene.height);
    if !(1..=100_000_000).contains(&pixels) || pixels * 3 != scene.data.len() as u64 {
        return Err("Invalid X3F output".into());
    }
    let mut samples = Vec::with_capacity(scene.data.len());
    for block in scene.data.chunks(65536) {
        if cancelled(cancel) {
            return Err("Superseded".into());
        }
        samples.extend(block.iter().map(|&v| (v * 65535. + 0.5) as u16));
    }
    drop(scene.data);
    let rgb = image::ImageBuffer::from_raw(scene.width, scene.height, samples)
        .ok_or("Malformed X3F pixels")?;
    let mut img = DynamicImage::ImageRgb16(rgb);
    img.apply_orientation(
        Orientation::from_exif(scene.orientation as u8).unwrap_or(Orientation::NoTransforms),
    );
    if sensor.is_none() {
        img = super::linear_display(img.into_rgb16(), cancel)?.0
    }
    Ok((img, "Sigma X3F · Foveon".into()))
}

#[test]
fn rejects_broken_directory() {
    let mut b = [0u8; 96];
    b[..4].copy_from_slice(b"FOVb");
    b[92] = 48;
    b[48..52].copy_from_slice(b"SECd");
    b[56] = 255;
    assert!(index(&mut std::io::Cursor::new(b), 96, 256).is_err());
    b[56] = 1;
    b[60] = 40;
    b[64] = 80;
    assert!(index(&mut std::io::Cursor::new(b), 96, 256).is_err());
}
