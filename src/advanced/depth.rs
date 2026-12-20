//! On-demand HEIF auxiliary luma. Only the normalized, display-oriented
//! thumbnail is persisted. Replaying a recipe never reopens the container.
use super::*;
use std::path::Path;
use std::sync::Arc;
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Map(Option<Arc<Plane>>);
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Plane {
    w: u32,
    h: u32,
    pixels: Vec<u8>,
}
impl Serialize for Map {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.as_deref().serialize(s)
    }
}
impl<'de> Deserialize<'de> for Map {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let p = Option::<Plane>::deserialize(d)?;
        if p.as_ref().is_some_and(|p| {
            !(1..=256).contains(&p.w)
                || !(1..=256).contains(&p.h)
                || p.pixels.len() != (p.w * p.h) as usize
        }) {
            return Err(serde::de::Error::custom("Invalid depth plane"));
        }
        Ok(Self(p.map(Arc::new)))
    }
}
impl Map {
    pub fn empty(&self) -> bool {
        self.0.is_none()
    }
    pub fn bytes(&self, previous: Option<&Self>) -> usize {
        self.0.as_ref().map_or(0, |p| {
            if previous
                .and_then(|m| m.0.as_ref())
                .is_some_and(|q| Arc::ptr_eq(p, q))
            {
                0
            } else {
                p.pixels.capacity() + 64
            }
        })
    }
    pub fn sample(&self, p: Vec2) -> u16 {
        let Some(m) = self.0.as_deref() else { return 0 };
        let x = ((p.x * m.w as f32) as u32).min(m.w - 1);
        let y = ((p.y * m.h as f32) as u32).min(m.h - 1);
        (m.pixels[(x + m.w * y) as usize] as u16 * 100 + 127) / 255
    }
    pub fn field(&self, m: &Mask) -> Option<selection::Field> {
        let map = self.0.as_ref()?;
        let data = map
            .pixels
            .iter()
            .map(|&v| {
                let delta = (v as f32 * (100. / 255.) - m.center as f32).abs();
                (smooth(
                    (1. - delta / m.range.max(1) as f32) / (m.feather as f32 * 0.01).max(0.001),
                ) * 255.)
                    .round() as u8
            })
            .collect();
        Some(selection::Field::depth(map.w, map.h, data))
    }
    pub fn preview(&self, ui: &mut Ui) {
        if let Some(p) = self.0.as_ref() {
            let t = ui.ctx().load_texture(
                "embedded depth",
                egui::ColorImage::from_gray([p.w as usize, p.h as usize], &p.pixels),
                Default::default(),
            );
            ui.add(egui::Image::new(&t).max_size(vec2(180., 128.)));
        }
    }
}
// Only examine actual property boxes. Validate standard and extended lengths.
fn find(data: &[u8], mut at: usize, end: usize, tag: &[u8; 4]) -> Option<std::ops::Range<usize>> {
    let mut found = None;
    while at < end {
        let len = u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize;
        let (len, header) = match len {
            0 => (end - at, 8),
            1 => (
                usize::try_from(u64::from_be_bytes(
                    data.get(at + 8..at + 16)?.try_into().ok()?,
                ))
                .ok()?,
                16,
            ),
            _ => (len, 8),
        };
        if len < header || len > end - at {
            return None;
        }
        if data.get(at + 4..at + 8)? == tag {
            if found.is_some() {
                return None;
            }
            found = Some(at + header..at + len);
        }
        at += len;
    }
    found
}
fn decode(bytes: &mut [u8]) -> Option<heic_decoder::DecodedImage> {
    let meta = find(bytes, 0, bytes.len(), b"meta")?;
    let props = find(bytes, meta.start + 4, meta.end, b"iprp")?;
    let boxes = find(bytes, props.start, props.end, b"ipco")?;
    let pitm = find(bytes, meta.start + 4, meta.end, b"pitm")?;
    let tag = b"auxC\0\0\0\0urn:mpeg:hevc:2015:auxid:2\0";
    let mut matches = bytes[boxes.clone()]
        .windows(tag.len())
        .enumerate()
        .filter(|(_, v)| *v == tag);
    let idx = boxes.start + matches.next()?.0 + tag.len() - 2;
    if matches.next().is_some() {
        return None;
    }
    let info = heic_decoder::probe(bytes).ok()?;
    if info.alpha_bit_depth.is_some() {
        return None;
    }
    // The decoder validates auxl association, item references and properties
    // for auxiliary alpha. Alias the depth URN in this private buffer only to
    // resolve its ID, then decode that item by itself with its own transforms.
    bytes[idx] = b'1';
    let id = heic_decoder::isobmff::parse(bytes)
        .ok()?
        .alpha?
        .image
        .primary_item_id;
    bytes[idx] = b'2';
    let p = &mut bytes[pitm];
    match (p.len(), *p.first()?) {
        (6, 0) => p[4..].copy_from_slice(&u16::try_from(id).ok()?.to_be_bytes()),
        (8, 1) => p[4..].copy_from_slice(&id.to_be_bytes()),
        _ => return None,
    }
    let aux = heic_decoder::probe(bytes).ok()?;
    let ratio =
        info.width.checked_mul(aux.height)? as f64 / info.height.checked_mul(aux.width)? as f64;
    if !(0.98..=1.02).contains(&ratio)
        || aux.width.checked_mul(aux.height)? > 4000000
        || aux.coded_width.checked_mul(aux.coded_height)? > 4500000
        || aux.alpha_bit_depth.is_some()
        || aux.chroma_format_idc != 0
        || !(8..=16).contains(&aux.bit_depth_luma)
    {
        return None;
    }
    let plane = heic_decoder::decode(bytes).ok()?;
    if (plane.width, plane.height) != (aux.width, aux.height)
        || plane.y.len() != aux.width.checked_mul(aux.height)?
    {
        return None;
    }
    Some(plane)
}
fn load(path: &Path) -> Option<Map> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    const LIMIT: u64 = 64 << 20;
    if file.metadata().ok()?.len() > LIMIT {
        return None;
    }
    let mut data = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut data).ok()?;
    if data.len() > LIMIT as usize {
        return None;
    }
    let img = decode(&mut data)?;
    let lo = *img.y.iter().min()?;
    let hi = *img.y.iter().max()?;
    if lo < 0 || hi > 65535 || hi - lo < 3 {
        return None;
    }
    let raw = image::GrayImage::from_raw(
        img.width as u32,
        img.height as u32,
        img.y
            .into_iter()
            .map(|v| ((v - lo) * 255 / (hi - lo)) as u8)
            .collect(),
    )?;
    let thumb = image::DynamicImage::ImageLuma8(raw)
        .thumbnail(256, 256)
        .into_luma8();
    Some(Map(Some(Arc::new(Plane {
        w: thumb.width(),
        h: thumb.height(),
        pixels: thumb.into_raw(),
    }))))
}
#[derive(Default)]
pub(super) struct Reader {
    job: Option<(std::path::PathBuf, std::sync::mpsc::Receiver<Option<Map>>)>,
    pending: Option<(std::path::PathBuf, Map)>,
    failed: Option<std::path::PathBuf>,
}
impl Reader {
    pub fn button(&mut self, ui: &mut Ui, file: &Path) -> Option<Map> {
        if let Some((path, rx)) = &self.job {
            if path != file {
                self.job = None;
            } else {
                match rx.try_recv() {
                    Ok(Some(map)) => {
                        self.job = None;
                        self.pending = Some((file.to_owned(), map));
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        ui.label("Reading depth…");
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(100));
                        return None;
                    }
                    _ => {
                        self.job = None;
                        self.failed = Some(file.to_owned());
                    }
                }
            }
        }
        if let Some((path, map)) = &self.pending {
            if path == file {
                map.preview(ui);
                if ui.button("Use depth on selected component").clicked() {
                    return self.pending.take().map(|(_, m)| m);
                }
                if ui.button("Discard depth").clicked() {
                    self.pending = None;
                }
                return None;
            }
            self.pending = None;
        }
        if self.failed.as_deref() == Some(file) {
            ui.small("No compatible, aligned HEIF depth map.");
        }
        if ui.button("Read embedded depth").clicked() {
            let path = file.to_owned();
            let (tx, rx) = std::sync::mpsc::channel();
            self.job = Some((path.clone(), rx));
            self.failed = None;
            std::thread::spawn(move || {
                let _ = tx.send(load(&path));
            });
            ui.ctx().request_repaint();
        }
        None
    }
}
#[test]
fn depth_range_and_roundtrip() {
    let map = Map(Some(Arc::new(Plane {
        w: 3,
        h: 1,
        pixels: vec![0, 128, 255],
    })));
    let m = Mask {
        kind: Kind::Depth,
        ..Default::default()
    };
    let f = map.field(&m).unwrap();
    assert_eq!(f.sample(vec2(0.5, 0.5)), 1.);
    assert_eq!(f.sample(Vec2::ZERO), 0.);
    assert_eq!(
        serde_json::from_slice::<Map>(&serde_json::to_vec(&map).unwrap()).unwrap(),
        map
    );
    assert!(decode(&mut [0; 16]).is_none());
    let mut recipe = Recipe::default();
    recipe.advanced.depth = map;
    recipe.advanced.masks[0] = Mask { exposure: 100, ..m };
    let mut preset = recipe.clone();
    preset.advanced.keep_masks(&Default::default());
    assert!(!preset.advanced.uses_depth());
    assert!(!serde_json::to_string(&preset).unwrap().contains("Depth"));
    let mut target = Recipe::default();
    target.advanced.transfer(&recipe.advanced, [true; 13]);
    assert!(!target.advanced.uses_depth());
    preset.advanced.keep_masks(&recipe.advanced);
    assert_eq!(preset.advanced, recipe.advanced);
    let compact = Compact::from(recipe.advanced.clone());
    assert_eq!(compact.expand(), recipe.advanced);
    let source = Linear::from_pixel(15, 9, image::Rgb([14000; 3]));
    let neutral = develop::render(&source, Recipe::default(), 15);
    let image = develop::render(&source, recipe.clone(), 15);
    assert_eq!(image[(0, 4)], neutral[(0, 4)]);
    assert!(image[(7, 4)][0] > neutral[(7, 4)][0]);
    let tile = develop::native_tile(&source, recipe, [3, 2, 8, 4]);
    assert_eq!(
        tile,
        image::imageops::crop_imm(&image, 3, 2, 8, 4).to_image()
    );
    assert!(decode(&mut [0; 8]).is_none());
}
#[test]
#[ignore = "optional pillow_heif public pug fixture"]
fn real_depth_plane() {
    let path = Path::new("target/pug.heic");
    if !path.exists() {
        return;
    }
    if Path::new("target/pug_depth.png").exists() {
        let mut bytes = std::fs::read(path).unwrap();
        let mut no_map = bytes.clone();
        let tag = b"urn:mpeg:hevc:2015:auxid:2";
        let at = no_map.windows(tag.len()).position(|v| v == tag).unwrap();
        no_map[at + tag.len() - 1] = b'9';
        assert!(decode(&mut no_map).is_none());
        let aux = decode(&mut bytes).unwrap();
        let reference = image::open("target/pug_depth.png").unwrap().into_luma8();
        assert_eq!(
            reference.dimensions(),
            (aux.width as u32, aux.height as u32)
        );
        let worst = reference
            .as_raw()
            .iter()
            .zip(&aux.y)
            .map(|(&x, &y)| (x as i32 - y).abs())
            .max()
            .unwrap();
        eprintln!("Pug depth maximum absolute luma error {worst}");
        assert!(worst <= 2);
    }
    let map = load(path).expect("HEIC depth");
    let p = map.0.unwrap();
    eprintln!("{}x{} depth", p.w, p.h);
    assert!(p.pixels.iter().max().unwrap() - p.pixels.iter().min().unwrap() > 30);
}
