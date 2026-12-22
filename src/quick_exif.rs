//! Read just the directories and values needed for selection and grouping.
//! Classic TIFF containers can be hundreds of MB. The regular EXIF reader
//! loads the whole TIFF, so give it a small in-memory copy of selected tags.
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};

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
        Fields::Technical => &[0x9003, 0xa434, 0x8827, 0x829d, 0x829a, 0x920a],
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
