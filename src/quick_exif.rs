//! Read just the directories and values needed for selection and grouping.
//! Classic TIFF containers can be hundreds of MB. The regular EXIF reader
//! loads the whole TIFF, so give it a small in-memory copy of selected tags.
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use crate::egui;

#[derive(Clone, Copy)]
pub(crate) enum Fields {
    Camera,
    Browse,
    Capture,
    Technical,
}

pub(crate) fn read<R: Read + Seek>(
    source: &mut BufReader<R>,
    fields: Fields,
) -> Option<exif::Exif> {
    let little = match source.fill_buf().ok()?.get(..4)? {
        b"II*\0" | b"IIRO" | b"IIRS" => true,
        b"MM\0*" | b"MMOR" => false,
        _ => return exif::Reader::new().read_from_container(source).ok(),
    };
    let mut tiff = Directory { source, little };
    let mut header = [0; 8];
    tiff.source.read_exact(&mut header).ok()?;
    let start = tiff.long(header[4..].try_into().ok()?);
    let primary: &[u16] = match fields {
        Fields::Camera | Fields::Technical | Fields::Capture => &[0x010f, 0x0110], // make, model
        _ => &[0x0110],
    };
    let secondary: &[u16] = match fields {
        Fields::Camera => &[],
        // Original time, lens model, ISO and aperture.
        Fields::Browse => &[0x9003, 0xa434, 0x8827, 0x829d],
        Fields::Technical => &[0x9003, 0xa434, 0x8827, 0x829d, 0x829a, 0x920a, 0xa403],
        // Original time, offset, subseconds and body serial.
        Fields::Capture => &[0x9003, 0x9011, 0x9291, 0xa431],
    };
    let mut data = if little {
        b"II*\0".to_vec()
    } else {
        b"MM\0*".to_vec()
    };
    data.extend(tiff.encode(8));
    let sub = tiff.copy(start, primary, !secondary.is_empty(), &mut data)?;
    if let Some((offset, pointer)) = sub {
        let target = tiff.encode(data.len() as u32);
        data[pointer..pointer + 4].copy_from_slice(&target);
        tiff.copy(offset, secondary, false, &mut data)?;
    }
    exif::Reader::new().read_raw(data).ok()
}

struct Directory<'a, R> {
    source: &'a mut BufReader<R>,
    little: bool,
}

impl<R: Read + Seek> Directory<'_, R> {
    fn short(&self, b: [u8; 2]) -> u16 {
        if self.little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        }
    }
    fn long(&self, b: [u8; 4]) -> u32 {
        if self.little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        }
    }
    fn encode(&self, n: u32) -> [u8; 4] {
        if self.little {
            n.to_le_bytes()
        } else {
            n.to_be_bytes()
        }
    }
    // One primary directory and at most one EXIF directory. Never follow
    // image strips, thumbnails, vendor notes or recursive offsets.
    fn copy(
        &mut self,
        offset: u32,
        wanted: &[u16],
        follow: bool,
        out: &mut Vec<u8>,
    ) -> Option<Option<(u32, usize)>> {
        if offset < 8 {
            return None;
        }
        self.source.seek(SeekFrom::Start(offset.into())).ok()?;
        let mut count = [0; 2];
        self.source.read_exact(&mut count).ok()?;
        let mut entries = Vec::new();
        let mut seen = 0u32;
        let mut sub = None;
        for _ in 0..self.short(count) {
            let mut raw = [0; 12];
            self.source.read_exact(&mut raw).ok()?;
            let tag = self.short([raw[0], raw[1]]);
            let kind = self.short([raw[2], raw[3]]);
            let n = self.long(raw[4..8].try_into().ok()?);
            if tag == 0x8769 && follow && sub.is_none() && kind == 4 && n == 1 {
                sub = Some((
                    self.long(raw[8..].try_into().ok()?),
                    out.len() + 2 + entries.len() * 12 + 8,
                ));
                entries.push((raw, 4));
                continue;
            }
            let Some(i) = wanted.iter().position(|v| *v == tag) else {
                continue;
            };
            if seen & (1 << i) != 0 {
                continue;
            }
            let width = match kind {
                1 | 2 | 7 => 1,
                3 => 2,
                4 | 9 => 4,
                5 | 10 => 8,
                _ => continue,
            };
            let Some(size) = n.checked_mul(width).filter(|v| (1..=1024).contains(v)) else {
                continue;
            };
            entries.push((raw, size as usize));
            seen |= 1 << i;
            if seen.count_ones() as usize == wanted.len() && (!follow || sub.is_some()) {
                break;
            }
        }
        let len = entries.len() as u16;
        out.extend(if self.little {
            len.to_le_bytes()
        } else {
            len.to_be_bytes()
        });
        let mut pos = out.len();
        out.resize(pos + entries.len() * 12 + 4, 0);
        for (mut raw, size) in entries {
            if size > 4 {
                let origin = self.long(raw[8..].try_into().ok()?);
                self.source.seek(SeekFrom::Start(origin.into())).ok()?;
                let start = out.len();
                raw[8..].copy_from_slice(&self.encode(start as u32));
                out.resize(start + size + size % 2, 0);
                self.source.read_exact(&mut out[start..start + size]).ok()?;
            }
            out[pos..pos + 12].copy_from_slice(&raw);
            pos += 12;
        }
        Some(sub)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exif::{In, Tag};
    use std::io::Cursor;
    fn primary(r: &mut Cursor<&Vec<u8>>) -> Option<String> {
        let data = read(&mut BufReader::new(r), Fields::Camera)?;
        Some(
            data.get_field(Tag::Model, In::PRIMARY)
                .map(|v| v.display_value().to_string().trim_matches('"').to_owned())
                .unwrap_or_default(),
        )
    }
    struct Meter<R>(R, usize);
    impl<R: Read> Read for Meter<R> {
        fn read(&mut self, data: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.read(data)?;
            self.1 += n;
            Ok(n)
        }
    }
    impl<R: Seek> Seek for Meter<R> {
        fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
            self.0.seek(position)
        }
    }

    #[test]
    fn public_raw_fields_match_full_decoder() {
        for file in [
            "Canon EOS 350D.CR2",
            "Nikon D40X.NEF",
            "Sony ILCE-7SM2.ARW",
            "Pentax K-7.DNG",
            "Olympus E-P3.ORF",
        ] {
            let path = std::path::Path::new("samples").join(file);
            let mut raw = std::fs::read(&path).unwrap();
            if raw.starts_with(b"IIRO") {
                raw[2..4].copy_from_slice(&[42, 0]);
            }
            let full = exif::Reader::new().read_raw(raw).unwrap();
            let display = |e: &exif::Exif, t| {
                e.get_field(t, In::PRIMARY)
                    .map(|f| f.display_value().to_string())
            };
            assert!(display(&full, Tag::Model).is_some());
            for (fields, tags) in [
                (Fields::Camera, vec![Tag::Make, Tag::Model]),
                (
                    Fields::Browse,
                    vec![
                        Tag::Model,
                        Tag::DateTimeOriginal,
                        Tag::LensModel,
                        Tag::PhotographicSensitivity,
                        Tag::FNumber,
                    ],
                ),
                (
                    Fields::Technical,
                    vec![
                        Tag::Make,
                        Tag::Model,
                        Tag::DateTimeOriginal,
                        Tag::LensModel,
                        Tag::PhotographicSensitivity,
                        Tag::FNumber,
                        Tag::ExposureTime,
                        Tag::FocalLength,
                        Tag::WhiteBalance,
                    ],
                ),
                (
                    Fields::Capture,
                    vec![
                        Tag::Make,
                        Tag::Model,
                        Tag::DateTimeOriginal,
                        Tag::SubSecTimeOriginal,
                        Tag::OffsetTimeOriginal,
                        Tag::BodySerialNumber,
                    ],
                ),
            ] {
                let mut stream =
                    BufReader::with_capacity(8192, Meter(std::fs::File::open(&path).unwrap(), 0));
                let small = read(&mut stream, fields).unwrap();
                let bytes = stream.get_ref().1;
                assert!(bytes <= 96 * 1024, "{file} read {bytes} bytes");
                for tag in tags {
                    assert_eq!(display(&small, tag), display(&full, tag), "{file} {tag}");
                }
            }
        }
    }
    #[test]
    fn inline_and_truncated_camera_tags() {
        let mut bytes = b"II*\0\x08\0\0\0\x01\0\x10\x01\x02\0\x04\0\0\0ABC\0".to_vec();
        assert_eq!(primary(&mut Cursor::new(&bytes)).unwrap(), "ABC");
        bytes[14] = 8;
        assert!(primary(&mut Cursor::new(&bytes)).is_none());
        bytes[14..18].fill(255);
        assert_eq!(primary(&mut Cursor::new(&bytes)).unwrap(), "");
    }
}

/// Small, path-scoped metadata snapshot loaded outside the UI thread.
#[derive(Clone, Default)]
pub(crate) struct Shooting {
    pub exposure: Vec<String>,
    pub compact: Vec<String>,
    pub bytes: Option<u64>,
}

fn shooting_from_exif(ex: Option<&exif::Exif>, bytes: Option<u64>) -> Shooting {
    use exif::{In, Tag};
    let mut exposure = Vec::new();
    if let Some(ex) = ex {
        for (tag, prefix) in [(Tag::PhotographicSensitivity, "ISO "),
            (Tag::FocalLength, ""), (Tag::FNumber, ""), (Tag::ExposureTime, "")] {
            if let Some(field) = ex.get_field(tag, In::PRIMARY) {
                let value = field.display_value().with_unit(ex).to_string();
                let value = value.trim().trim_matches('"');
                if !value.is_empty() { exposure.push(format!("{prefix}{value}")); }
            }
        }
    }
    let compact = exposure.clone();
    if let Some(ex) = ex {
        if let Some(field) = ex.get_field(Tag::LensModel, In::PRIMARY) {
            let value = field.display_value().to_string();
            let value = value.trim().trim_matches('"');
            if !value.is_empty() { exposure.push(value.to_owned()); }
        }
        if let Some(value) = ex.get_field(Tag::WhiteBalance, In::PRIMARY).and_then(|f| f.value.get_uint(0)) {
            match value { 0 => exposure.push("Auto WB".into()), 1 => exposure.push("Manual WB".into()), _ => {} }
        }
    }
    Shooting { exposure, compact, bytes }
}

#[derive(Default)]
struct ShootingCache {
    path: Option<std::path::PathBuf>,
    result: Option<Shooting>,
    running: bool,
}

/// One outstanding read per UI location. A late reply cannot replace another photo.
pub(crate) fn shooting(ctx: &egui::Context, id: &'static str, path: &std::path::Path) -> Option<Shooting> {
    use std::sync::{Arc, Mutex};
    let key = egui::Id::new(("shooting-metadata", id, ctx.viewport_id()));
    let cache = ctx.data_mut(|data| {
        if let Some(cache) = data.get_temp::<Arc<Mutex<ShootingCache>>>(key) { cache }
        else {
            let cache = Arc::new(Mutex::new(ShootingCache::default()));
            data.insert_temp(key, cache.clone());
            cache
        }
    });
    let start = {
        let mut state = cache.lock().ok()?;
        if state.path.as_deref() != Some(path) {
            state.path = Some(path.to_owned());
            state.result = None;
        }
        if !state.running && state.result.is_none() {
            state.running = true;
            true
        } else { false }
    };
    if start {
        let ctx = ctx.clone();
        let cache = cache.clone();
        std::thread::spawn(move || loop {
            let path = match cache.lock() { Ok(state) => state.path.clone(), Err(_) => None };
            let Some(path) = path else { break };
            let file = std::fs::File::open(&path).ok();
            let bytes = file.as_ref().and_then(|f| f.metadata().ok()).map(|m| m.len());
            let ex = file.and_then(|f| read(&mut BufReader::new(f), Fields::Technical));
            let result = shooting_from_exif(ex.as_ref(), bytes);
            let done = if let Ok(mut state) = cache.lock() {
                if state.path.as_deref() == Some(path.as_path()) {
                    state.result = Some(result);
                    state.running = false;
                    true
                } else { false }
            } else { true };
            ctx.request_repaint();
            if done { break; }
        });
    }
    let result = cache.lock().ok()?.result.clone();
    result
}

#[test]
fn shooting_metadata_does_not_invent_missing_values() {
    let empty = shooting_from_exif(None, None);
    assert!(empty.exposure.is_empty());
    assert_eq!(empty.bytes, None);
    assert_eq!(shooting_from_exif(None, Some(123)).bytes, Some(123));
}

#[test]
fn shooting_reads_jpeg_exif_and_real_raw_fixture() {
    // Minimal JPEG APP1 EXIF, with ISO 400 and automatic white balance.
    let mut tiff = b"II*\0\x08\0\0\0\x01\0".to_vec();
    tiff.extend_from_slice(&[0x69,0x87,4,0,1,0,0,0,26,0,0,0,0,0,0,0]);
    tiff.extend_from_slice(&[2,0,0x27,0x88,3,0,1,0,0,0,0x90,1,0,0,
        3,0xa4,3,0,1,0,0,0,0,0,0,0,0,0,0,0]);
    let length = (tiff.len() + 8) as u16;
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1, (length >> 8) as u8, length as u8];
    jpeg.extend_from_slice(b"Exif\0\0");
    jpeg.extend_from_slice(&tiff);
    jpeg.extend_from_slice(&[0xff, 0xd9]);
    let ex = read(&mut BufReader::new(std::io::Cursor::new(jpeg)), Fields::Technical).unwrap();
    let shot = shooting_from_exif(Some(&ex), None);
    assert!(shot.compact.iter().any(|s| s == "ISO 400"));
    assert!(shot.exposure.iter().any(|s| s == "Auto WB"));
    let raw = std::fs::File::open("samples/Nikon D40X.NEF").unwrap();
    let ex = read(&mut BufReader::new(raw), Fields::Technical).unwrap();
    let shot = shooting_from_exif(Some(&ex), None);
    assert!(!shot.compact.is_empty());
}
