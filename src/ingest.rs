//! Mounted-media import. Copy and cleanup are separate actions. No delete
//! preference survives closing the dialog or starting another transfer.
#[cfg(windows)]
mod arrival;
mod camera;
mod drive;
pub(crate) use drive::directory_id;
mod columns;
mod folders;
#[cfg(test)]
mod handoff;
mod sheet;
mod shoot;
mod storage;
mod tether;
#[cfg(windows)]
mod wpd;
use crate::{decode, egui, library, speed};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};
type Id = crate::metadata::PhotoId;
type Result<T> = std::result::Result<T, String>;
fn err(e: impl ToString) -> String {
    e.to_string()
}
fn identity(path: &Path) -> Result<Id> {
    crate::metadata::safe_id(path)
}
fn check(path: &Path, id: Id) -> Result<()> {
    if identity(path)? != id {
        return Err(format!("File changed • {}", path.display()));
    }
    Ok(())
}
#[derive(Clone)]
struct Entry {
    capture: shoot::Capture,
    src: PathBuf,
    id: Id,
    selected: bool,
    day: Option<u64>,
    existing: Option<&'static str>,
}
#[derive(Clone)]
struct Receipt {
    entry: Entry,
    copies: Vec<(PathBuf, Id)>,
}
#[derive(Default, Clone, PartialEq)]
struct Settings {
    match_models: bool,
    by_model: std::collections::BTreeMap<String, shoot::Definition>,
    template: shoot::Template,
    root: PathBuf,
    destination: PathBuf,
    backup: PathBuf,
    prefix: String,
    by_date: bool,
    all: bool,
}
#[derive(Default, Clone)]
struct Work {
    paused: Arc<std::sync::atomic::AtomicBool>,
    live: Arc<std::sync::Mutex<tether::Live>>,
    stop: speed::Cancel,
    count: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
    current: Arc<std::sync::Mutex<String>>,
}
impl Work {
    fn active(&self) -> Result<()> {
        while self.paused.load(Ordering::Acquire) && !speed::cancelled(&self.stop) {
            thread::sleep(Duration::from_millis(80));
        }
        if speed::cancelled(&self.stop) {
            Err("Stopped".into())
        } else {
            Ok(())
        }
    }
    fn progress(&self, path: &Path) {
        *self.current.lock().unwrap() = crate::name(path);
    }
    fn tick(&self) {
        self.count.fetch_add(1, Ordering::Relaxed);
    }
}
#[cfg(windows)]
fn modified_day(_: &fs::DirEntry, id: Id) -> Option<u64> {
    // FILETIME is in 100 ns units from 1601.
    Some((id.3 / 10_000_000).checked_sub(11_644_473_600)? / 86400)
}
#[cfg(not(windows))]
fn modified_day(item: &fs::DirEntry, _: Id) -> Option<u64> {
    Some(
        item.metadata()
            .ok()?
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs()
            / 86400,
    )
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Defaults {
    #[cfg(windows)]
    prompt: bool,
    #[cfg(windows)]
    open_on_arrival: bool,
    discover: bool,
    auto_scan: bool,
    by_date: bool,
    destination: PathBuf,
    backup: PathBuf,
    prefix: String,
}
impl Default for Defaults {
    fn default() -> Self {
        Self {
            discover: true,
            #[cfg(windows)]
            prompt: true,
            #[cfg(windows)]
            open_on_arrival: false,
            auto_scan: true,
            by_date: false,
            destination: PathBuf::new(),
            backup: PathBuf::new(),
            prefix: String::new(),
        }
    }
}
impl Defaults {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Camera and card import");
        #[cfg(windows)]
        ui.horizontal_wrapped(|ui| {
            ui.label("When connected");
            let mut mode = if !self.prompt {
                0
            } else if self.open_on_arrival {
                2
            } else {
                1
            };
            for (i, t) in [(1, "Ask"), (2, "Open Import"), (0, "Off")] {
                ui.selectable_value(&mut mode, i, t);
            }
            self.prompt = mode != 0;
            self.open_on_arrival = mode == 2;
        });
        #[cfg(windows)]
        {
            if ui.button("Windows AutoPlay settings...").clicked() {
                arrival::open_settings();
            }
            if arrival::registered_install() {
                ui.small("Choose FastBridge for a memory card or connected camera to open Import even when the app is closed.");
            } else {
                ui.small(
                    "Opening FastBridge from Windows AutoPlay requires the AutoPlay installer.",
                );
            }
        }
        ui.checkbox(
            &mut self.discover,
            "Look for mounted cards when opening Import",
        );
        ui.checkbox(&mut self.auto_scan, "Scan after choosing a source");
        ui.checkbox(&mut self.by_date, "Group by file modification date (UTC)");
        folder(ui, "Copy to…", &mut self.destination);
        folder(ui, "Back up to…", &mut self.backup);
        ui.horizontal_wrapped(|ui| {
            ui.label("Filename prefix");
            ui.text_edit_singleline(&mut self.prefix);
        });
        if ui.button("Clear folders and prefix").clicked() {
            self.destination.clear();
            self.backup.clear();
            self.prefix.clear();
        }
        ui.small("These defaults apply to new imports. Originals always stay on the card unless you explicitly confirm cleanup after verification.");
    }
}

fn discover() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;
        let mask = unsafe { GetLogicalDrives() };
        (0u8..26)
            .filter(|i| mask & (1u32 << i) != 0)
            .map(|i| PathBuf::from(format!("{}:\\", (b'A' + i) as char)))
            .filter(|root| card(root))
            .collect()
    }
    #[cfg(not(windows))]
    {
        let mut cards = Vec::new();
        for base in ["/Volumes", "/run/media", "/media"] {
            for root in fs::read_dir(base)
                .into_iter()
                .flatten()
                .flatten()
                .map(|d| d.path())
            {
                if root.join("DCIM").is_dir() {
                    cards.push(root);
                } else if base != "/Volumes" {
                    cards.extend(
                        fs::read_dir(root)
                            .into_iter()
                            .flatten()
                            .flatten()
                            .map(|d| d.path())
                            .filter(|p| p.join("DCIM").is_dir()),
                    );
                }
            }
        }
        cards
    }
}
fn size(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.2} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1e6)
    } else {
        format!("{:.1} KB", bytes as f64 / 1e3)
    }
}

fn scan(settings: &Settings, work: &Work) -> Result<Vec<Entry>> {
    let mut files = vec![];
    let mut dirs = vec![settings.root.clone()];
    while let Some(dir) = dirs.pop() {
        work.active()?;
        if dir.ancestors().any(library::is_link) {
            return Err("Select a regular folder without links.".into());
        }
        for item in fs::read_dir(&dir).map_err(err)? {
            work.active()?;
            let item = item.map_err(err)?;
            let path = item.path();
            let ty = item.file_type().map_err(err)?;
            if ty.is_dir()
                && dir == settings.root
                && dir.parent().is_none()
                && ["System Volume Information", "$RECYCLE.BIN"]
                    .iter()
                    .any(|n| item.file_name().to_string_lossy().eq_ignore_ascii_case(n))
            {
                continue;
            }
            if library::is_link(&path) {
                return Err(format!("Cannot include links • {}", path.display()));
            }
            if ty.is_dir() {
                dirs.push(path)
            } else if ty.is_file()
                && (settings.all || decode::supported(&path) || ["xmp", "acr"].contains(&decode::extension(&path).as_str()))
            {
                let id = identity(&path)?;
                files.push(Entry {
                    src: path,
                    id,
                    selected: true,
                    day: modified_day(&item, id),
                    existing: None,
                    capture: Default::default(),
                });
                work.tick();
            }
        }
    }
    files.sort_unstable_by(|a, b| a.src.cmp(&b.src));
    pair_sidecar_dates(&mut files);
    Ok(files)
}
// A later sidecar edit should not separate it from the capture on import.
fn pair_sidecar_dates(files: &mut [Entry]) {
    if !files.iter().any(|e| ["xmp", "acr"].contains(&decode::extension(&e.src).as_str())) {
        return;
    }
    let mut dates = HashMap::new();
    for e in files.iter().filter(|e| decode::supported(&e.src)) {
        let Some(day) = e.day else { continue };
        let key = e.src.with_extension("");
        if decode::raw(&e.src) {
            dates.insert(key, (day, e.capture.clone()));
        } else {
            dates.entry(key).or_insert((day, e.capture.clone()));
        }
        dates.insert(e.src.clone(), (day, e.capture.clone()));
    }
    for e in files
        .iter_mut()
        .filter(|e| ["xmp", "acr"].contains(&decode::extension(&e.src).as_str()))
    {
        if let Some((day, capture)) = dates.get(&e.src.with_extension("")) {
            e.day = Some(*day);
            e.capture = capture.clone();
        }
    }
}
fn equal(a: &Path, b: &Path, work: &Work) -> Result<bool> {
    equal_streams(
        File::open(a).map_err(err)?,
        File::open(b).map_err(err)?,
        work,
    )
}
fn equal_streams(mut a: impl Read, mut b: impl Read, work: &Work) -> Result<bool> {
    let mut buf = vec![0; 128 * 1024];
    let mut other = vec![0; buf.len()];
    loop {
        work.active()?;
        let n = a.read(&mut buf).map_err(err)?;
        if n == 0 {
            return Ok(b.read(&mut other).map_err(err)? == 0);
        }
        if let Err(e) = b.read_exact(&mut other[..n]) {
            return if e.kind() == io::ErrorKind::UnexpectedEof {
                Ok(false)
            } else {
                Err(err(e))
            };
        }
        if buf[..n] != other[..n] {
            return Ok(false);
        }
    }
}
// Check Stop between bounded chunks even for large video files. A cancelled
// write leaves the exact bytes already copied available for a later review.
fn copy_stream(mut input: impl Read, out: &mut File, work: &Work) -> Result<u64> {
    const CHUNK: u64 = 4 * 1024 * 1024;
    let mut total = 0;
    loop {
        work.active()?;
        let n = io::copy(&mut input.by_ref().take(CHUNK), out).map_err(err)?;
        total += n;
        if n < CHUNK {
            return Ok(total);
        }
    }
}
fn copy_parts(
    root: &drive::Root,
    e: &Entry,
    out: &Path,
    work: &Work,
    partial: Option<(&Path, Id)>,
) -> Result<Id> {
    use std::io::Seek;
    work.active()?;
    check(&e.src, e.id)?;
    let parent = out.parent().ok_or("Missing destination")?;
    for p in parent.ancestors() {
        if p.try_exists().map_err(err)? && library::is_link(p) {
            return Err("Destination contains a link".into());
        }
    }
    root.prepare(parent)?;
    if parent.ancestors().any(library::is_link) {
        return Err("Destination changed during folder creation".into());
    }
    check(&e.src, e.id)?;
    let mut from = File::open(&e.src).map_err(err)?;
    let previous = if let Some((path, id)) = partial {
        check(path, id)?;
        if id.2 >= e.id.2 {
            return Err("Invalid partial length".into());
        }
        from.seek(io::SeekFrom::Start(id.2)).map_err(err)?;
        Some(File::open(path).map_err(err)?.take(id.2))
    } else {
        None
    };
    root.check()?;
    let mut to = File::create_new(out).map_err(|why| format!("{} • {why}", out.display()))?;
    let mut written = 0;
    if let Some(prefix) = previous {
        written = copy_stream(prefix, &mut to, work)?;
    }
    written += copy_stream(from, &mut to, work)?;
    if written != e.id.2 {
        return Err("Source size changed during transfer".into());
    }
    to.sync_all().map_err(err)?;
    let created = crate::output::stage::handle_id(&to)?;
    drop(to);
    root.check()?;
    let id = identity(out)?;
    if (id.0, id.1) != created {
        return Err("Destination file replaced during transfer. Review copies again.".into());
    }
    if !equal(&e.src, out, work)? {
        return Err("Verification failed".into());
    }
    check(&e.src, e.id)?;
    root.check()?;
    check(out, id)?;
    if let Some((path, stamp)) = partial {
        check(path, stamp)?;
    }
    Ok(id)
}
fn targets(s: &Settings) -> Result<Vec<PathBuf>> {
    if s.prefix
        .chars()
        .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return Err("Use a plain filename prefix.".into());
    }
    for dir in [&s.root, &s.destination, &s.backup] {
        if !dir.as_os_str().is_empty()
            && (!dir.is_absolute() || !dir.is_dir() || dir.ancestors().any(library::is_link))
        {
            return Err("Use existing, absolute folders without links or junctions.".into());
        }
    }
    let mut roots = vec![s.root.canonicalize().map_err(err)?];
    for dir in [&s.destination, &s.backup] {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let path = dir.canonicalize().map_err(err)?;
        if roots
            .iter()
            .any(|r| r.starts_with(&path) || path.starts_with(r))
        {
            return Err(
                "Choose separate, non-overlapping source, destination and backup folders.".into(),
            );
        }
        roots.push(path);
    }
    if s.destination.as_os_str().is_empty() {
        return Err("Choose a destination.".into());
    }
    Ok(roots.into_iter().skip(1).collect())
}
fn relative(s: &Settings, e: &Entry) -> Result<PathBuf> {
    let rel = shoot::relative_name(s, e)?;
    if rel
        .components()
        .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err("Invalid source or destination path".into());
    }
    Ok(rel)
}
fn date(mut days: u64) -> String {
    let mut year = 1970;
    loop {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let len = if leap { 366 } else { 365 };
        if days >= len {
            days -= len;
            year += 1;
            continue;
        }
        for (m, n) in [31, len - 337, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
            .into_iter()
            .enumerate()
        {
            if days < n {
                return format!("{year:04}-{:02}-{:02}", m + 1, days + 1);
            }
            days -= n;
        }
    }
}
#[derive(Default)]
struct Report {
    transfer_root: Option<PathBuf>,
    requested: usize,
    stopped: bool,
    repair: Option<Box<storage::Review>>,
    receipts: Vec<Receipt>,
    recovered: Vec<(PathBuf, Id)>,
    lines: Vec<String>,
    checked: usize,
    eligible: bool,
}
impl Report {
    fn ready_for_review(&self) -> bool {
        self.transfer_root.is_some()
            && self.recovered.is_empty()
            && !self.stopped
            && self.lines.is_empty()
            && self.checked == self.requested
            && self.receipts.len() == self.requested
            && self.workflow_photos().next().is_some()
    }

    fn verified_inputs(&self) -> Result<Vec<(PathBuf, Id)>> {
        let root = self
            .transfer_root
            .as_ref()
            .ok_or("Missing transfer destination")?;
        let mut seen = std::collections::HashSet::new();
        let mut inputs = Vec::new();
        for (path, id) in self.workflow_sources() {
            if !decode::supported(path) {
                continue;
            }
            if !path.starts_with(root) || !seen.insert(path) {
                return Err(format!(
                    "Unexpected or duplicate import path • {}",
                    path.display()
                ));
            }
            inputs.push((path.clone(), *id));
        }
        Ok(inputs)
    }

    // Transfer records the primary copy first. A sidecar, backup, collision
    // or partial copy must never become another export source.
    fn workflow_sources(&self) -> impl Iterator<Item = &(PathBuf, Id)> {
        self.receipts
            .iter()
            .filter_map(|r| r.copies.first())
            .chain(&self.recovered)
    }
    fn workflow_photos(&self) -> impl Iterator<Item = &PathBuf> {
        self.workflow_sources()
            .map(|(p, _)| p)
            .filter(|p| decode::supported(p))
    }
}
// A partial backup is also a collision. Never award cleanup receipts for
// existing files, even if they compare byte for byte with the source.
fn collision(e: &Entry, rel: &Path, dirs: &[PathBuf], work: &Work) -> Result<Option<&'static str>> {
    let mut existing = 0;
    for dir in dirs {
        let out = dir.join(rel);
        if out.try_exists().map_err(err)? {
            if out.ancestors().any(library::is_link)
                || !out.is_file()
                || out.metadata().map_err(err)?.len() != e.id.2
                || !equal(&e.src, &out, work)?
            {
                return Ok(Some("Name conflict"));
            }
            existing += 1;
        }
    }
    Ok(if existing == 0 {
        None
    } else if existing == dirs.len() {
        Some("Already present • identical")
    } else {
        Some("Incomplete backup pair")
    })
}
fn select_new(s: &Settings, mut files: Vec<Entry>, work: &Work) -> Result<Vec<Entry>> {
    let dirs = targets(s)?;
    work.total.store(files.len(), Ordering::Relaxed);
    for e in &mut files {
        work.active()?;
        work.progress(&e.src);
        e.existing = collision(e, &relative(s, e)?, &dirs, work)?;
        e.selected = e.existing.is_none();
        work.tick();
    }
    Ok(files)
}
#[cfg(test)]
pub(crate) fn trial_import(root: PathBuf, destination: PathBuf) -> Vec<PathBuf> {
    let s = Settings {
        root,
        destination,
        ..Default::default()
    };
    let work = Work::default();
    let files = select_new(&s, scan(&s, &work).unwrap(), &work).unwrap();
    let n = files.len();
    let report = transfer(&s, files, &work).unwrap();
    assert_eq!(report.checked, n, "{:?}", report.lines);
    let mut paths = report.workflow_photos().cloned().collect::<Vec<_>>();
    paths.sort();
    paths
}
fn transfer(settings: &Settings, files: Vec<Entry>, work: &Work) -> Result<Report> {
    let dirs = targets(settings)?;
    let roots = drive::capture(&dirs)?;
    storage::capacity(&dirs, settings, &files, work)?;

    let mut report = Report {
        transfer_root: Some(dirs[0].clone()),
        requested: files.len(),
        ..Default::default()
    };
    let mut imports = crate::order::ImportTimes::default();
    work.total.store(files.len(), Ordering::Relaxed);
    for e in files {
        if report.checked == 0 {
            work.active()?;
        } else if work.active().is_err() {
            break;
        }
        work.progress(&e.src);
        let copies = (|| -> Result<_> {
            let rel = relative(settings, &e)?;
            let mut copies = vec![];
            if let Some(reason) = collision(&e, &rel, &dirs, work)? {
                return Err(format!("{reason} • skipped"));
            }
            for (root, dir) in roots.iter().zip(&dirs) {
                let out = dir.join(&rel);
                let id = copy_parts(root, &e, &out, work, None)?;
                copies.push((out, id));
            }
            check(&e.src, e.id)?;
            for (file, id) in &copies {
                check(file, *id)?;
            }
            Ok(copies)
        })();
        let interrupted = copies.is_err()
            && (!settings.root.is_dir() || roots.iter().any(|root| root.check().is_err()));
        match copies {
            Ok(copies) => {
                if let Some(packet) = settings.options(&e).1.packet() {
                    for (out, _) in &copies {
                        if let Err(why) = shoot::metadata(&e.src, out, &packet) {
                            report.lines.push(format!("{} • {why}", out.display()));
                        }
                    }
                }
                for (file, id) in &copies {
                    imports.verified(file, *id);
                }
                report.receipts.push(Receipt { entry: e, copies })
            }
            Err(msg) => report.lines.push(format!("{} • {msg}", e.src.display())),
        }
        report.checked += 1;
        work.tick();
        if interrupted {
            report.stopped = true;
            report.lines.insert(
                0,
                "Transfer stopped. Reconnect the original drives and check copies before retrying."
                    .into(),
            );
            imports.save();
            return Ok(report);
        }
    }
    imports.save();
    if work.active().is_err() {
        report.stopped = true;
        report.lines.insert(
            0,
            "Stopped • originals retained. Use Review all copies to check incomplete transfers."
                .into(),
        );
    } else {
        report.eligible = !report.receipts.is_empty() && card(&settings.root);
    }
    Ok(report)
}
#[cfg(windows)]
fn card(root: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    // DRIVE_REMOVABLE. Never allow a system, network or fixed volume.
    if !root.is_absolute() || root.parent().is_some() {
        return false;
    }
    let wide = root
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    (unsafe { GetDriveTypeW(wide.as_ptr()) == 2 })
        && root.join("DCIM").is_dir()
        && !library::is_link(&root.join("DCIM"))
}
#[cfg(not(windows))]
fn card(_: &Path) -> bool {
    false
}
fn verify(receipt: &Receipt, work: &Work) -> Result<()> {
    let e = &receipt.entry;
    check(&e.src, e.id)?;
    if receipt.copies.is_empty() {
        return Err("Missing verification".into());
    }
    for (out, id) in &receipt.copies {
        if id.0 == e.id.0 {
            return Err("Destination is on the source volume".into());
        }
        check(out, *id)?;
        if !equal(&e.src, out, work)? {
            return Err("Copy differs from source".into());
        }
        check(out, *id)?;
    }
    check(&e.src, e.id)
}
fn complete(files: &[Entry], receipts: &[Receipt]) -> bool {
    files.len() == receipts.len()
        && !files.is_empty()
        && files
            .iter()
            .zip(receipts)
            .all(|(a, b)| a.src == b.entry.src && a.id == b.entry.id)
}
// Check each directory once before cleanup; no original is removed during this pass.
fn protect_acr_bundles<'a>(paths: impl IntoIterator<Item = &'a Path>, work: &Work) -> Result<()> {
    let mut folders = HashMap::<PathBuf, std::collections::HashSet<String>>::new();
    for source in paths {
        work.active()?;
        if decode::extension(source) == "acr" {
            return Err("ACR files are protected from card cleanup.".into());
        }
        let parent = source.parent().ok_or("Missing source folder")?;
        if !folders.contains_key(parent) {
            let mut stems = std::collections::HashSet::new();
            for entry in fs::read_dir(parent).map_err(err)? {
                work.active()?;
                let path = entry.map_err(err)?.path();
                if decode::extension(&path) == "acr" {
                    stems.insert(path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase());
                }
            }
            folders.insert(parent.to_path_buf(), stems);
        }
        let stem = source.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        let name = source.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let nested = Path::new(&stem).file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        let stems = &folders[parent];
        if stems.contains(&stem) || stems.contains(&name)
            || (decode::extension(source) == "xmp" && stems.contains(&nested)) {
            return Err(format!("Related ACR sidecar prevents cleanup: {}", source.display()));
        }
    }
    Ok(())
}
fn cleanup(settings: &Settings, receipts: Vec<Receipt>, all: bool, work: &Work) -> Result<Report> {
    if !card(&settings.root) || receipts.is_empty() {
        return Err("An eligible removable card is required.".into());
    }
    protect_acr_bundles(receipts.iter().map(|r| r.entry.src.as_path()), work)?;
    if all
        && (!settings.all
            || !complete(
                &scan(
                    settings,
                    &Work {
                        stop: work.stop.clone(),
                        ..Default::default()
                    },
                )?,
                &receipts,
            ))
    {
        return Err("Card contents changed. No files removed.".into());
    }
    let dirs = targets(settings)?;
    let mut seen = std::collections::HashSet::new();
    for r in &receipts {
        let rel = relative(settings, &r.entry)?;
        if !seen.insert(&r.entry.src)
            || r.copies.len() != dirs.len()
            || !r
                .copies
                .iter()
                .zip(&dirs)
                .all(|((path, _), dir)| *path == dir.join(&rel))
        {
            return Err("Inconsistent transfer receipts. Nothing removed.".into());
        }
        if !r.entry.src.starts_with(&settings.root) {
            return Err("Source mismatch".into());
        }
        verify(r, work)?;
    }
    let mut removed = 0;
    for r in &receipts {
        let result = (|| -> Result<()> {
            work.active()?;
            // The first pass may have taken minutes. Recheck bytes again just before removal.
            if !card(&settings.root) {
                return Err("Card disconnected".into());
            }
            verify(r, work)?;
            work.active()?;
            fs::remove_file(&r.entry.src).map_err(err)
        })();
        if let Err(e) = result {
            return Err(format!("Stopped after {removed} removals • {e}"));
        }
        removed += 1;
        work.tick();
    }
    Ok(Report {
        checked: removed,
        lines: vec![format!(
            "{removed} verified originals removed. Folders and system directories retained."
        )],
        ..Default::default()
    })
}
// Bucket common sizes before exact streaming comparison. This avoids
// repeatedly opening every equal-sized RAW when a camera uses fixed blocks.
fn sample(path: &Path, len: u64) -> Result<u64> {
    use std::{
        hash::{DefaultHasher, Hasher},
        io::{Seek, SeekFrom},
    };
    let mut f = File::open(path).map_err(err)?;
    let mut h = DefaultHasher::new();
    let mut buf = [0; 4096];
    for start in [0, len / 2, len.saturating_sub(buf.len() as u64)] {
        f.seek(SeekFrom::Start(start)).map_err(err)?;
        let n = (len - start).min(buf.len() as u64) as usize;
        f.read_exact(&mut buf[..n]).map_err(err)?;
        h.write(&buf[..n]);
    }
    Ok(h.finish())
}
fn review(files: Vec<Entry>, work: &Work) -> Result<Report> {
    let mut report = Report::default();
    let mut by_size: HashMap<(u64, u64), Vec<PathBuf>> = HashMap::new();
    let mut counts = HashMap::<u64, usize>::new();
    for file in &files {
        *counts.entry(file.id.2).or_default() += 1;
    }
    for file in files {
        work.active()?;
        let path = file.src;
        if !decode::supported(&path) {
            continue;
        }
        if let Err(why) = decode::browse(&path, 224, &work.stop, &mut None) {
            work.active()?;
            report
                .lines
                .push(format!("Preview unavailable • {} • {why}", path.display()));
        }
        report.checked += 1;
        work.tick();
        if counts[&file.id.2] == 1 {
            continue;
        }
        let bucket = match sample(&path, file.id.2) {
            Ok(v) => v,
            Err(e) => {
                report
                    .lines
                    .push(format!("Could not compare {} • {e}", path.display()));
                continue;
            }
        };
        let candidates = by_size.entry((file.id.2, bucket)).or_default();
        let mut duplicate = false;
        for previous in candidates.iter() {
            match equal(&path, previous, work) {
                Ok(true) => {
                    report.lines.push(format!(
                        "Identical • {}  =  {}",
                        previous.display(),
                        path.display()
                    ));
                    duplicate = true;
                    break;
                }
                Ok(false) => {}
                Err(why) => {
                    work.active()?;
                    report
                        .lines
                        .push(format!("Could not compare {} • {why}", path.display()));
                    break;
                }
            }
        }
        if !duplicate {
            candidates.push(path);
        }
    }
    Ok(report)
}
// A background destination check never changes the user's selection.
#[derive(Clone, PartialEq)]
struct PreflightKey {
    settings: Settings,
    revision: u64,
}
struct Preflight {
    key: PreflightKey,
    work: Work,
    job: thread::JoinHandle<Result<Vec<Option<&'static str>>>>,
}
fn preflight(s: &Settings, files: &[Entry], work: &Work) -> Result<Vec<Option<&'static str>>> {
    let dirs = targets(s)?;
    work.total.store(files.len(), Ordering::Relaxed);
    files.iter().map(|e| {
        work.active()?;
        let result = collision(e, &relative(s, e)?, &dirs, work)?;
        work.tick();
        Ok(result)
    }).collect()
}
enum Outcome {
    #[cfg(windows)]
    DeviceFiles(wpd::Device, Vec<wpd::Object>, usize),
    Dates(Vec<Entry>),
    Preview(egui::ColorImage),
    Camera(PathBuf, Vec<Entry>),
    Files(Vec<Entry>),
    Report(Report),
}
type Job = thread::JoinHandle<Result<Outcome>>;
#[derive(Default)]
pub struct Dialog {
    #[cfg(windows)]
    arrival: arrival::Arrival,
    folders: Option<folders::Preview>,
    workflow_requested: bool,
    setup_page: bool,
    auto_review: bool,
    workflow_preset: Option<String>,
    workflow_names: Option<Result<Vec<String>>>,
    workflow_busy: bool,
    #[cfg(windows)]
    native: wpd::Native,
    presets: shoot::Presets,
    sheet: sheet::Sheet,
    camera: camera::Camera,
    tether_preview: Option<crate::colour::Preview>,
    display: crate::colour::Stamp,
    tethering: bool,
    pub defaults: Defaults,
    discovery: Option<thread::JoinHandle<Vec<PathBuf>>>,
    cards: Vec<PathBuf>,
    visible: bool,
    review: bool,
    settings: Settings,
    files: Vec<Entry>,
    thumbs: library::Thumbs,
    work: Work,
    job: Option<Job>,
    preflight: Option<Preflight>,
    files_revision: u64,
    preflight_done: Option<PreflightKey>,
    preflight_error: Option<String>,
    status: String,
    report: Option<Report>,
    clean: u8,
    confirmation: String,
}
impl Drop for Dialog {
    fn drop(&mut self) {
        speed::stop(&self.work.stop);
        if let Some(p) = &self.preflight { speed::stop(&p.work.stop); }
    }
}
impl crate::Browser {
    pub(crate) fn import_frame(&mut self, ctx: &egui::Context) {
        self.ingest.workflow_busy =
            self.desk.export_dialog.retained() || self.desk.export_dialog.busy();
        self.ingest.ui(ctx);
        if let Some(job) = self
            .ingest
            .take_review(&mut self.desk.export_dialog, &self.desk.output_defaults)
        {
            self.desk.export_job = Some(job);
            self.show_import_review();
            self.ingest.reset();
            ctx.request_repaint();
        }
    }
}
impl Dialog {
    fn take_review(
        &mut self,
        dialog: &mut crate::output::Dialog,
        defaults: &crate::output::Defaults,
    ) -> Option<(PathBuf, Vec<PathBuf>, crate::develop::Recipe)> {
        if !std::mem::take(&mut self.workflow_requested) || self.job.is_some() || self.clean != 0 {
            return None;
        }
        if self.workflow_busy || dialog.retained() || dialog.busy() {
            self.status = "Finish the earlier export, then open Workflow manually.".into();
            return None;
        }
        let report = self.report.as_ref()?;
        let destination = report.transfer_root.as_ref()?;
        let inputs = match report.verified_inputs() {
            Ok(inputs) => inputs,
            Err(e) => {
                self.status = e;
                return None;
            }
        };
        let (first, _) = inputs.first()?;
        let first = first.clone();
        let recipe = match crate::develop::saved_recipe(&first) {
            Ok(recipe) => recipe,
            Err(e) => {
                self.status = format!(
                    "Cannot open {}. Check the import destination and retry. {e}",
                    crate::name(&first)
                );
                return None;
            }
        };
        dialog.open_browser(defaults);
        if let Err(e) =
            dialog.imported_workflow(destination, inputs, self.workflow_preset.as_deref())
        {
            self.workflow_names = Some(crate::output::Dialog::workflow_names());
            self.status = format!("{e}. Choose a workflow and retry. Verified copies are kept.");
            return None;
        }
        Some((
            first,
            report.workflow_photos().skip(1).cloned().collect(),
            recipe,
        ))
    }

    pub(crate) fn test_sheet(&mut self, paths: Vec<PathBuf>) {
        self.defaults.discover = false;
        self.open(false);
        self.auto_review = std::env::var_os("GRAINSTRIDE_IMPORT_REVIEW_TEST").is_some();
        self.settings.root = paths[0].parent().unwrap().to_path_buf();
        if self.auto_review
            && let Some(home) = std::env::var_os("GRAINSTRIDE_DATA_HOME")
        {
            // Exercise the populated footer and both destination panels in smoke mode.
            self.settings.destination = Path::new(&home).join("Primary");
            self.settings.backup = Path::new(&home).join("Backup");
        }
        let files = paths
            .into_iter()
            .map(|src| Entry {
                id: identity(&src).expect("sample identity"),
                src,
                capture: Default::default(),
                selected: true,
                day: None,
                existing: None,
            })
            .collect();
        self.run("Reading capture data", move |w| shoot::enrich(files, &w));
        if self.auto_review && std::env::var_os("FASTBRIDGE_IMPORT_TREE_TEST").is_some() {
            self.settings.by_date = true;
            self.folders = Some(Default::default());
        }
    }
    pub(crate) fn sheet_capture_ready(&mut self, ctx: &egui::Context) -> bool {
        if self.job.is_some() || self.thumbs.busy() {
            return false;
        }
        assert!(!self.files.is_empty(), "Import test: {}", self.status);
        for entry in &self.files {
            if decode::supported(&entry.src) {
                match self.thumbs.get(&entry.src) {
                    None => {
                        // Compact smoke fixtures have off-screen tiles. Load them only in this test.
                        self.thumbs.request(ctx, entry.src.clone(), None);
                        return false;
                    }
                    Some(Err(e)) => {
                        panic!("Import preview failed for {}: {e}", crate::name(&entry.src))
                    }
                    Some(Ok(_)) => (),
                }
            }
        }
        true
    }
    pub fn visible(&self) -> bool {
        self.visible
    }
    pub fn open(&mut self, review: bool) {
        if self.job.is_none() {
            self.reset();
            if !review {
                self.sheet.enabled = true;
                self.presets.load();
                self.settings.destination = self.defaults.destination.clone();
                self.settings.backup = self.defaults.backup.clone();
                self.settings.prefix = self.defaults.prefix.clone();
                self.settings.by_date = self.defaults.by_date;
                if self.defaults.discover {
                    self.discovery = Some(thread::spawn(discover));
                    #[cfg(windows)]
                    self.native.refresh();
                }
            }
            self.visible = true;
            self.review = review;
        }
    }
    fn reset(&mut self) {
        #[cfg(windows)]
        let arrival = std::mem::take(&mut self.arrival);
        let defaults = std::mem::take(&mut self.defaults);
        *self = Self::default();
        self.defaults = defaults;
        #[cfg(windows)]
        {
            self.arrival = arrival;
        }
    }
    #[cfg(not(windows))]
    pub(crate) fn arrivals(&mut self, _: &egui::Context, _: bool) {}
    fn run(&mut self, title: &str, job: impl FnOnce(Work) -> Result<Outcome> + Send + 'static) {
        self.folders = None;
        self.tethering = false;
        self.tether_preview = None;
        self.status = title.to_string();
        self.report = None;
        self.clean = 0;
        self.confirmation.clear();
        self.work = Work::default();
        let work = self.work.clone();
        self.job = Some(thread::spawn(move || job(work)));
    }
    pub(crate) fn wants_review(&self) -> bool {
        self.workflow_requested
    }
    pub(crate) fn running(&self) -> bool {
        self.job.is_some()
    }
    pub(crate) fn detach_ready(&self) -> bool {
        self.running() && self.status == "Copying and verifying"
    }
    pub(crate) fn transfer_watcher(&mut self, other: &mut Self) {
        #[cfg(windows)]
        std::mem::swap(&mut self.arrival, &mut other.arrival);
        #[cfg(not(windows))]
        let _ = other;
    }
    pub(crate) fn detach(&mut self) {
        #[cfg(windows)]
        {
            self.arrival = Default::default();
        }
        self.thumbs.clear();
        self.sheet = Default::default();
        #[cfg(windows)]
        {
            self.native = Default::default();
        }
    }
    pub(crate) fn row(&self) -> crate::activity::Row {
        let total = self.work.total.load(Ordering::Relaxed);
        let done = self.work.count.load(Ordering::Relaxed);
        let paused = self.work.paused.load(Ordering::Acquire);
        let finished = !self.running();
        let failed = finished
            && self
                .report
                .as_ref()
                .is_none_or(|r| r.stopped || !r.lines.is_empty());
        let detail = if finished {
            self.status.clone()
        } else {
            let step = if paused {
                "Paused"
            } else if speed::cancelled(&self.work.stop) {
                "Stopping"
            } else {
                "Copying and verifying"
            };
            format!(
                "{step} · {done} / {total}  {}",
                self.work.current.lock().unwrap()
            )
        };
        crate::activity::Row {
            label: format!("Import · {}", crate::name(&self.settings.destination)),
            detail,
            progress: (total > 0).then(|| (done as f32 / total as f32).min(1.)),
            paused,
            failed,
            finished,
            queued: false,
            can_pause: !finished && !speed::cancelled(&self.work.stop),
        }
    }
    pub(crate) fn control(&mut self, action: crate::activity::Action) {
        use crate::activity::Action;
        match action {
            Action::Stop => speed::stop(&self.work.stop),
            Action::Pause => self.work.paused.store(true, Ordering::Release),
            Action::Resume => self.work.paused.store(false, Ordering::Release),
            _ => {}
        }
    }
    pub(crate) fn poll_background(&mut self, ctx: &egui::Context) {
        if !self.visible {
            return;
        }
        #[cfg(windows)]
        self.native.poll(ctx);
        if self.display.changed() {
            self.thumbs.clear();
        }
        if self.discovery.as_ref().is_some_and(|job| job.is_finished()) {
            self.cards = self.discovery.take().unwrap().join().unwrap_or_default();
        } else if self.discovery.is_some() {
            ctx.request_repaint_after(Duration::from_millis(180));
        }
        if self.job.as_ref().is_some_and(|job| job.is_finished()) {
            self.tether_preview = None;
            self.tethering = false;
            match self
                .job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Worker stopped".into()))
            {
                Ok(Outcome::Dates(files)) => {
                    self.setup_page = false;
                    self.settings.template.capture = true;
                    self.presets.dates(&files, &mut self.settings);
                    self.sheet.enabled = true;
                    self.sheet.sort(&files, &self.settings);
                    self.status = "Using capture dates with file date fallback".into();
                    self.files = files;
                    self.files_revision = self.files_revision.wrapping_add(1);
                }
                Ok(Outcome::Preview(image)) => {
                    self.sheet.preview(ctx, image);
                    self.status.clear();
                }
                #[cfg(windows)]
                Ok(Outcome::DeviceFiles(device, items, omitted)) => {
                    self.status = format!(
                        "{} supported items • {omitted} other or unavailable objects",
                        items.len()
                    );
                    self.native.selected = Some(device);
                    self.native.thumbnails = Default::default();
                    self.files.clear();
                    self.files_revision = self.files_revision.wrapping_add(1);
                    self.thumbs.clear();
                    self.settings.root.clear();
                    self.setup_page = false;
                    self.native.items = items;
                    self.native.omitted = omitted;
                }
                Ok(Outcome::Camera(root, files)) => {
                    self.setup_page = false;
                    #[cfg(windows)]
                    {
                        self.native = Default::default();
                    }
                    self.settings.root = root;
                    self.settings.all = false;
                    self.thumbs.clear();
                    self.sheet.enabled = true;
                    self.sheet.sort(&files, &self.settings);
                    self.presets.loaded = false;
                    self.status = format!("{} staged files • originals kept", files.len());
                    self.files = files;
                    self.files_revision = self.files_revision.wrapping_add(1);
                }
                Ok(Outcome::Files(files)) => {
                    self.setup_page = false;
                    self.sheet.sort(&files, &self.settings);
                    let skipped = files.iter().filter(|e| e.existing.is_some()).count();
                    self.status = if skipped > 0 {
                        format!("{skipped} existing paths excluded")
                    } else {
                        format!("{} files found", files.len())
                    };
                    self.files = files;
                    self.files_revision = self.files_revision.wrapping_add(1);
                }
                Ok(Outcome::Report(report)) => {
                    // The configuration is frozen while a transfer is running.
                    // Never defer an automatic switch until a later frame or job.
                    if self.auto_review
                        && !speed::cancelled(&self.work.stop)
                        && report.ready_for_review()
                    {
                        self.workflow_requested = true;
                    }
                    self.status = if self.review {
                        format!(
                            "{} previews checked • {} findings",
                            report.checked,
                            report.lines.len()
                        )
                    } else if report.repair.is_some() {
                        format!("{} checked • no files written", report.checked)
                    } else if report.receipts.is_empty() {
                        format!("{} files processed", report.checked)
                    } else {
                        format!(
                            "{} verified • {} notices",
                            report.receipts.len(),
                            report.lines.len()
                        )
                    };
                    self.report = Some(report);
                }
                Err(e) => {
                    self.status = if self.status == "Copying and verifying" {
                        format!(
                            "{e} • Completed copies remain. Check interrupted copies before retrying."
                        )
                    } else {
                        e
                    }
                }
            }
        }
    }
    pub fn ui(&mut self, ctx: &egui::Context) {
        if !self.visible {
            return;
        }
        self.poll_background(ctx);
        if self.job.is_some() {
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose)
            }
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        let modal = egui::Modal::new("grainstride_ingest".into()).show(ctx, |ui| {
            let screen = ctx.screen_rect().size();
            for (kind, min) in [(egui::TextStyle::Small, 13.),(egui::TextStyle::Body,15.),(egui::TextStyle::Button,15.),(egui::TextStyle::Heading,19.)] {
                if let Some(font) = ui.style_mut().text_styles.get_mut(&kind) { font.size = font.size.max(min); }
            }
            ui.spacing_mut().interact_size.y = 25.;
            let columns = !self.review && self.report.is_none() && self.job.is_none()
                && columns::fits(screen);
            let short = columns && screen.y < 500.;
            ui.set_width(if columns { (screen.x - 28.).min(1680.) } else { (screen.x - 60.).clamp(240., 790.) });
            ui.set_max_height((screen.y - if short { 28. } else { 56. }).clamp(240., 840.));
            if !short { ui.heading(if self.review {
                "Check duplicates and previews"
            } else {
                "Import photos"
            }); }
            if self.job.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!(
                        "{} • {}",
                        self.status,
                        self.work.count.load(Ordering::Relaxed)
                    ));
                    if ui.button("Stop").clicked() {
                        speed::stop(&self.work.stop);
        if let Some(p) = &self.preflight { speed::stop(&p.work.stop); }
                    }
                });
                if self.tethering {
                    ui.small("Use the camera shutter. Wait until your last frame appears before stopping. Inspect any interrupted download in the staging folder.");
                    let (label,pixels)={
                        let mut live=self.work.live.lock().unwrap();
                        (live.label.clone(),live.frame.take())
                    };
                    if let Some(frame)=pixels{
                        self.tether_preview=Some(crate::colour::Preview::new(ctx,"tether_preview",frame));
                    } else if label.starts_with("Preview unavailable"){
                        self.tether_preview=None;
                    }
                    ui.label(label);
                    if let Some(preview)=&mut self.tether_preview{
                        let image=preview.get();
                        let area=egui::vec2(ui.available_width(),(ctx.screen_rect().height()-245.).clamp(120.,570.));
                        ui.add(egui::Image::new(image).fit_to_exact_size(area).maintain_aspect_ratio(true));
                    }
                }
                let total = self.work.total.load(Ordering::Relaxed);
                if total > 0 {
                    let done = self.work.count.load(Ordering::Relaxed);
                    ui.add(
                        egui::ProgressBar::new(done as f32 / total as f32)
                            .text(format!("{done} of {total} files")),
                    );
                    ui.add(egui::Label::new(self.work.current.lock().unwrap().clone()).truncate());
                }
                return;
            }
            let mut ready = None;
            if !columns {
                self.folders = None;
            }
            if columns {
                self.import_columns(ui, &mut ready);
            } else {
                let actions = !self.review && self.report.is_none() && (!self.files.is_empty() || self.camera_selected());
                let compact = actions && ctx.screen_rect().height() < 850.;
                if compact {
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut self.setup_page, true, "Source & destinations");
                        ui.selectable_value(&mut self.setup_page, false, "Choose files");
                        let root = self.settings.root.display().to_string();
                        ui.add(egui::Label::new(&root).truncate()).on_hover_text(root);
                    });
                }
                let reserve = if self.report.is_some() {
                    132.
                } else if !actions || (compact && self.setup_page) {
                    170.
                } else if ui.available_width() < 520. {
                    if self.auto_review { 274. } else { 228. }
                } else if self.auto_review { 226. } else { 198. };
                egui::ScrollArea::vertical()
                    .id_salt(("import_options", compact, self.setup_page, self.report.is_some()))
                    .max_height((ctx.screen_rect().height() - reserve - if compact { 22. } else { 0. }).clamp(90., 720.))
                    .show(ui, |ui| {
                        if self.report.is_some() {
                            self.results(ui)
                        } else {
                            if !compact || self.setup_page {
                                self.source_options(ui, false);
                            }
                            #[cfg(windows)]
                            if self.job.is_none() && self.camera_selected() && (!compact || !self.setup_page) {
                                if compact {folder(ui,"Copy to…",&mut self.settings.destination);}
                                self.native.grid(ui);
                            }
                            if self.job.is_none() && !self.files.is_empty() && (!compact || !self.setup_page) {
                                self.choose_files(ui, &mut ready, compact, false, None);
                            }
                        }
                    });
            }
            if self.job.is_some() {
                return;
            }
            #[cfg(windows)]
            if self.camera_selected() && self.report.is_none() {
                self.camera_actions(ui);
                if self.job.is_some() {return;}
            }
            if let Some(needs_dates) = ready {
                let n = self.selection_summary(ui);
                if columns {
                    import_actions(ui, |ui| self.transfer_actions(ui, n, needs_dates, columns));
                } else {
                    ui.horizontal_wrapped(|ui| self.transfer_actions(ui, n, needs_dates, columns));
                }
                if self.job.is_some() {
                    return;
                }
            }
            ui.horizontal(|ui| {
                if ui.button("Close").clicked() {
                    self.visible = false
                }
                if self.report.is_some() && ui.button("Back").clicked() {
                    let preview=self.report.as_ref().is_some_and(|r|r.repair.is_some());
                    self.report = None;
                    self.clean = 0;
                    self.confirmation.clear();
                    if !preview {
                        self.files.clear();
                        self.files_revision = self.files_revision.wrapping_add(1);
                    }
                    self.thumbs.clear();
                    self.status.clear()
                }
                ui.add(egui::Label::new(&self.status).truncate()).on_hover_text(&self.status);
            });
        });
        self.update_preflight(ctx);
        if self.job.is_none() && (modal.should_close() || !self.visible) {
            self.reset()
        }
    }
    fn update_preflight(&mut self, ctx: &egui::Context) {
        let eligible = self.visible && !self.review && self.report.is_none()
            && self.job.is_none() && !self.files.is_empty()
            && !self.settings.destination.as_os_str().is_empty()
            && (self.presets.loaded || !(self.settings.match_models
                || self.settings.template.capture || self.settings.prefix.contains("{camera}")));
        let key = eligible.then(|| PreflightKey { settings: self.settings.clone(), revision: self.files_revision });
        if key.is_none() { self.preflight_error = None; }
        if self.preflight.as_ref().is_some_and(|p| Some(&p.key) != key.as_ref()) {
            if let Some(p) = self.preflight.take() { speed::stop(&p.work.stop); }
        }
        if self.preflight_done.as_ref() != key.as_ref() {
            self.preflight_done = None;
        }
        if self.preflight.as_ref().is_some_and(|p| p.job.is_finished()) {
            let p = self.preflight.take().unwrap();
            self.preflight_done = Some(p.key);
            match p.job.join().unwrap_or_else(|_| Err("Destination check stopped".into())) {
                Ok(results) => {
                    for (entry, existing) in self.files.iter_mut().zip(results) { entry.existing = existing; }
                    self.preflight_error = None;
                }
                Err(e) => self.preflight_error = Some(e),
            }
        }
        if let Some(key) = key && self.preflight.is_none() && self.preflight_done.as_ref() != Some(&key) {
            for e in &mut self.files { e.existing = None; }
            self.preflight_error = None;
            let work = Work::default();
            let worker = work.clone();
            let settings = self.settings.clone();
            let files = self.files.clone();
            self.preflight = Some(Preflight { key, work, job: thread::spawn(move || preflight(&settings, &files, &worker)) });
        }
        if self.preflight.is_some() { ctx.request_repaint_after(Duration::from_millis(150)); }
    }
    fn camera_selected(&self) -> bool {
        #[cfg(windows)]
        {
            self.native.selected.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
    fn source_options(&mut self, ui: &mut egui::Ui, columns: bool) {
        let mut reset = false;
        if self.review {
            ui.small("Read-only scan including subfolders. A failed preview may indicate unsupported encoding or corruption.");
        } else {
            if !columns {
                ui.small("Copy and verify • Originals stay on your card. Existing paths are never overwritten.");
                ui.separator();
            }
            ui.horizontal_wrapped(|ui| {
                if !columns {
                    ui.strong("1   Source");
                }
                for card in &self.cards {
                    if ui
                        .selectable_label(self.settings.root == *card, card.display().to_string())
                        .clicked()
                    {
                        self.settings.root = card.clone();
                        reset = true;
                    }
                }
                if self.discovery.is_some() {
                    ui.spinner();
                    ui.small("Looking for cards…");
                } else if ui.button("Refresh devices").clicked() {
                    #[cfg(windows)]
                    self.native.refresh();
                    self.discovery = Some(thread::spawn(discover));
                }
            });
        }
        #[cfg(windows)]
        if !self.review && self.wpd_ui(ui) {
            return;
        }
        if !self.review && self.camera_ui(ui) {
            return;
        }
        reset |= folder(
            ui,
            if self.review {
                "Browse…"
            } else {
                "Choose folder…"
            },
            &mut self.settings.root,
        );
        if !self.review
            && (!columns || !self.settings.root.as_os_str().is_empty() || self.settings.all)
        {
            reset |= ui
                .checkbox(&mut self.settings.all, "Include all file types")
                .on_hover_text("Also include videos and other files in the source folder")
                .changed();
            ui.small("Select matching XMP files to keep edits.");
            if !columns {
                ui.separator();
                ui.strong("2   Save to");
                self.destinations(ui);
            }
        }
        if reset {
            #[cfg(windows)]
            self.native.clear_selection();
            self.presets.loaded = false;
            self.files.clear();
            self.files_revision = self.files_revision.wrapping_add(1);
            self.thumbs.clear();
            self.status.clear()
        }
        if self.camera_selected() || (columns && self.settings.root.as_os_str().is_empty()) {
            return;
        }
        if ui
            .add_enabled(
                !self.settings.root.as_os_str().is_empty(),
                egui::Button::new(if self.review {
                    "Check folder"
                } else if self.files.is_empty() {
                    "Scan source"
                } else {
                    "Rescan"
                }),
            )
            .clicked()
            || (reset
                && !self.review
                && self.defaults.auto_scan
                && !self.settings.root.as_os_str().is_empty())
        {
            self.files.clear();
            self.files_revision = self.files_revision.wrapping_add(1);
            self.thumbs.clear();
            let s = self.settings.clone();
            self.presets.loaded = false;
            let audit = self.review;
            self.run(
                if audit {
                    "Checking files"
                } else {
                    "Scanning source"
                },
                move |work| {
                    let files = scan(&s, &work)?;
                    work.count.store(0, Ordering::Relaxed);
                    if audit {
                        review(files, &work).map(Outcome::Report)
                    } else {
                        Ok(Outcome::Files(files))
                    }
                },
            );
        }
    }

    fn destinations(&mut self, ui: &mut egui::Ui) {
        let mut replan = false;
        replan |= folder(ui, "Copy to…", &mut self.settings.destination);
        if !self.settings.destination.as_os_str().is_empty()
            && ui.link("Show destination in file manager").clicked()
            && let Err(e) = crate::context::reveal(&self.settings.destination)
        {
            self.status = format!("Could not show destination: {e}");
        }
        replan |= folder(ui, "Back up to…", &mut self.settings.backup);
        if !self.settings.backup.as_os_str().is_empty()
            && ui.button("Remove second destination").clicked()
        {
            self.settings.backup.clear();
            replan = true;
        }
        if self.settings.destination.as_os_str().is_empty() && !self.review {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Filename prefix");
            replan |= ui.add(egui::TextEdit::singleline(&mut self.settings.prefix).desired_width(140.)).changed();
            replan |= ui.checkbox(&mut self.settings.by_date,"Date folders")
            .on_hover_text("Matching XMP sidecars use the photo’s date. RAW takes priority over a same-name JPEG.").changed();
        });
        replan |= self.presets.ui(ui, &mut self.settings, &mut self.status);
        if self.settings.by_date {
            ui.small("Dates come from files until capture dates are loaded.");
        }
        if replan {
            self.sheet.sort(&self.files, &self.settings);
            for file in &mut self.files {
                file.existing = None;
            }
        }
    }

    fn review_copies(&self, ui: &mut egui::Ui) -> Option<bool> {
        if self.settings.destination.as_os_str().is_empty() {
            return None;
        }
        let all = ui.button("Review all copies…")
            .on_hover_text("Compare every listed file, including unchecked rows, before deciding whether to repair.")
            .clicked();
        let selected = ui
            .add_enabled(
                self.files.iter().any(|e| e.selected),
                egui::Button::new("Review selected copies…"),
            )
            .clicked();
        (all || selected).then_some(selected)
    }

    fn choose_files(
        &mut self,
        ui: &mut egui::Ui,
        ready: &mut Option<bool>,
        compact: bool,
        columns: bool,
        mut repair: Option<bool>,
    ) {
        if compact {
            if folder(ui, "Destination\u{2026}", &mut self.settings.destination) {
                for file in &mut self.files {
                    file.existing = None;
                }
                self.sheet.sort(&self.files, &self.settings);
            }
            if !self.settings.backup.as_os_str().is_empty() {
                let backup = format!("Second copy: {}", self.settings.backup.display());
                ui.add(egui::Label::new(&backup).truncate())
                    .on_hover_text(backup);
            }
        } else if !columns {
            ui.separator();
            ui.strong("3   Choose files");
        }
        if let Some(summary) = self.presets.summary(&self.settings) {
            ui.add(egui::Label::new(&summary).truncate())
                .on_hover_text(&summary);
        }
        if self.preflight.is_some() {
            ui.small("Checking destination for existing files…");
        } else if let Some(error) = &self.preflight_error {
            ui.small(format!("Destination check: {error}"));
        } else {
            let duplicates = self.files.iter().filter(|e| e.existing == Some("Already present • identical")).count();
            if duplicates > 0 { ui.small(format!("{duplicates} identical files already at the destination")); }
        }
        let mut preflight = false;
        let mut read = false;
        ui.horizontal_wrapped(|ui|{
            ui.selectable_value(&mut self.sheet.enabled,false,"List");
            ui.selectable_value(&mut self.sheet.enabled,true,"Contact sheet");
            read=ui.button(if columns && ui.max_rect().width() < 405. { "Read dates" } else { "Read shoot dates" }).on_hover_text("Load EXIF dates and camera models. Group the contact sheet by capture time and gaps between shoots.").clicked();
            if columns && self.sheet.enabled {
                self.sheet.size_control(ui);
            }
            if !columns {
                repair = self.review_copies(ui);
            }
        });
        if read {
            let files = self.files.clone();
            self.run("Reading capture data", move |w| shoot::enrich(files, &w));
            return;
        }
        let needs_dates = !self.presets.loaded
            && (self.settings.match_models
                || self.settings.template.capture
                || self.settings.prefix.contains("{camera}"));
        if needs_dates {
            ui.small("Read shoot dates before using this template.");
        }
        if let Some(selected_only) = repair
            && !needs_dates
        {
            let files = self
                .files
                .iter()
                .filter(|e| !selected_only || e.selected)
                .cloned()
                .collect();
            let settings = self.settings.clone();
            self.run("Reviewing copies", move |w| {
                storage::review(&settings, files, &w)
            });
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (text, state) in [("Select all", true), ("Select none", false)] {
                if ui.button(text).clicked() {
                    for e in &mut self.files {
                        e.selected = state
                    }
                }
            }
            if ui.button("Invert").clicked() {
                for e in &mut self.files {e.selected = !e.selected}
            }
            preflight=ui.add_enabled(!self.settings.destination.as_os_str().is_empty(),egui::Button::new(if columns && ui.max_rect().width() < 430. { "New only" } else { "Select only new files" }))
                .on_hover_text("Check all destination paths and compare matching files. Replaces your selection.").clicked();
        });
        if preflight && !needs_dates {
            let files = self.files.clone();
            let s = self.settings.clone();
            self.run("Checking destinations", move |work| {
                select_new(&s, files, &work).map(Outcome::Files)
            });
            return;
        }
        self.thumbs.poll(ui.ctx());
        if self.sheet.enabled {
            self.contact(ui, columns);
            if self.job.is_some() {
                return;
            }
        } else {
            egui::ScrollArea::vertical()
                .id_salt("import_files")
                .max_height(if columns {
                    ui.available_height().clamp(120., 760.)
                } else {
                    280.
                })
                .show_rows(ui, 46., self.files.len(), |ui, range| {
                    for i in range {
                        let e = &mut self.files[i];
                        ui.horizontal(|ui| {
                            ui.set_height(46.);
                            ui.checkbox(&mut e.selected, "");
                            if decode::supported(&e.src) {
                                if let Some(Ok(tile)) = self.thumbs.get(&e.src) {
                                    ui.add(
                                        egui::Image::new(tile)
                                            .fit_to_exact_size(egui::vec2(54., 42.))
                                            .maintain_aspect_ratio(true),
                                    );
                                } else {
                                    self.thumbs.request(ui.ctx(), e.src.clone(), None);
                                    ui.add_space(54.);
                                }
                            }
                            let rel = e.src.strip_prefix(&self.settings.root).unwrap_or(&e.src);
                            ui.small(size(e.id.2));
                            if let Some(reason) = e.existing {
                                ui.small(reason);
                            }
                            ui.add(egui::Label::new(rel.to_string_lossy()).truncate())
                                .on_hover_text(e.src.display().to_string());
                        });
                    }
                });
        }
        *ready = Some(needs_dates);
    }

    fn selection_summary(&self, ui: &mut egui::Ui) -> usize {
        let (n, bytes) = self
            .files
            .iter()
            .filter(|e| e.selected)
            .fold((0usize, 0u64), |(n, b), e| {
                (n + 1, b.saturating_add(e.id.2))
            });
        let copies = if self.settings.backup.as_os_str().is_empty() {
            "One copy"
        } else {
            "Two copies"
        };
        ui.separator();
        ui.strong(format!(
            "{n} of {} selected  •  {} per destination  •  {copies}  •  Originals kept",
            self.files.len(),
            size(bytes)
        ));
        if !self.settings.destination.as_os_str().is_empty()
            && let Some(file) = self.files.iter().find(|e| e.selected)
        {
            match relative(&self.settings, file) {
                Ok(rel) => {
                    let example = self.settings.destination.join(rel);
                    path_preview(ui, "First target   ", &example, false);
                }
                Err(e) => {
                    ui.colored_label(ui.visuals().warn_fg_color, e);
                }
            }
        }
        n
    }

    fn transfer_actions(&mut self, ui: &mut egui::Ui, n: usize, needs_dates: bool, columns: bool) {
        let destination_missing = self.settings.destination.as_os_str().is_empty();
        if ui
            .add_enabled(
                !needs_dates && n > 0 && !destination_missing,
                egui::Button::new(if n == 1 {
                    "Import 1 file".to_owned()
                } else {
                    format!("Import {n} files")
                })
                .min_size(egui::vec2(125., 29.))
                .fill(ui.visuals().selection.bg_fill),
            )
            .on_disabled_hover_text(if destination_missing {
                "Choose a destination first"
            } else if needs_dates {
                "Read shoot dates before using this template"
            } else {
                "Select at least one file"
            })
            .clicked()
        {
            let files = self.files.iter().filter(|e| e.selected).cloned().collect();
            let s = self.settings.clone();
            self.thumbs.clear();
            self.run("Copying and verifying", move |w| {
                transfer(&s, files, &w).map(Outcome::Report)
            });
            return;
        }
        if destination_missing {
            ui.strong("Choose a destination first");
        } else if n == 0 {
            ui.strong("Select files to import");
        }
        if ui
            .checkbox(&mut self.auto_review, "Review in Workflow")
            .on_hover_text(
                "Only new verified photos. Review before running. Originals stay on the card.",
            )
            .changed()
            && self.auto_review
        {
            self.workflow_preset = None;
            self.workflow_names = Some(crate::output::Dialog::workflow_names());
        } else if !self.auto_review {
            self.workflow_preset = None;
        }
        if self.auto_review {
            Self::workflow_picker(ui, &mut self.workflow_preset, &mut self.workflow_names);
            if !columns {
                ui.small(
                    "Only new verified photos. Review before running. Originals stay on the card.",
                );
            }
            if self.workflow_busy {
                ui.small("An earlier export is open. If still open when copying finishes, review manually.");
            }
        }
    }
    fn workflow_picker(
        ui: &mut egui::Ui,
        preset: &mut Option<String>,
        names: &mut Option<Result<Vec<String>>>,
    ) {
        let title = preset.as_ref().map_or_else(
            || "Default export".to_string(),
            |name| format!("Saved: {name}"),
        );
        egui::ComboBox::from_id_salt("after_import_workflow")
            .width(ui.available_width().clamp(100., 250.))
            .truncate()
            .selected_text(&title)
            .show_ui(ui, |ui| {
                ui.selectable_value(preset, None, "Default export");
                if let Ok(list) = names.get_or_insert_with(crate::output::Dialog::workflow_names) {
                    for name in list.iter() {
                        ui.selectable_value(preset, Some(name.clone()), format!("Saved: {name}"));
                    }
                }
            })
            .response
            .on_hover_text(title);
        if ui.small_button("Refresh workflows").clicked() {
            *names = Some(crate::output::Dialog::workflow_names());
        }
        if let Some(Err(e)) = names {
            ui.colored_label(ui.visuals().warn_fg_color, e.as_str());
        }
    }
    fn results(&mut self, ui: &mut egui::Ui) {
        let r = self.report.as_ref().unwrap();
        if !self.settings.root.as_os_str().is_empty() {
            path_preview(ui, "Source · ", &self.settings.root, false);
        }
        if !self.review {
            path_preview(ui, "Destination · ", &self.settings.destination, false);
            if !self.settings.backup.as_os_str().is_empty() {
                path_preview(ui, "Second copy · ", &self.settings.backup, false);
            }
        }
        if !r.lines.is_empty() {
            egui::ScrollArea::vertical()
                .id_salt("report")
                .max_height((ui.ctx().screen_rect().height() - 390.).clamp(54., 150.))
                .show_rows(ui, 22., r.lines.len(), |ui, range| {
                    for i in range {
                        ui.add(egui::Label::new(&r.lines[i]).truncate())
                            .on_hover_text(&r.lines[i]);
                    }
                });
        }
        if self.review {
            if ui.button("Retry folder scan").clicked() {
                let s = self.settings.clone();
                self.run("Checking files", move |work| {
                    let files = scan(&s, &work)?;
                    work.count.store(0, Ordering::Relaxed);
                    review(files, &work).map(Outcome::Report)
                })
            }
            return;
        }
        if let Some(review) = &r.repair {
            ui.strong(format!(
                "{} proposed writes • {} total",
                review.writes,
                size(review.total)
            ));
            ui.small("Repairs keep originals and partial files. Back returns to your selection. Recovered files are separate and never authorize card cleanup.");
            if ui
                .add_enabled(
                    review.writes > 0,
                    egui::Button::new("Confirm reviewed repairs"),
                )
                .clicked()
            {
                let plan = self.report.take().unwrap().repair.unwrap();
                let settings = self.settings.clone();
                self.run("Repairing reviewed copies", move |w| {
                    plan.confirm(&settings, &w)
                });
            }
            return;
        }
        let n = r.receipts.len();
        let recovered = !r.recovered.is_empty();
        if n == 0 && !recovered {
            return;
        }
        if recovered {
            ui.label(format!(
                "Verified photos from repairs: {}. Card originals will be kept.",
                r.recovered.len()
            ));
        } else {
            ui.label("Originals retained. Close to finish.");
        }
        if !recovered && self.auto_review && !r.ready_for_review() {
            ui.small("Automatic dry run skipped. Review any notices before continuing.");
        }
        if r.workflow_photos().next().is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Workflow");
                Self::workflow_picker(ui, &mut self.workflow_preset, &mut self.workflow_names);
            });
            let missing = matches!((&self.workflow_preset, &self.workflow_names),
                (Some(title), Some(Ok(list))) if !list.contains(title));
            if missing {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Workflow unavailable. Choose a replacement above.",
                );
            }
            if ui
                .add_enabled(
                    !missing && !self.workflow_busy && self.clean == 0,
                    egui::Button::new(if recovered {
                        "Dry run repaired photos…"
                    } else {
                        "Dry run imported photos…"
                    }),
                )
                .on_hover_text("Use verified primary copies only. Nothing runs until you review the dry run and choose Run.")
                .on_disabled_hover_text(if missing { "Choose an available workflow." } else { "Keep originals selected and finish or dismiss any earlier exports." })
                .clicked()
            {
                self.workflow_requested = true;
                return;
            }
        }
        if recovered {
            return;
        }
        if !r.eligible
            || r.receipts
                .iter()
                .any(|r| r.copies.iter().any(|(_, id)| id.0 == r.entry.id.0))
        {
            ui.small("Optional cleanup requires the root of a Windows removable drive with DCIM and verified copies outside that drive.");
            return;
        }
        ui.collapsing("Optional card cleanup…",|ui|{
   ui.radio_value(&mut self.clean,0,"Keep originals");
   ui.radio_value(&mut self.clean,1,format!("Remove only {n} successfully copied files"));
   ui.add_enabled_ui(self.settings.all&&complete(&self.files,&r.receipts),|ui|{ui.radio_value(&mut self.clean,2,"Clear card files after complete import");});
   ui.small("Clear requires All files, all selected and verified. System folders and empty directories remain. No formatting.");
  });
        if self.clean == 0 {
            self.confirmation.clear();
            return;
        }
        let phrase = format!("{} {n}", if self.clean == 2 { "CLEAR" } else { "REMOVE" });
        ui.colored_label(ui.visuals().warn_fg_color,format!("Permanently remove {n} files from {} without the Recycle Bin. Do not disconnect or change the card. Type {phrase} to confirm.",self.settings.root.display()));
        egui::ScrollArea::vertical()
            .id_salt("to_remove")
            .max_height(100.)
            .show_rows(ui, 21., n, |ui, range| {
                for i in range {
                    ui.add(
                        egui::Label::new(r.receipts[i].entry.src.display().to_string()).truncate(),
                    );
                }
            });
        ui.text_edit_singleline(&mut self.confirmation);
        if ui
            .add_enabled(
                self.confirmation == phrase,
                egui::Button::new(format!(
                    "Recheck copies and permanently remove {n} originals"
                )),
            )
            .clicked()
        {
            let s = self.settings.clone();
            let receipts = r.receipts.clone();
            let all = self.clean == 2;
            self.files.clear();
            self.files_revision = self.files_revision.wrapping_add(1);
            self.run("Rechecking and removing", move |work| {
                cleanup(&s, receipts, all, &work).map(Outcome::Report)
            });
        }
    }
}
// Preserve the drive and filename when shortening paths. A tap opens the
// full path on devices without hover.
fn path_preview(ui: &mut egui::Ui, prefix: &str, path: &Path, small: bool) {
    let full = format!("{prefix}{}", path.display());
    let style = if small {
        egui::TextStyle::Small
    } else {
        egui::TextStyle::Body
    };
    let font = style.resolve(ui.style());
    let width = ui.available_width();
    let fits = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.into(), font.clone(), ui.visuals().text_color())
            .size()
            .x
            <= width
    };
    if fits(&full) {
        ui.label(egui::RichText::new(full).text_style(style));
        return;
    }
    let mut shown = full.clone();
    if let Some(name) = path.file_name() {
        let root: PathBuf = path
            .components()
            .take_while(|c| {
                matches!(
                    c,
                    std::path::Component::Prefix(_) | std::path::Component::RootDir
                )
            })
            .collect();
        let short = root.join("…");
        shown = format!("{prefix}{}", short.join(name).display());
        if let Some(parent) = path.parent().and_then(Path::file_name) {
            let with_parent = format!("{prefix}{}", short.join(parent).join(name).display());
            if fits(&with_parent) {
                shown = with_parent;
            }
        }
        if !fits(&shown) {
            shown = format!("{prefix}{}", name.to_string_lossy());
        }
    }
    let label = egui::Label::new(egui::RichText::new(shown).text_style(style)).truncate();
    let response = ui
        .add(label.sense(egui::Sense::click()))
        .on_hover_text(&full);
    let popup = response.id.with("full_path");
    if response.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    let side = if small {
        egui::AboveOrBelow::Below
    } else {
        egui::AboveOrBelow::Above
    };
    egui::popup_above_or_below_widget(
        ui,
        popup,
        &response,
        side,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.add(egui::Label::new(full).selectable(true).wrap());
        },
    );
}

fn import_actions(ui: &mut egui::Ui, draw: impl FnOnce(&mut egui::Ui)) {
    let size = egui::vec2(ui.available_width(), 30.);
    ui.allocate_ui_with_layout(
        size,
        egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true),
        draw,
    );
}

fn folder(ui: &mut egui::Ui, label: &str, path: &mut PathBuf) -> bool {
    let mut changed = false;
    let row = |ui: &mut egui::Ui| {
        if ui.button(label).clicked()
            && let Some(p) = rfd::FileDialog::new().pick_folder()
        {
            *path = p;
            changed = true
        }
        let narrow = ui.max_rect().width() < 320.;
        if path.as_os_str().is_empty() && label == "Choose folder…" {
            return;
        }
        if path.as_os_str().is_empty() {
            let hint = if label.starts_with("Second") || label.starts_with("Back up") {
                "Optional"
            } else {
                "Choose a folder"
            };
            if narrow {
                ui.small(hint);
            } else {
                ui.label(hint);
            }
        } else {
            path_preview(ui, "", path, narrow);
        }
    };
    if ui.available_width() < 320. {
        ui.vertical(row);
    } else {
        ui.horizontal(row);
    }
    changed
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cleanup_acr_bundle_guard_and_cancellation() {
        let dir = std::env::temp_dir().join(format!("fb-acr-guard-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("A.acr"), b"protected").unwrap();
        let a = dir.join("A.NEF"); let side = dir.join("A.NEF.xmp"); let b = dir.join("B.NEF");
        let work = Work::default();
        assert!(protect_acr_bundles([b.as_path()], &work).is_ok());
        assert!(protect_acr_bundles([b.as_path(), a.as_path()], &work).is_err());
        assert!(protect_acr_bundles([side.as_path()], &work).is_err());
        assert!(protect_acr_bundles([dir.join("A.acr").as_path()], &work).is_err());
        work.stop.store(true, Ordering::Release);
        assert!(protect_acr_bundles([b.as_path()], &work).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn workflow_review_requires_a_clean_transfer_and_preserves_receipt_order() {
        let mut dialog = Dialog::default();
        assert!(!dialog.auto_review);
        dialog.auto_review = true;
        dialog.workflow_preset = Some("Proofs".into());
        dialog.reset();
        assert!(!dialog.auto_review && dialog.workflow_preset.is_none());

        let receipt = |name: &str, id: u64| Receipt {
            entry: Entry {
                capture: Default::default(),
                src: Path::new("card").join(name),
                id: (0, id, 100, 1),
                selected: true,
                day: None,
                existing: None,
            },
            copies: vec![
                (Path::new("primary").join(name), (1, id, 100, 1)),
                (Path::new("backup").join(name), (2, id, 100, 1)),
            ],
        };
        let mut report = Report {
            transfer_root: Some("primary".into()),
            requested: 3,
            checked: 3,
            receipts: vec![
                receipt("z.nef", 4),
                receipt("z.xmp", 5),
                receipt("a.jpg", 6),
            ],
            ..Default::default()
        };
        assert!(report.ready_for_review());
        let inputs = report.verified_inputs().unwrap();
        assert_eq!(
            inputs,
            vec![
                (Path::new("primary").join("z.nef"), (1, 4, 100, 1)),
                (Path::new("primary").join("a.jpg"), (1, 6, 100, 1)),
            ]
        );
        report.stopped = true;
        assert!(!report.ready_for_review());
        report.stopped = false;
        report.lines.push("Metadata warning".into());
        assert!(!report.ready_for_review());
        report.lines.clear();
        report.receipts.pop();
        assert!(!report.ready_for_review());
        assert_eq!(report.verified_inputs().unwrap(), &inputs[..1]);
        report.receipts.push(receipt("z.nef", 7));
        assert!(report.verified_inputs().is_err());
        report.receipts = vec![receipt("z.xmp", 5)];
        report.requested = 1;
        report.checked = 1;
        assert!(!report.ready_for_review());
    }

    #[test]
    fn import_keeps_sidecars_with_raw() {
        let file = |name: &str, day: u64| Entry {
            src: name.into(),
            id: (0, 0, 0, 0),
            selected: true,
            day: Some(day),
            existing: None,
            capture: Default::default(),
        };
        let mut files = [
            file("a.NEF", 1),
            file("a.jpg", 2),
            file("a.xmp", 3),
            file("a.NEF.xmp", 4),
            file("other/a.xmp", 5),
        ];
        pair_sidecar_dates(&mut files);
        assert_eq!(files.map(|e| e.day.unwrap()), [1, 2, 1, 1, 5]);
    }
    #[test]
    fn interrupted_large_copy_retains_only_a_matching_prefix() {
        struct Interrupt(Work);
        impl Read for Interrupt {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                speed::stop(&self.0.stop);
                buf.fill(42);
                Ok(buf.len())
            }
        }
        let file = std::env::temp_dir().join(format!(
            "grainstride-interrupted-copy-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let work = Work::default();
        let mut out = File::create_new(&file).unwrap();
        assert!(
            copy_stream(
                Interrupt(work.clone()).take(8 * 1024 * 1024),
                &mut out,
                &work
            )
            .is_err()
        );
        drop(out);
        let prefix = fs::read(&file).unwrap();
        assert_eq!(prefix.len(), 4 * 1024 * 1024);
        assert!(prefix.iter().all(|v| *v == 42));
        fs::remove_file(file).unwrap();
    }
    #[test]
    fn import_is_copy_only_and_collisions_are_never_removable() {
        let dir = std::env::temp_dir().join(format!(
            "grainstride-ingest-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let s = Settings {
            root: dir.join("card"),
            destination: dir.join("dest"),
            backup: dir.join("backup"),
            prefix: "test-".into(),
            ..Default::default()
        };
        for p in [&s.root, &s.destination, &s.backup] {
            fs::create_dir(p).unwrap();
        }
        let src = s.root.join("photo.jpg");
        fs::write(&src, b"jpeg placeholder").unwrap();
        let w = Work::default();
        let entries = scan(&s, &w).unwrap();
        let mut escaped = entries[0].clone();
        escaped.src = s.root.join("..").join("escape.jpg");
        assert!(relative(&s, &escaped).is_err());
        let mut stale = entries[0].clone();
        stale.id.2 += 1;
        let skipped = transfer(&s, vec![stale], &Work::default()).unwrap();
        assert!(!skipped.ready_for_review());
        assert!(skipped.receipts.is_empty());
        assert_eq!(skipped.workflow_photos().count(), 0);
        assert!(!s.destination.join("test-photo.jpg").exists());
        #[cfg(unix)]
        {
            let link = dir.join("shortcut");
            std::os::unix::fs::symlink(&s.destination, &link).unwrap();
            assert!(
                targets(&Settings {
                    destination: link.clone(),
                    ..s.clone()
                })
                .is_err()
            );
            fs::remove_file(link).unwrap();
        }
        // The automatic check applies labels asynchronously without changing selection.
        let mut dialog = Dialog::default();
        dialog.visible = true;
        dialog.settings = s.clone();
        dialog.files = entries.clone();
        dialog.files[0].selected = false;
        let ctx = egui::Context::default();
        dialog.update_preflight(&ctx);
        let start = std::time::Instant::now();
        while !dialog.preflight.as_ref().unwrap().job.is_finished() {
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::yield_now();
        }
        dialog.update_preflight(&ctx);
        assert_eq!(dialog.files[0].existing, None);
        assert!(!dialog.files[0].selected);
        // A result for the old settings must never be applied after a change.
        let old_key = dialog.preflight_done.take().unwrap();
        dialog.preflight = Some(Preflight {
            key: old_key,
            work: Work::default(),
            job: thread::spawn(|| Ok(vec![Some("Name conflict")])),
        });
        dialog.settings.prefix = "different-".into();
        dialog.update_preflight(&ctx);
        assert_eq!(dialog.files[0].existing, None);
        assert!(!dialog.files[0].selected);
        drop(dialog);
        let report = transfer(&s, entries.clone(), &w).unwrap();
        assert!(report.ready_for_review());
        assert_eq!(
            report.verified_inputs().unwrap(),
            &report.receipts[0].copies[..1]
        );
        assert_eq!(
            report.workflow_photos().cloned().collect::<Vec<_>>(),
            vec![s.destination.canonicalize().unwrap().join("test-photo.jpg")]
        );
        assert!(complete(&entries, &report.receipts));
        assert!(!complete(&entries, &[]));
        assert!(verify(&report.receipts[0], &w).is_err()); // same disk
        assert!(cleanup(&s, report.receipts, false, &w).is_err()); // not a card
        let photo = s.destination.join("test-photo.jpg");
        let backup = s.backup.join("test-photo.jpg");
        fs::remove_file(&backup).unwrap();
        let original_selection = entries[0].selected;
        let observed = preflight(&s, &entries, &Work::default()).unwrap();
        assert_eq!(observed[0], Some("Incomplete backup pair"));
        assert_eq!(entries[0].selected, original_selection);
        assert!(!backup.exists());
        let partial = select_new(&s, entries.clone(), &Work::default()).unwrap();
        assert_eq!(partial[0].existing, Some("Incomplete backup pair"));
        assert!(!partial[0].selected);
        let preview_repair = || {
            let Outcome::Report(preview) =
                storage::review(&s, entries.clone(), &Work::default()).unwrap()
            else {
                panic!()
            };
            preview.repair.unwrap()
        };
        let planned = preview_repair();
        assert_eq!(planned.writes, 1);
        assert!(!backup.exists());
        let Outcome::Report(repaired) = planned.confirm(&s, &Work::default()).unwrap() else {
            panic!("Expected repair report")
        };
        assert!(repaired.lines[0].starts_with("1 missing"));
        assert!(repaired.receipts.is_empty() && !repaired.eligible);
        assert!(equal(&src, &photo, &w).unwrap() && equal(&src, &backup, &w).unwrap());
        fs::write(&backup, b"jpeg").unwrap();
        let Outcome::Report(resumed) = preview_repair().confirm(&s, &Work::default()).unwrap()
        else {
            panic!("Expected recovery report")
        };
        assert!(resumed.receipts.is_empty() && !resumed.eligible);
        let recovery = s.backup.join("FastBridge Recovered").join("test-photo.jpg");
        assert_eq!(fs::read(&backup).unwrap(), b"jpeg");
        assert!(equal(&src, &recovery, &w).unwrap());
        assert_eq!(preview_repair().writes, 0);
        fs::write(&recovery, b"jpeg place").unwrap();
        let retry = s
            .backup
            .join("FastBridge Recovered (2)")
            .join("test-photo.jpg");
        let paused = preview_repair();
        assert_eq!(paused.writes, 1);
        fs::write(&recovery, b"jpeg plac").unwrap();
        paused.confirm(&s, &Work::default()).unwrap();
        assert!(!retry.exists());
        preview_repair().confirm(&s, &Work::default()).unwrap();
        assert!(equal(&src, &retry, &w).unwrap());
        assert_eq!(fs::read(&recovery).unwrap(), b"jpeg plac");
        assert_eq!(preview_repair().writes, 0);
        fs::remove_file(&retry).unwrap();
        fs::remove_dir(retry.parent().unwrap()).unwrap();
        fs::write(&backup, b"junk").unwrap();
        assert_eq!(preview_repair().writes, 0);
        assert_eq!(fs::read(&backup).unwrap(), b"junk");
        fs::remove_file(&recovery).unwrap();
        fs::remove_dir(recovery.parent().unwrap()).unwrap();
        fs::copy(&src, &backup).unwrap();
        let chosen = select_new(&s, entries.clone(), &Work::default()).unwrap();
        assert!(!chosen[0].selected && chosen[0].existing.unwrap().contains("identical"));
        let report = transfer(&s, entries.clone(), &w).unwrap();
        assert!(report.receipts.is_empty() && report.lines[0].contains("identical"));
        fs::write(&photo, b"not the same").unwrap();
        assert!(!equal(&src, &photo, &w).unwrap());
        let chosen = select_new(&s, entries.clone(), &Work::default()).unwrap();
        assert_eq!(chosen[0].existing, Some("Name conflict"));
        assert!(!chosen[0].selected);
        let report = transfer(&s, entries.clone(), &w).unwrap();
        assert!(report.receipts.is_empty() && report.lines[0].contains("conflict"));
        assert_eq!(fs::read(&photo).unwrap(), b"not the same");
        assert_eq!(fs::read(&src).unwrap(), b"jpeg placeholder");
        let dup = s.root.join("duplicate.jpg");
        fs::copy(&src, &dup).unwrap();
        let findings = review(scan(&s, &w).unwrap(), &w).unwrap();
        assert!(findings.lines.iter().any(|line| line.contains("Identical")));
        assert!(
            findings
                .lines
                .iter()
                .any(|line| line.contains("Preview unavailable"))
        );
        assert!(
            targets(&Settings {
                destination: s.root.clone(),
                ..s.clone()
            })
            .is_err()
        );
        speed::stop(&w.stop);
        assert!(transfer(&s, entries, &w).is_err());
        for p in [src, dup, photo, backup] {
            fs::remove_file(p).unwrap()
        }
        for p in [s.root, s.destination, s.backup, dir] {
            fs::remove_dir(p).unwrap()
        }
    }
    #[test]
    fn date_folder_boundaries() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(11016), "2000-02-29");
        assert_eq!(date(11017), "2000-03-01");
        let mut dialog = Dialog::default();
        dialog.defaults.prefix.push_str("shoot-");
        dialog.defaults.discover = false;
        dialog.open(false);
        dialog.clean = 2;
        dialog.reset();
        assert_eq!(dialog.clean, 0);
        assert_eq!(dialog.defaults.prefix, "shoot-");
    }
}
