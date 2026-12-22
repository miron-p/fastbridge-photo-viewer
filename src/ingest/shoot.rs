use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Default)]
pub(super) struct Capture {
    day: Option<u64>,
    minute: i32,
    timed: bool,
    offset: Option<i32>,
    model: String,
}

pub(super) fn calendar(day: &str) -> Option<u64> {
    if day.len() != 10 || !day.is_ascii() {
        return None;
    }
    let year = day[..4].parse::<u64>().ok()?;
    let month = day[5..7].parse::<usize>().ok()?;
    let d = day[8..].parse::<u64>().ok()?;
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || d == 0 {
        return None;
    }
    let leaps = |y: u64| y / 4 - y / 100 + y / 400;
    let n = (year - 1970) * 365 + leaps(year - 1) - leaps(1969)
        + [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334][month - 1]
        + u64::from(month > 2 && leaps(year) != leaps(year - 1))
        + d
        - 1;
    (date(n) == day.replace(':', "-")).then_some(n)
}
fn zone(s: &str) -> Option<i32> {
    if s.len() != 6 || !s.is_ascii() || !matches!(&s[0..1], "+" | "-") || &s[3..4] != ":" {
        return None;
    }
    let h = s[1..3].parse::<i32>().ok()?;
    let m = s[4..].parse::<i32>().ok()?;
    if !(0..=14).contains(&h) || !(0..60).contains(&m) || h * 60 + m > 840 {
        return None;
    }
    Some((h * 60 + m) * if s.starts_with('-') { -1 } else { 1 })
}
impl Capture {
    fn read(path: &Path) -> Option<Self> {
        let ex = crate::quick_exif::read(
            &mut io::BufReader::new(File::open(path).ok()?),
            crate::quick_exif::Fields::Capture,
        )?;
        let text = |tag| match &ex.get_field(tag, exif::In::PRIMARY)?.value {
            exif::Value::Ascii(parts) => {
                Some(String::from_utf8_lossy(parts.first()?).trim().to_string())
            }
            _ => None,
        };
        let stamp = text(exif::Tag::DateTimeOriginal).unwrap_or_default();
        let minutes = stamp
            .get(11..13)
            .and_then(|v| v.parse::<i32>().ok())
            .filter(|v| (0..24).contains(v))
            .zip(
                stamp
                    .get(14..16)
                    .and_then(|v| v.parse::<i32>().ok())
                    .filter(|v| (0..60).contains(v)),
            )
            .map(|(h, m)| h * 60 + m);
        Some(Self {
            day: stamp.get(..10).and_then(calendar),
            minute: minutes.unwrap_or_default(),
            timed: minutes.is_some(),
            offset: minutes
                .and_then(|_| text(exif::Tag::OffsetTimeOriginal))
                .and_then(|v| zone(&v)),
            model: text(exif::Tag::Model).unwrap_or_default(),
        })
    }
}
#[derive(Default, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub(super) struct Template {
    session: String,
    shift: bool,
    offset: i32,
    keywords: String,
    copyright: String,
    pub(super) capture: bool,
}
impl Entry {
    pub(super) fn day_for(&self, t: &Template) -> Option<u64> {
        if !t.capture {
            return self.day;
        }
        let Some(day) = self.capture.day else {
            return self.day;
        };
        if t.shift
            && let Some(offset) = self.capture.offset
        {
            return day.checked_add_signed(i64::from(
                (self.capture.minute - offset + t.offset.clamp(-720, 840)).div_euclid(1440),
            ));
        }
        Some(day)
    }
}
pub(super) fn enrich(mut files: Vec<Entry>, w: &Work) -> Result<Outcome> {
    w.total.store(files.len(), Ordering::Relaxed);
    for f in &mut files {
        w.active()?;
        w.progress(&f.src);
        if decode::supported(&f.src) {
            check(&f.src, f.id)?;
            f.capture = Capture::read(&f.src).unwrap_or_default();
        }
        f.existing = None;
        w.tick();
    }
    pair_sidecar_dates(&mut files);
    Ok(Outcome::Dates(files))
}
pub(super) fn valid(s: &str) -> bool {
    !s.chars()
        .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        && !s.ends_with(['.', ' '])
}
pub(super) type Definition = (String, Template, bool);
impl Settings {
    pub(super) fn options(&self, e: &Entry) -> (&str, &Template, bool) {
        if self.match_models
            && !e.capture.model.is_empty()
            && let Some((prefix, template, by_date)) = self.by_model.get(&e.capture.model)
        {
            (prefix, template, *by_date)
        } else {
            (&self.prefix, &self.template, self.by_date)
        }
    }
    pub(super) fn shoot_time(&self, e: &Entry) -> Option<(u64, i32)> {
        if !e.capture.timed {
            return None;
        }
        let t = self.options(e).1;
        let mut day = e.capture.day?;
        let mut minute = e.capture.minute;
        if t.capture
            && t.shift
            && let Some(offset) = e.capture.offset
        {
            minute += t.offset.clamp(-720, 840) - offset;
            day = day.checked_add_signed(minute.div_euclid(1440) as i64)?;
        }
        Some((day, minute.rem_euclid(1440)))
    }
    pub(super) fn date_for(&self, e: &Entry) -> Option<u64> {
        e.day_for(self.options(e).1)
    }
}
pub(super) fn relative_name(settings: &Settings, e: &Entry) -> Result<PathBuf> {
    let (pattern, t, by_date) = settings.options(e);
    let mut rel = e
        .src
        .strip_prefix(&settings.root)
        .map_err(err)?
        .to_path_buf();
    if !valid(&t.session) {
        return Err("Use a plain session name.".into());
    }
    let day = e.day_for(t).map(date);
    let camera = e
        .capture
        .model
        .replace(|c: char| c.is_control() || "<>:\"/\\|?*".contains(c), "_");
    let prefix = pattern
        .replace("{date}", day.as_deref().unwrap_or("undated"))
        .replace("{session}", &t.session)
        .replace("{camera}", &camera);
    if !prefix.is_empty() && !valid(&format!("{prefix}x")) {
        return Err("Invalid prefix".into());
    }
    let mut name = std::ffi::OsString::from(prefix);
    name.push(e.src.file_name().ok_or("Missing filename")?);
    rel.set_file_name(name);
    if !t.session.is_empty() {
        rel = PathBuf::from(&t.session).join(rel)
    }
    if by_date {
        rel = PathBuf::from(day.ok_or("Date unavailable")?).join(rel)
    }
    Ok(rel)
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
impl Template {
    pub(super) fn packet(&self) -> Option<String> {
        if self.keywords.trim().is_empty() && self.copyright.trim().is_empty() {
            return None;
        }
        let words = self
            .keywords
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("<rdf:li>{}</rdf:li>", escape(s)))
            .collect::<String>();
        Some(format!(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:subject><rdf:Bag>{words}</rdf:Bag></dc:subject><dc:rights><rdf:Alt><rdf:li xml:lang="x-default">{}</rdf:li></rdf:Alt></dc:rights></rdf:Description></rdf:RDF></x:xmpmeta>"#,
            escape(&self.copyright)
        ))
    }
}
pub(super) fn metadata(src: &Path, out: &Path, packet: &str) -> Result<()> {
    use std::io::Write;
    if !decode::supported(src) {
        return Ok(());
    }
    for path in [src, out] {
        for ext in ["xmp", "XMP"] {
            if path.with_extension(ext).try_exists().map_err(err)?
                || path.with_added_extension(ext).try_exists().map_err(err)?
            {
                return Err("Existing XMP preserved".into());
            }
        }
    }
    let file = out.with_added_extension("xmp");
    let mut f = File::create_new(&file).map_err(err)?;
    f.write_all(packet.as_bytes()).map_err(err)?;
    f.sync_all().map_err(err)?;
    drop(f);
    if fs::read(&file).map_err(err)? != packet.as_bytes() {
        return Err("XMP verification failed".into());
    }
    Ok(())
}
#[derive(Default)]
pub(super) struct Presets {
    saved: BTreeMap<String, Definition>,
    models: BTreeMap<String, usize>,
    bindings: BTreeMap<String, String>,
    name: String,
    pub(super) loaded: bool,
}
impl Presets {
    pub(super) fn load(&mut self) {
        self.saved = crate::desk::db()
            .and_then(|db| crate::desk::get(&db, "camera_import_1"))
            .unwrap_or_default();
        self.bindings = crate::desk::db()
            .and_then(|db| crate::desk::get(&db, "camera_bindings_1"))
            .unwrap_or_default();
    }
    fn sync(&self, s: &mut Settings) {
        s.by_model = self
            .bindings
            .iter()
            .filter_map(|(model, key)| self.saved.get(key).map(|p| (model.clone(), p.clone())))
            .collect();
    }
    pub(super) fn summary(&self, s: &Settings) -> Option<String> {
        if !self.loaded || !s.match_models {
            return None;
        }
        Some(
            self.models
                .iter()
                .map(|(model, n)| {
                    let name = if model.is_empty() {
                        "Unknown camera"
                    } else {
                        model
                    };
                    let preset = self
                        .bindings
                        .get(model)
                        .filter(|key| self.saved.contains_key(*key))
                        .map(String::as_str)
                        .unwrap_or("Manual settings");
                    format!("{name} ({n}) → {preset}")
                })
                .collect::<Vec<_>>()
                .join("   •   "),
        )
    }
    pub(super) fn ui(&mut self, ui: &mut egui::Ui, s: &mut Settings, status: &mut String) -> bool {
        let mut changed = false;
        let old = (s.prefix.clone(), s.template.clone(), s.by_date);
        ui.collapsing("Session, naming and XMP presets",|ui|{
            ui.horizontal_wrapped(|ui|{
                ui.label("Preset / camera");
                ui.text_edit_singleline(&mut self.name);
                if ui.add_enabled(!self.name.trim().is_empty(),egui::Button::new("Save preset")).clicked(){
                    let mut updated=self.saved.clone();
                    updated.insert(self.name.clone(),old.clone());
                    match crate::desk::db().and_then(|db|crate::desk::put(&db,"camera_import_1",&updated)){
                        Ok(())=>{self.saved=updated;self.sync(s);changed=true;*status="Preset saved".into()}
                        Err(e)=>*status=e
                    }
                }
            });
            ui.horizontal_wrapped(|ui|{
                for (key,value) in &self.saved{
                    if ui.button(key).clicked(){
                        self.name=key.clone();
                        (s.prefix,s.template,s.by_date)=value.clone();
                    }
                }
            });
            if self.loaded {
                changed |= ui.checkbox(&mut s.match_models,"Use linked presets for each camera model").changed();
                ui.small("Link a saved preset to an exact EXIF camera model. Linked settings replace the manual settings below for matching files. The links are remembered. Enable them per import.");
                let mut next=self.bindings.clone();
                for model in self.models.keys().filter(|v|!v.is_empty()){
                    ui.horizontal_wrapped(|ui|{
                        ui.label(model);
                        let mut chosen=self.bindings.get(model).cloned().unwrap_or_default();
                        egui::ComboBox::from_id_salt(("model_preset",model)).selected_text(if chosen.is_empty(){"Manual settings"}else{chosen.as_str()}).show_ui(ui,|ui|{
                            ui.selectable_value(&mut chosen,String::new(),"Manual settings");
                            for key in self.saved.keys(){ui.selectable_value(&mut chosen,key.clone(),key);}
                        });
                        if chosen.is_empty(){next.remove(model);}else{next.insert(model.clone(),chosen);}
                    });
                }
                if next!=self.bindings{
                    match crate::desk::db().and_then(|db|crate::desk::put(&db,"camera_bindings_1",&next)){
                        Ok(())=>{self.bindings=next;self.sync(s);changed=true;}
                        Err(e)=>*status=e
                    }
                }
            }else{ui.small("Read shoot dates to link presets to camera models.");}
            ui.horizontal_wrapped(|ui|{ui.label("Session folder");ui.text_edit_singleline(&mut s.template.session);});
            ui.small("Prefix tokens   {camera}   {date}   {session}   •   Read shoot dates to load camera and capture data.");
            ui.horizontal_wrapped(|ui|{ui.label("Keywords, comma separated");ui.text_edit_singleline(&mut s.template.keywords);});
            ui.horizontal_wrapped(|ui|{ui.label("Copyright");ui.text_edit_singleline(&mut s.template.copyright);});
            ui.small("Creates new XMP sidecars only. Existing sidecars are preserved.");
            ui.checkbox(&mut s.template.capture,"Prefer EXIF capture dates when available");
            if s.template.capture{
                ui.checkbox(&mut s.template.shift,"Convert timestamps with a known offset");
                if s.template.shift {ui.add(egui::Slider::new(&mut s.template.offset,-720..=840).step_by(15.).text("minutes from UTC"));}
                ui.small("Unknown offset keeps camera local time. Missing EXIF uses the file date in UTC.");
            }
        });
        changed || old != (s.prefix.clone(), s.template.clone(), s.by_date)
    }
    pub(super) fn dates(&mut self, files: &[Entry], s: &mut Settings) {
        self.models.clear();
        for e in files.iter().filter(|e| decode::supported(&e.src)) {
            *self.models.entry(e.capture.model.clone()).or_default() += 1;
        }
        self.sync(s);
        if let Some(model) = files
            .iter()
            .map(|f| &f.capture.model)
            .find(|s| !s.is_empty())
        {
            self.name = model.clone();
        }
        self.loaded = true;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates_and_zone() {
        assert_eq!(calendar("2000:02:29"), Some(11016));
        assert_eq!(calendar("2001:02:29"), None);
        assert_eq!(zone("-03:30"), Some(-210));
        assert_eq!(zone("+14:15"), None);
        assert!(!valid(".."));
    }
    #[test]
    fn camera_folder_uses_shifted_date_and_safe_prefix() {
        let mut settings = Settings {
            root: PathBuf::from("src"),
            prefix: "{camera}-{date}-".into(),
            by_date: true,
            ..Default::default()
        };
        settings.template = Template {
            capture: true,
            shift: true,
            session: "Portraits".into(),
            ..Default::default()
        };
        let e = Entry {
            src: "src/p.nef".into(),
            id: (0, 0, 0, 0),
            selected: true,
            day: Some(0),
            existing: None,
            capture: Capture {
                day: Some(11017),
                minute: 30,
                timed: true,
                offset: Some(60),
                model: "A/B".into(),
            },
        };
        assert_eq!(
            relative_name(&settings, &e).unwrap(),
            PathBuf::from("2000-02-29/Portraits/A_B-2000-02-29-p.nef")
        );
        assert_eq!(settings.shoot_time(&e), Some((11016, 1410)));
        settings.template.session = "../escape".into();
        assert!(relative_name(&settings, &e).is_err());
    }
    #[test]
    fn model_presets_match_exactly_and_follow_xmp() {
        let mut settings = Settings {
            root: PathBuf::from("src"),
            prefix: "manual-".into(),
            ..Default::default()
        };
        let file = |name: &str, model: &str| Entry {
            src: PathBuf::from("src").join(name),
            capture: Capture {
                model: model.to_owned(),
                ..Default::default()
            },
            id: Default::default(),
            selected: true,
            day: Some(0),
            existing: None,
        };
        let mut files = [
            file("one.NEF", "D40X"),
            file("one.xmp", ""),
            file("two.ARW", "ILCE"),
            file("three.nef", "D40"),
        ];
        pair_sidecar_dates(&mut files);
        let mut presets = Presets::default();
        for (model, prefix) in [("D40X", "A-"), ("ILCE", "B-")] {
            let key = format!("Camera {model}");
            presets.bindings.insert(model.to_owned(), key.clone());
            presets.saved.insert(
                key,
                (
                    prefix.into(),
                    Template {
                        copyright: model.to_owned(),
                        ..Default::default()
                    },
                    true,
                ),
            );
        }
        presets.dates(&files, &mut settings);
        assert_eq!(
            relative_name(&settings, &files[0]).unwrap(),
            Path::new("manual-one.NEF")
        );
        settings.match_models = true;
        for (row, want) in files.iter().zip([
            "1970-01-01/A-one.NEF",
            "1970-01-01/A-one.xmp",
            "1970-01-01/B-two.ARW",
            "manual-three.nef",
        ]) {
            assert_eq!(relative_name(&settings, row).unwrap(), Path::new(want));
        }
        assert!(
            settings
                .options(&files[2])
                .1
                .packet()
                .unwrap()
                .contains("ILCE")
        );
        assert!(settings.options(&files[3]).1.packet().is_none());
    }
    #[test]
    fn valid_xmp() {
        let t = Template {
            keywords: "A&B, Test".into(),
            copyright: "<Rights>".into(),
            ..Default::default()
        };
        let packet = t.packet().unwrap();
        roxmltree::Document::parse(&packet).unwrap();
        assert!(packet.contains("A&amp;B"));
    }
}
