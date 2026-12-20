//! Bound the index to one user-selected local Lensfun source. The browser
//! never enters this module. XML is read on selection or first editor use.
use super::*;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
};

pub(super) const PREFS: &str = "lensfun_controls1";
#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) struct Options {
    pub distortion: bool,
    pub chromatic: bool,
    pub vignette: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            distortion: true,
            chromatic: true,
            vignette: true,
        }
    }
}
fn key(s: &str) -> String {
    // Keep decimal points and separate neighbouring numbers. In particular
    // 18-55 and 1855 or f/1.8 and f/18 must not collapse to the same name.
    let mut out = String::new();
    let mut digit = false;
    let mut gap = false;
    for c in s.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() || c == '.' {
            if digit && gap && c.is_ascii_digit() {
                out.push('-');
            }
            out.push(c);
            digit = c.is_ascii_digit();
            gap = false;
        } else {
            gap = true;
        }
    }
    out
}
fn brand(s: &str) -> String {
    match key(s).as_str() {
        "nikoncorporation" => "nikon".into(),
        "canoninc." => "canon".into(),
        "olympusimagingcorp." => "olympus".into(),
        value => value.to_owned(),
    }
}
fn bare<'a>(s: &'a str, maker: &str) -> &'a str {
    let s = if maker.len() >= 3 {
        s.strip_prefix(maker).unwrap_or(s)
    } else {
        s
    };
    // Olympus writes compact M. names in RAW maker notes. Keep the generation,
    // aperture and motor suffixes so an EZ zoom cannot match an II R.
    if maker == "olympus" {
        for prefix in ["m.zuikodigitaled", "m.zuikodigital", "m."] {
            if let Some(optics) = s.strip_prefix(prefix)
                && optics.starts_with(|c: char| c.is_ascii_digit())
            {
                return optics;
            }
        }
    }
    s
}
fn text(n: roxmltree::Node<'_, '_>, tag: &str) -> String {
    n.children()
        .find(|c| c.has_tag_name(tag) && c.attribute("lang").is_none())
        .and_then(|v| v.text())
        .unwrap_or_default()
        .trim()
        .chars()
        .take(240)
        .collect()
}
fn crop(n: roxmltree::Node<'_, '_>) -> f32 {
    text(n, "cropfactor")
        .parse::<f32>()
        .ok()
        .filter(|v| (0.25..=10.).contains(v))
        .unwrap_or_default()
}
#[derive(Debug)]
pub(super) struct Identity {
    maker: String,
    model: String,
    mounts: Vec<String>,
    crop: f32,
}
impl Identity {
    pub fn read(n: roxmltree::Node<'_, '_>, name: &str) -> Self {
        Self {
            maker: brand(&text(n, "maker")),
            model: key(name),
            mounts: n
                .children()
                .filter(|v| v.has_tag_name("mount"))
                .filter_map(|v| v.text())
                .filter(|s| s.len() <= 160)
                .take(16)
                .map(key)
                .collect(),
            crop: crop(n),
        }
    }
}
#[derive(Default)]
pub(super) struct Index {
    profiles: Vec<Profile>,
    cameras: BTreeMap<String, (String, f32)>,
    compatible: BTreeMap<String, Vec<String>>,
    files: usize,
    ignored: usize,
}
impl Index {
    pub fn bodies(&mut self, doc: &roxmltree::Document<'_>) {
        // A body's mount may accept several lens mounts. Compatibility is directional.
        for mount in doc
            .root_element()
            .children()
            .filter(|n| n.has_tag_name("mount"))
        {
            let body = key(&text(mount, "name"));
            if body.is_empty() || self.compatible.len() >= 4096 {
                continue;
            }
            let list = self.compatible.entry(body).or_default();
            for other in mount
                .children()
                .filter(|n| n.has_tag_name("compat"))
                .filter_map(|n| n.text())
                .filter(|s| s.len() <= 160)
            {
                if list.len() >= 64 {
                    break;
                }
                let id = key(other);
                if !id.is_empty() && !list.contains(&id) {
                    list.push(id);
                }
            }
        }
        for body in doc
            .root_element()
            .children()
            .filter(|n| n.has_tag_name("camera"))
        {
            let model = key(&text(body, "model"));
            let maker = brand(&text(body, "maker"));
            if model.is_empty() || self.cameras.len() > 32768 {
                continue;
            }
            let mount = key(&text(body, "mount"));
            let factor = crop(body);
            self.cameras.insert(model.clone(), (mount.clone(), factor));
            self.cameras
                .insert(format!("{maker}{}", bare(&model, &maker)), (mount, factor));
        }
    }
    pub fn matched(&self, c: &Camera) -> Option<&Profile> {
        let name = match (key(&c.model).as_str(), key(&c.lens).as_str()) {
            ("fc220", "26.3mmf2.2") => key("Mavic Pro FC220 & compatibles"),
            (_, "olympusm.12-50mmf3.5-6.3") => {
                key("Olympus M.Zuiko Digital ED 12-50mm f/3.5-6.3 EZ")
            }
            (_, name) => name.to_owned(),
        };
        if name.is_empty() || !c.focal.is_finite() || c.focal <= 0. {
            return None;
        }
        let maker = brand(&c.maker);
        let body = self.cameras.get(&key(&c.model));
        let crop = body.map(|(_, v)| *v).filter(|v| *v > 0.).unwrap_or(c.crop);
        let mut best: Option<(&Profile, (u8, u8, u16))> = None;
        let mut ambiguous = false;
        for p in &self.profiles {
            let id = &p.identity;
            if !maker.is_empty() && !id.maker.is_empty() && maker != id.maker {
                continue;
            }
            let exact = name == id.model;
            if !exact && bare(&name, &id.maker) != bare(&id.model, &id.maker) {
                continue;
            }
            let known_mount = body
                .map(|(mount, _)| mount)
                .filter(|s| !s.is_empty() && !id.mounts.is_empty());
            let mount_rank = match known_mount {
                None => 2,
                Some(s) if id.mounts.contains(s) => 0,
                Some(s)
                    if self.compatible.get(s).is_some_and(|options| {
                        options.iter().any(|name| id.mounts.contains(name))
                    }) =>
                {
                    1
                }
                _ => continue,
            };
            let delta = if crop > 0. && id.crop > 0. {
                (crop / id.crop).log2().abs()
            } else {
                1.
            };
            let score = (!exact as u8, mount_rank, (delta * 100.).round() as u16);
            match best {
                Some((_, prior)) if prior < score => {}
                Some((prev, prior)) if score == prior => {
                    if !Arc::ptr_eq(&prev.identity, id) {
                        ambiguous = true;
                    } else if (p.focal - c.focal).abs() < (prev.focal - c.focal).abs() {
                        best = Some((p, score));
                    }
                }
                _ => {
                    best = Some((p, score));
                    ambiguous = false;
                }
            }
        }
        let p = best?.0;
        (!ambiguous && (0.5..=2.).contains(&(p.focal / c.focal))).then_some(p)
    }
}
fn paths(path: &Path) -> Result<Vec<PathBuf>, String> {
    if path.is_file() {
        return Ok(vec![path.to_owned()]);
    }
    let mut files = Vec::new();
    for entry in std::fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .flatten()
    {
        if entry.file_type().is_ok_and(|t| t.is_file())
            && entry
                .path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
        {
            files.push(entry.path());
            if files.len() > 512 {
                return Err("Choose a database folder with up to 512 XML files.".into());
            }
        }
    }
    files.sort();
    Ok(files)
}
fn build(path: &Path) -> Result<Index, String> {
    let mut index = Index::default();
    let mut bytes = 0;
    for file in paths(path)? {
        let len = file.metadata().map_or(0, |m| m.len());
        if len > 4 << 20 {
            index.ignored += 1;
            continue;
        }
        bytes += len;
        if bytes > 64 << 20 {
            return Err("Database exceeds 64 MiB.".into());
        }
        match load(&file, &mut index) {
            Ok(mut list) => {
                if index.profiles.len() + list.len() > 65536 {
                    return Err("Database exceeds 65,536 calibrations.".into());
                }
                index.profiles.append(&mut list);
                index.files += 1;
            }
            Err(_) => index.ignored += 1,
        }
    }
    if index.profiles.is_empty() {
        return Err(
            "No supported Lensfun profiles. Choose the folder containing the vendor XML files."
                .into(),
        );
    }
    index.profiles.sort_by(|a, b| {
        a.model
            .cmp(&b.model)
            .then_with(|| a.focal.total_cmp(&b.focal))
    });
    Ok(index)
}
static CACHE: Mutex<Option<(PathBuf, Arc<Index>)>> = Mutex::new(None);
pub(super) fn cached(path: &Path, reload: bool) -> Result<Arc<Index>, String> {
    if let Ok(mut cache) = CACHE.lock()
        && let Some((p, index)) = cache.as_ref()
        && p == path
    {
        if !reload {
            return Ok(index.clone());
        }
        *cache = None;
    }
    let result = Arc::new(build(path)?);
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some((path.to_owned(), result.clone()));
    }
    Ok(result)
}
type Loaded = Result<Arc<Index>, String>;
#[cfg(test)]
mod tests;
#[derive(Default)]
pub(super) struct Browser {
    bundled: Option<PathBuf>,
    index: Option<Arc<Index>>,
    source: Option<PathBuf>,
    automatic: Option<PathBuf>,
    waiting: Option<mpsc::Receiver<Loaded>>,
    filter: String,
    model: String,
    notice: String,
    options: Options,
    loaded: bool,
}
impl Browser {
    fn open(&mut self, path: PathBuf, ctx: &egui::Context, reload: bool) {
        self.index = None;
        self.source = Some(path.clone());
        self.notice.clear();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let worker = std::thread::Builder::new()
            .name("lensfun-index".into())
            .spawn(move || {
                let _ = tx.send(cached(&path, reload));
                ctx.request_repaint();
            });
        match worker {
            Ok(_) => self.waiting = Some(rx),
            Err(e) => self.notice = e.to_string(),
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, c: &Camera, r: &mut Recipe) {
        if !self.loaded {
            self.loaded = true;
            self.bundled = std::env::current_exe().ok().and_then(|exe| {
                let installed = exe.parent()?.join("lenses");
                if installed.is_dir() {
                    return Some(installed);
                }
                #[cfg(target_os = "linux")]
                {
                    let system = std::path::PathBuf::from("/usr/share/lensfun/version_1");
                    if system.is_dir() {
                        return Some(system);
                    }
                }
                let root = exe.parent()?.parent()?.parent()?;
                let dir = root.join("vendor/lensfun-0.3.4/usr/share/lensfun/version_1");
                dir.is_dir().then_some(dir)
            });
            if let Ok(db) = desk::db() {
                self.automatic = desk::get(&db, LENS_KEY).ok().flatten();
                self.options = desk::get(&db, PREFS).unwrap_or_default();
                if let Some(path) = self.automatic.clone() {
                    self.open(path, ui.ctx(), false);
                }
            }
        }
        ui.strong("Lensfun corrections");
        ui.small(
            "Local rectilinear calibrations · Check crop factor and lens model before saving.",
        );
        if let Some(path) = &self.automatic {
            ui.small(format!("Automatic · {}", path.display()));
            if ui.button("Stop automatic corrections").clicked() {
                match desk::db().and_then(|db| desk::put(&db, LENS_KEY, &Option::<PathBuf>::None)) {
                    Ok(()) => {
                        self.automatic = None;
                        if let Ok(mut cache) = CACHE.lock() {
                            *cache = None;
                        }
                    }
                    Err(e) => self.notice = e,
                }
            }
        }
        if let Some(rx) = &self.waiting {
            match rx.try_recv() {
                Ok(Ok(index)) => {
                    self.index = Some(index);
                    self.waiting = None;
                }
                Ok(Err(e)) => {
                    self.notice = e;
                    self.waiting = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.notice = "Lens index worker stopped".into();
                    self.waiting = None;
                }
                _ => {
                    ui.spinner();
                    return;
                }
            }
        }
        ui.horizontal_wrapped(|ui| {
            if let Some(dir) = self.bundled.clone()
                && ui.button("Local Lensfun 0.3.4").clicked()
            {
                self.open(dir, ui.ctx(), false);
            }
            if ui.button("Database folder…").clicked()
                && let Some(path) = rfd::FileDialog::new().pick_folder()
            {
                self.open(path, ui.ctx(), true);
            }
            if ui.button("Open XML…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("Lensfun", &["xml"])
                    .pick_file()
            {
                self.open(path, ui.ctx(), true);
            }
            if let Some(path) = self.source.clone()
                && ui.button("Reload").clicked()
            {
                self.open(path, ui.ctx(), true);
            }
        });
        if !self.notice.is_empty() {
            ui.small(&self.notice);
        }
        let Some(index) = &self.index else {
            return;
        };
        ui.small(format!(
            "{} XML · {} calibrations · {} skipped files",
            index.files,
            index.profiles.len(),
            index.ignored
        ));
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.options.distortion, "Distortion");
            ui.checkbox(&mut self.options.chromatic, "CA");
            ui.checkbox(&mut self.options.vignette, "Vignette");
        });
        if let Some(p) = index.matched(c) {
            ui.small(format!(
                "Matched {} · {} mm · {}",
                p.model, p.focal, p.projection
            ));
            if ui.button("Apply closest focal length").clicked() {
                p.apply(c, r, self.options);
            }
        } else {
            ui.small("No unique EXIF match. Choose a calibration below.");
        }
        if ui
            .button("Use this database and options for new edits")
            .clicked()
        {
            let result = desk::db().and_then(|mut db| {
                let tx = db.transaction().map_err(|e| e.to_string())?;
                desk::put(&tx, PREFS, &self.options)?;
                desk::put(&tx, LENS_KEY, &self.source)?;
                tx.commit().map_err(|e| e.to_string())
            });
            match result {
                Ok(()) => {
                    self.automatic = self.source.clone();
                    self.notice = "Lens defaults saved".into();
                }
                Err(e) => self.notice = e,
            }
        }
        ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Lens or maker"));
        ui.horizontal_wrapped(|ui| {
            for m in ["", "poly3", "poly5", "ptlens"] {
                ui.selectable_value(
                    &mut self.model,
                    m.to_owned(),
                    if m.is_empty() { "All models" } else { m },
                );
            }
        });
        let q = key(&self.filter);
        let rows: Vec<_> = index
            .profiles
            .iter()
            .filter(|p| {
                (self.model.is_empty() || self.model == p.projection)
                    && (p.identity.model.contains(&q) || p.identity.maker.contains(&q))
            })
            .collect();
        egui::ScrollArea::vertical()
            .id_salt("lens_list")
            .max_height(155.)
            .show_rows(ui, 20., rows.len(), |ui, range| {
                for i in range {
                    let p = rows[i];
                    let label = format!("{} · {} mm", p.model, p.focal);
                    let tip = format!(
                        "{} · {} · crop {} · {} · CA {} · vignetting {}",
                        p.identity.maker,
                        p.identity.mounts.join(", "),
                        p.identity.crop,
                        p.projection,
                        p.tca.is_some(),
                        !p.shading.is_empty()
                    );
                    if ui
                        .add_sized(
                            [ui.available_width(), 20.],
                            egui::Button::new(label).truncate(),
                        )
                        .on_hover_text(tip)
                        .clicked()
                    {
                        p.apply(c, r, self.options);
                    }
                }
            });
    }
}
