//! Camera conditions need only the two primary TIFF strings, even for large RAWs.
use super::*;
use std::io::BufReader;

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
    let Some(data) = crate::quick_exif::read(stream, crate::quick_exif::Fields::Camera) else {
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
            let value = camera(&mut reader);
            assert!(value.to_lowercase().contains(model), "{file}: {value}");
            assert!(cache.matches(path, model).unwrap());
            assert!(!cache.matches(path, "unknown body").unwrap());
        }
        assert_eq!(cache.0.len(), 5);
    }
}
