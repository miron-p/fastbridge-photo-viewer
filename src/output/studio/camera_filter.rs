//! Camera conditions need only the two primary TIFF strings, even for large RAWs.
use super::*;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};

#[derive(Default)]
pub(super) struct Cache<'a>(std::collections::HashMap<&'a Path, String>);

impl<'a> Cache<'a> {
    pub(super) fn matches(&mut self, path: &'a Path, needle: &str) -> Result<bool> {
        if needle.is_empty() {
            return Ok(true);
        }
        let value = match self.0.entry(path) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let mut stream = BufReader::new(fs::File::open(path).map_err(err)?);
                e.insert(camera(&mut stream).to_lowercase())
            }
        };
        Ok(value.contains(needle))
    }
}

fn camera(stream: &mut BufReader<fs::File>) -> String {
    if matches!(
        stream.fill_buf().ok().and_then(|b| b.get(..4)),
        Some(b"II*\0" | b"MM\0*" | b"IIRO" | b"IIRS" | b"MMOR")
    ) {
        return primary(stream).unwrap_or_default();
    }
    // JPEG, HEIF and other containers keep the usual EXIF decoder.
    let Ok(data) = exif::Reader::new().read_from_container(stream) else {
        return String::new();
    };
    [exif::Tag::Make, exif::Tag::Model]
        .into_iter()
        .filter_map(|t| data.get_field(t, exif::In::PRIMARY))
        .map(|f| {
            f.display_value()
                .to_string()
                .trim_matches('"')
                .trim()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// Only classic TIFF and Olympus ORF. Never follow sub-IFDs or image strips.
// Limit both the directory and string lengths before reading untrusted offsets.
fn primary(stream: &mut (impl Read + Seek)) -> Option<String> {
    let mut header = [0; 8];
    stream.read_exact(&mut header).ok()?;
    let little = match &header[..4] {
        b"II*\0" | b"IIRO" | b"IIRS" => true,
        b"MM\0*" | b"MMOR" => false,
        _ => return None,
    };
    let short = |b| {
        if little {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        }
    };
    let long = |b| {
        if little {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        }
    };
    let offset = long(header[4..].try_into().ok()?);
    if offset < 8 {
        return Some(String::new());
    }
    stream.seek(SeekFrom::Start(offset.into())).ok()?;
    let mut count = [0; 2];
    stream.read_exact(&mut count).ok()?;
    let mut fields = [None; 2];
    for _ in 0..short(count) {
        let mut entry = [0; 12];
        stream.read_exact(&mut entry).ok()?;
        let index = match short([entry[0], entry[1]]) {
            0x010f => 0,
            0x0110 => 1,
            _ => continue,
        };
        if short([entry[2], entry[3]]) != 2 {
            continue;
        }
        let size = long(entry[4..8].try_into().ok()?) as usize;
        if !(1..=1024).contains(&size) {
            continue;
        }
        fields[index] = Some((size, <[u8; 4]>::try_from(&entry[8..]).ok()?));
        if fields.iter().all(Option::is_some) {
            break;
        }
    }
    let mut parts = Vec::new();
    for (size, bytes) in fields.into_iter().flatten() {
        let mut data = [0; 1024];
        if size <= 4 {
            data[..4].copy_from_slice(&bytes);
        } else {
            stream.seek(SeekFrom::Start(long(bytes).into())).ok()?;
            stream.read_exact(&mut data[..size]).ok()?;
        }
        let text = data[..size].split(|b| *b == 0).next()?;
        parts.push(String::from_utf8_lossy(text).trim().to_owned());
    }
    Some(parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn five_raw_models_and_repeated_versions() {
        let paths = [
            ("samples/Canon EOS 350D.CR2", "350d"),
            ("samples/Nikon D40X.NEF", "d40x"),
            ("samples/Sony ILCE-7SM2.ARW", "sony ilce-7sm2"),
            ("samples/Pentax K-7.DNG", "k-7"),
            ("samples/Olympus E-P3.ORF", "e-p3"),
        ];
        let mut cache = Cache::default();
        assert!(cache.matches(Path::new("absent"), "").unwrap());
        for (file, model) in paths {
            let path = Path::new(file);
            let mut reader = BufReader::new(fs::File::open(path).unwrap());
            let value = primary(&mut reader).unwrap();
            assert!(value.to_lowercase().contains(model), "{file}: {value}");
            assert!(cache.matches(path, model).unwrap());
            assert!(!cache.matches(path, "unknown body").unwrap());
        }
        assert_eq!(cache.0.len(), 5);
    }
    #[test]
    fn inline_and_truncated_camera_tags() {
        use std::io::Cursor;
        let mut bytes = b"II*\0\x08\0\0\0\x01\0\x10\x01\x02\0\x04\0\0\0ABC\0".to_vec();
        assert_eq!(primary(&mut Cursor::new(&bytes)).unwrap(), "ABC");
        bytes[14] = 8;
        assert!(primary(&mut Cursor::new(&bytes)).is_none());
        bytes[14..18].fill(255);
        assert_eq!(primary(&mut Cursor::new(&bytes)).unwrap(), "");
    }
}
