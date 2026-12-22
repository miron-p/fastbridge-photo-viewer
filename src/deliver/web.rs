//! Project-managed offline proofs. Public files contain only numbered derivatives.
//! The existing page remains live until every new asset has been verified.
use super::*;
mod replies;
pub(super) use replies::ReplyReview;
mod review;
#[cfg(test)]
mod review_tests;
use image::ImageEncoder;
use serde_json::json;
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Seek, Write},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub(super) struct Proof {
    id: String,
    pub(super) title: String,
    sites: Vec<Site>,
    pub picks: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Site {
    dir: PathBuf,
    #[serde(default)]
    proof: bool,
    index: u64,
    photos: BTreeMap<String, Asset>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Asset {
    // Older projects have no file identity. Re-render once before reusing.
    #[serde(default)]
    source: Option<crate::metadata::PhotoId>,
    revision: Revision,
    thumb: u64,
    preview: u64,
}
fn id(number: u64) -> String {
    format!("P{number:04}")
}
fn filename(key: &str, part: &str, digest: u64) -> String {
    format!("{key}-{part}-{digest:016x}.jpg")
}
impl Asset {
    fn filenames(&self, key: &str) -> [String; 2] {
        [
            filename(key, "small", self.thumb),
            filename(key, "view", self.preview),
        ]
    }
    fn matches(&self, key: &str, dir: &Path) -> bool {
        self.filenames(key)
            .iter()
            .zip([self.thumb, self.preview])
            .all(|(name, digest)| fingerprint(&dir.join(name)) == Ok(digest))
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    project: String,
    revision: u32,
    picks: BTreeMap<String, String>,
}
// Compare the actual destination folder, since the output file may not exist yet.
// Resolving both sides also catches parent aliases and nested folders via "..".
fn within(dir: &Path, site: &Path) -> bool {
    dir.starts_with(site)
        || matches!((dir.canonicalize(), site.canonicalize()), (Ok(d), Ok(s)) if d.starts_with(&s))
}
impl Proof {
    pub(super) fn issued(&self, number: u64) -> bool {
        let key = id(number);
        self.picks.contains_key(&key)
            || self.sites.iter().any(|site| site.photos.contains_key(&key))
    }
    pub fn contains_folder(&self, dir: &Path) -> bool {
        self.sites.iter().any(|site| within(dir, &site.dir))
    }
    pub fn validate(&self) -> Result<()> {
        if self.title.chars().count() > 128
            || (!self.id.is_empty()
                && (self.id.len() != 32 || !self.id.bytes().all(|c| c.is_ascii_hexdigit())))
            || self.sites.iter().any(|site| {
                site.photos.keys().any(|k| {
                    !k.starts_with('P')
                        || !k[1..].bytes().all(|c| c.is_ascii_digit())
                        || k.len() > 12
                })
            })
        {
            return Err("Invalid web proof identity".into());
        }
        Ok(())
    }
    fn read_reply(&self, bytes: &[u8]) -> Result<Reply> {
        if bytes.len() > 8 * 1024 * 1024 {
            return Err("Client list is too large".into());
        }
        let r: Reply = serde_json::from_slice(bytes)
            .map_err(|_| "Expected the JSON from Copy choices or a saved client list.")?;
        if self.id.is_empty()
            || r.project != self.id
            || r.revision != 1
            || r.picks.is_empty()
            || r.picks.len() > 5000
            || r.picks.iter().any(|(k, n)| {
                n.chars().count() > 500 || !self.sites.iter().any(|s| s.photos.contains_key(k))
            })
        {
            return Err("Unrecognised project, proof ID or note".into());
        }
        Ok(r)
    }
    fn import(&self, path: &Path) -> Result<Reply> {
        let mut bytes = Vec::new();
        fs::File::open(path)
            .map_err(err)?
            .take(8 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(err)?;
        self.read_reply(&bytes)
    }
    pub fn picked(&self, number: u64) -> Option<&str> {
        self.picks.get(&id(number)).map(String::as_str)
    }
    fn html(&self, photos: Vec<serde_json::Value>, view: views::View) -> String {
        let title = if self.title.trim().is_empty() {
            "Your photographs"
        } else {
            self.title.trim()
        };
        let style = format!(
            "{} {}",
            ["grid", "story", "sheet"][view.prefs.layout as usize],
            if view.prefs.dark { "dark" } else { "light" }
        );
        let data = json!({"style":style,"logo":false,"title":title,"artist":"","email":"","hero":photos[0]["preview"],"photos":photos,
            "proof":view.base==3,"project":self.id,"revision":1,"limit":0,"delivery":false,"individual":false,"parts":[]});
        include_str!("../gallery/page.html").replacen(
            "GALLERY_DATA",
            &data.to_string().replace('<', "\\u003c"),
            1,
        )
    }
}
fn jpeg(image: &image::DynamicImage, q: u8) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, q);
    enc.set_icc_profile(crate::colour::Space::Srgb.bytes()?)
        .map_err(err)?;
    enc.encode_image(&image.to_rgb8()).map_err(err)?;
    Ok(bytes)
}
// Keep new derivatives outside the site until every photo has rendered.
// One private sequential spool bounds memory regardless of gallery size.
struct PendingAssets {
    folder_id: (u64, u64),
    spool: Option<fs::File>,
    entries: Vec<(PathBuf, usize, u64)>,
    installed: Vec<(PathBuf, u64, (u64, u64))>,
}
impl PendingAssets {
    fn new(folder_id: (u64, u64)) -> Self {
        Self {
            folder_id,
            spool: None,
            entries: Vec::new(),
            installed: Vec::new(),
        }
    }

    fn open_spool() -> Result<fs::File> {
        let tick = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(err)?
            .as_nanos();
        Self::open_spool_at(tick)
    }
    fn open_spool_at(tick: u128) -> Result<fs::File> {
        // Several reviews in a single process can start within one clock tick.
        // Keep exclusive creation and never reopen another review's staging file.
        static SERIAL: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "fastbridge-proof-{}-{tick}-{}.tmp",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::custom_flags(
            &mut options,
            windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE,
        );
        let file = options.open(&path).map_err(err)?;
        #[cfg(unix)]
        fs::remove_file(path).map_err(err)?;
        Ok(file)
    }
    fn add(&mut self, path: PathBuf, bytes: &[u8], digest: u64) -> Result<()> {
        if path.try_exists().map_err(err)? {
            if fingerprint(&path)? != digest {
                return Err(
                    "A proof asset was changed externally. Choose a new empty folder.".into(),
                );
            }
            return Ok(());
        }
        if self.spool.is_none() {
            self.spool = Some(Self::open_spool()?);
        }
        self.spool.as_mut().unwrap().write_all(bytes).map_err(err)?;
        self.entries.push((path, bytes.len(), digest));
        Ok(())
    }
    fn install(&mut self, token: &speed::Cancel) -> Result<()> {
        let Some(mut file) = self.spool.take() else {
            return Ok(());
        };
        file.rewind().map_err(err)?;
        let mut bytes = Vec::new();
        for (path, len, digest) in self.entries.drain(..) {
            if speed::cancelled(token) {
                return Err("Cancelled · Existing proof unchanged".into());
            }
            bytes.resize(len, 0);
            file.read_exact(&mut bytes).map_err(err)?;
            if hash(&bytes) != digest {
                return Err("Staged proof asset did not verify".into());
            }
            let folder = path.parent().ok_or("Missing site folder")?;
            let created = stage_checked(&path, &bytes, None, || {
                if speed::cancelled(token) {
                    return Err("Cancelled · Existing proof unchanged".into());
                }
                verify_folder(folder, self.folder_id)
            })?;
            self.installed.push((path.clone(), digest, created));
            if fingerprint(&path)? != digest {
                return Err("Proof asset did not verify".into());
            }
        }
        Ok(())
    }
}
impl Drop for PendingAssets {
    fn drop(&mut self) {
        // Only roll back files created by this transaction and still unchanged.
        for (path, digest, created) in &self.installed {
            if path
                .parent()
                .is_some_and(|p| verify_folder(p, self.folder_id).is_ok())
                && created.1 != 0
                && fingerprint(path) == Ok(*digest)
                && crate::rename::identity(path).is_ok_and(|f| (f.0, f.1) == *created)
            {
                let _ = fs::remove_file(path);
            }
        }
    }
}
fn render(
    item: &Item,
    identity: crate::metadata::PhotoId,
    dir: &Path,
    pending: &mut PendingAssets,
    key: &str,
    old: Option<&Asset>,
    cancel: &speed::Cancel,
) -> Result<(Asset, bool)> {
    let (revision, recipe) = item.current(1600)?;
    if let Some(previous) = old
        && previous.source == Some(identity)
        && previous.revision == revision
        && previous.matches(key, dir)
    {
        return Ok((previous.clone(), true));
    }
    let pixels = develop::edited_pixels(&item.path, recipe, 1600, cancel)?;
    let view = image::DynamicImage::ImageRgba8(pixels);
    let thumb = if view.width().max(view.height()) <= 560 {
        jpeg(&view, 82)?
    } else {
        jpeg(&view.thumbnail(560, 560), 82)?
    };
    let preview = jpeg(&view, 88)?;
    if speed::cancelled(cancel) || item.current(1600)?.0 != revision {
        return Err("Cancelled or changed during render".into());
    }
    let asset = Asset {
        source: Some(identity),
        revision,
        thumb: hash(&thumb),
        preview: hash(&preview),
    };
    let [a, b] = asset.filenames(key);
    pending.add(dir.join(a), &thumb, asset.thumb)?;
    pending.add(dir.join(b), &preview, asset.preview)?;
    Ok((asset, false))
}
struct Report {
    site: Site,
    reused: usize,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Change {
    Added,
    Changed,
    Repaired,
    Reused,
}

// Hold encoded bytes in the existing private spool. Only the small inventory
// and generated page stay in RAM while the photographer reviews the changes.
struct Staged {
    dir: PathBuf,
    canonical: PathBuf,
    proof: bool,
    project_id: String,
    title: String,
    rows: Vec<(String, String, Change)>,
    sources: Vec<(PathBuf, crate::metadata::PhotoId)>,
    index_changed: bool,
    previous: Option<u64>,
    pending: PendingAssets,
    photos: BTreeMap<String, Asset>,
    html: String,
    reused: usize,
}

fn verify_folder(dir: &Path, expected: (u64, u64)) -> Result<()> {
    if crate::ingest::directory_id(dir).ok() != Some(expected) {
        return Err(
            "Web folder changed or disconnected. Reconnect it or choose a folder and review again."
                .into(),
        );
    }
    Ok(())
}

fn prepare(
    p: &Project,
    dir: &Path,
    token: &speed::Cancel,
    progress: &AtomicUsize,
    view: views::View,
    expected: Option<(u64, u64)>,
) -> Result<Staged> {
    if p.items.is_empty() || p.items.len() > 5000 {
        return Err("Choose 1–5000 photos".into());
    }
    if p.web.id.is_empty() {
        return Err("Missing proof identity".into());
    }
    p.web.validate()?;
    if !dir.is_dir() || crate::library::is_link(dir) {
        return Err("Choose a local folder without links".into());
    }
    let folder_id = match expected {
        Some(id) => {
            verify_folder(dir, id)?;
            id
        }
        None => crate::ingest::directory_id(dir).map_err(err)?,
    };
    let canonical = dir.canonicalize().map_err(err)?;
    let old = p.web.sites.iter().find(|s| s.dir == dir);
    if old.is_none() && p.web.contains_folder(dir) {
        return Err("Choose a separate folder outside existing galleries and proofs.".into());
    }
    let index = dir.join("index.html");
    if let Some(site) = old {
        if site.proof != (view.base == 3) {
            return Err("Use separate folders for Web Gallery and Client Proofing.".into());
        }
        if fingerprint(&index)? != site.index {
            return Err("Index changed outside FastBridge. Choose an empty folder.".into());
        }
        let keep: HashSet<_> = p.items.iter().map(|i| id(i.id)).collect();
        if site.photos.keys().any(|k| !keep.contains(k)) {
            return Err(
                "Photos left this selection. Choose a fresh folder to exclude the old files."
                    .into(),
            );
        }
    } else if fs::read_dir(dir).map_err(err)?.next().is_some() {
        return Err("Choose an empty folder or the original folder of this project.".into());
    }
    let mut rows = Vec::with_capacity(p.items.len());
    let mut sources = Vec::with_capacity(p.items.len());
    let mut thumbs = Vec::new();
    let mut photos = BTreeMap::new();
    let mut reused = 0;
    let mut pending = PendingAssets::new(folder_id);
    for item in &p.items {
        if speed::cancelled(token) {
            return Err("Cancelled · Existing proof unchanged".into());
        }
        if !item.path.is_file() {
            return Err(format!(
                "Missing {} · Existing proof unchanged",
                name(&item.path)
            ));
        }
    }
    for item in &p.items {
        if speed::cancelled(token) {
            return Err("Cancelled · Existing proof unchanged".into());
        }
        let key = id(item.id);
        let identity = crate::metadata::safe_id(&item.path)?;
        if item
            .workflow_source
            .is_some_and(|expected| expected != identity)
        {
            return Err(format!(
                "{} changed after Workflow review. Repeat the dry run.",
                name(&item.path)
            ));
        }
        sources.push((item.path.clone(), identity));
        let (asset, hit) = render(
            item,
            identity,
            dir,
            &mut pending,
            &key,
            old.and_then(|s| s.photos.get(&key)),
            token,
        )
        .map_err(|e| format!("{key} · {e}"))?;
        let change = match old.and_then(|s| s.photos.get(&key)) {
            None => Change::Added,
            Some(_) if hit => Change::Reused,
            Some(prev) if prev.source == asset.source && prev.revision == asset.revision => {
                Change::Repaired
            }
            Some(_) => Change::Changed,
        };
        rows.push((key.clone(), item.display_label(), change));
        reused += usize::from(hit);
        let [thumb, preview] = asset.filenames(&key);
        thumbs.push(json!({"id":key,"thumb":thumb,"preview":preview,"full":""}));
        photos.insert(key, asset);
        progress.fetch_add(1, Ordering::Relaxed);
    }
    let html = p.web.html(thumbs, view);
    let previous = old.map(|s| s.index);
    Ok(Staged {
        dir: dir.to_owned(),
        canonical,
        proof: view.base == 3,
        project_id: p.web.id.clone(),
        title: p.web.title.clone(),
        rows,
        sources,
        index_changed: previous != Some(hash(html.as_bytes())),
        previous,
        pending,
        photos,
        html,
        reused,
    })
}

impl Staged {
    fn check_destination(&self) -> Result<()> {
        verify_folder(&self.dir, self.pending.folder_id)?;
        if crate::library::is_link(&self.dir)
            || self.dir.canonicalize().map_err(err)? != self.canonical
        {
            return Err("Web folder changed. Review again.".into());
        }
        if let Some(previous) = self.previous {
            if fingerprint(&self.dir.join("index.html"))? != previous {
                return Err(
                    "The existing page changed during review. Choose an empty folder.".into(),
                );
            }
        } else if fs::read_dir(&self.dir).map_err(err)?.next().is_some() {
            return Err("The chosen folder is no longer empty. Review again.".into());
        }
        Ok(())
    }

    fn install(
        mut self,
        p: &Project,
        token: &speed::Cancel,
        progress: &AtomicUsize,
    ) -> Result<Report> {
        self.check_destination()?;
        if self.project_id != p.web.id
            || self.title != p.web.title
            || self.rows.len() != p.items.len()
            || self.previous
                != p.web
                    .sites
                    .iter()
                    .find(|s| s.dir == self.dir)
                    .map(|s| s.index)
        {
            return Err("The project changed. Review again.".into());
        }
        let staged: HashSet<_> = self
            .pending
            .entries
            .iter()
            .map(|(path, _, _)| path.as_path())
            .collect();
        for ((item, (path, identity)), (key, _, _)) in
            p.items.iter().zip(&self.sources).zip(&self.rows)
        {
            if speed::cancelled(token) {
                return Err("Cancelled · Existing proof unchanged".into());
            }
            let asset = &self.photos[key];
            if item.id == 0
                || id(item.id) != *key
                || item.path != *path
                || crate::metadata::safe_id(path)? != *identity
                || item.current(1600)?.0 != asset.revision
            {
                return Err(format!("{key} changed during review. Review again."));
            }
            // Existing derivatives can be edited or removed while the review
            // dialog is open, including a reused thumbnail of a changed image.
            for (file, digest) in asset
                .filenames(key)
                .into_iter()
                .zip([asset.thumb, asset.preview])
            {
                let target = self.dir.join(file);
                if !staged.contains(target.as_path()) && fingerprint(&target)? != digest {
                    return Err(format!("{key} changed in the output folder. Review again."));
                }
            }
            progress.fetch_add(1, Ordering::Relaxed);
        }
        self.check_destination()?;
        self.pending.install(token)?;
        if speed::cancelled(token) {
            return Err("Cancelled · Existing proof unchanged".into());
        }
        verify_folder(&self.dir, self.pending.folder_id)?;
        let index = self.dir.join("index.html");
        let digest = hash(self.html.as_bytes());
        if self.index_changed {
            stage_checked(&index, self.html.as_bytes(), self.previous, || {
                if speed::cancelled(token) {
                    return Err("Cancelled · Existing proof unchanged".into());
                }
                verify_folder(&self.dir, self.pending.folder_id)
            })?;
        } else if fingerprint(&index)? != digest {
            return Err("Index changed outside FastBridge. Review again.".into());
        }
        self.pending.installed.clear();
        Ok(Report {
            site: Site {
                dir: self.dir,
                proof: self.proof,
                index: digest,
                photos: self.photos,
            },
            reused: self.reused,
        })
    }
}

#[cfg(test)]
fn build(
    p: &Project,
    dir: &Path,
    token: &speed::Cancel,
    progress: &AtomicUsize,
    view: views::View,
) -> Result<Report> {
    prepare(p, dir, token, progress, view, None)?.install(p, token, &AtomicUsize::default())
}
enum Finished {
    Review(Box<Staged>),
    Web(Report),
    Pdf(PathBuf),
}
pub(super) struct Build {
    preparing: bool,
    review: Option<Box<Staged>>,
    changed_only: bool,
    pub cancel: speed::Cancel,
    progress: Arc<AtomicUsize>,
    rx: mpsc::Receiver<Result<Finished>>,
    label: &'static str,
}
impl Drop for Build {
    fn drop(&mut self) {
        speed::stop(&self.cancel)
    }
}
impl Build {
    pub fn progress(&self, ui: &mut egui::Ui, total: usize) {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(format!(
                "{} · {} / {total}",
                self.label,
                self.progress.load(Ordering::Relaxed)
            ));
            if ui.button("Cancel").clicked() {
                speed::stop(&self.cancel)
            }
        });
    }
}
impl Workspace {
    pub(crate) fn proof_smoke_publish(&mut self, dir: &Path) {
        let staged = self.web_job.take().unwrap().review.take().unwrap();
        assert_eq!(staged.dir, dir);
        let report = staged
            .install(&self.project, &Default::default(), &AtomicUsize::default())
            .unwrap();
        let html = fs::read_to_string(dir.join("index.html")).unwrap();
        for (index, item) in self.project.items.iter().enumerate() {
            let key = id(item.id);
            let asset = &report.site.photos[&key];
            assert!(asset.matches(&key, dir));
            let [small, preview] = asset.filenames(&key);
            let (vw, vh) = image::image_dimensions(dir.join(&preview)).unwrap();
            for file in [small, preview] {
                assert!(html.contains(&file));
                let img = image::open(dir.join(&file)).unwrap().into_rgb8();
                let (w, h) = img.dimensions();
                assert!(w <= vw && h <= vh);
                // Both charts have a vertical green ramp. Only the virtual
                // copy should be brighter in the centre of a horizontal row.
                let green = |x: u32| i32::from(img.get_pixel(x, h / 2)[1]);
                let lift = green(w / 2) - (green(w / 10) + green(w * 9 / 10)) / 2;
                println!("PROOF_PIXEL,{index},{w},{h},{lift}");
                let aspect = w as f32 / h as f32;
                if index == 0 {
                    assert!((aspect - 384. / 360.).abs() < 0.01);
                    assert!(lift > 20);
                } else {
                    assert!((aspect - 320. / 480.).abs() < 0.01);
                    assert!(lift.abs() < 10);
                }
            }
        }
        println!("PROOF_LOCAL_PUBLISH,2,verified");
    }

    pub(crate) fn proof_smoke_review(&mut self, ctx: &egui::Context, dir: &Path) -> bool {
        assert_eq!(self.web_destination.as_deref(), Some(dir));
        assert_eq!(self.view.base, 3);
        assert_eq!(self.project.items.len(), 2);
        assert_eq!(self.project.items[0].version.as_deref(), Some("Light"));
        assert!(self.project.items[1].version.is_none());
        if self.project.web.id.is_empty() {
            self.start_web(dir.to_owned(), ctx.clone()).unwrap();
            return false;
        }
        let job = self
            .web_job
            .as_ref()
            .unwrap_or_else(|| panic!("Proof review failed: {}", self.note));
        let Some(site) = job.review.as_ref() else {
            return false;
        };
        assert_eq!(site.dir, dir);
        assert!(site.proof && site.index_changed && site.previous.is_none());
        assert_eq!(site.rows.len(), 2);
        assert_eq!(site.photos.len(), 2);
        assert_eq!(site.pending.entries.len(), 4);
        for ((key, label, change), item) in site.rows.iter().zip(&self.project.items) {
            assert_eq!(label, &item.display_label());
            assert_eq!(*change, Change::Added);
            assert!(site.photos.contains_key(key));
        }
        ctx.data_mut(|d| {
            let shown = d.get_temp_mut_or_insert_with(
                egui::Id::new("proof-visible"),
                std::time::Instant::now,
            );
            shown.elapsed() >= std::time::Duration::from_millis(450)
        })
    }

    pub(super) fn public_folder(&self, dir: &Path) -> bool {
        self.web_destination
            .as_ref()
            .is_some_and(|web| within(dir, web))
            || self.project.web.contains_folder(dir)
    }
    pub(super) fn start_sheet(&mut self, ctx: egui::Context) -> Result<()> {
        let Some(mut path) = rfd::FileDialog::new()
            .set_file_name(if self.view.base == views::BOOK {
                "Book.pdf"
            } else {
                "Proof.pdf"
            })
            .add_filter("PDF", &["pdf"])
            .save_file()
        else {
            return Ok(());
        };
        path.set_extension("pdf");
        if path.parent().is_some_and(|dir| self.public_folder(dir)) {
            return Err("Save the PDF outside the web gallery folder.".into());
        }
        let prefs = self.view.output(&Default::default())?;
        let items = self.project.items.clone();
        let (tx, rx) = mpsc::channel();
        let token: speed::Cancel = Default::default();
        let progress = Arc::new(AtomicUsize::new(0));
        self.web_job = Some(Build {
            preparing: false,
            review: None,
            changed_only: false,
            cancel: token.clone(),
            progress: progress.clone(),
            rx,
            label: "Rendering PDF",
        });
        self.note.clear();
        std::thread::spawn(move || {
            speed::background_io();
            let result = render_pdf(&prefs, &path, &items, &token, |i| {
                progress.store(i + 1, Ordering::Relaxed);
                Ok(())
            });
            let _ = tx.send(result.map(|_| Finished::Pdf(path)));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
        Ok(())
    }
    pub(super) fn web_action(&self) -> &'static str {
        let Some(dir) = &self.web_destination else {
            return "Choose web folder…";
        };
        match (
            self.project.web.sites.iter().any(|s| s.dir == *dir),
            self.view.base == 3,
        ) {
            (true, true) => "Review proof changes…",
            (true, false) => "Review gallery changes…",
            (false, true) => "Review local proof…",
            (false, false) => "Review local gallery…",
        }
    }
    pub(super) fn start_web(&mut self, dir: PathBuf, ctx: egui::Context) -> Result<()> {
        if self
            .file
            .as_ref()
            .is_some_and(|(path, _)| path.starts_with(&dir))
            || self.project.items.iter().any(|i| i.path.starts_with(&dir))
        {
            return Err(
                "Choose a separate proof folder away from originals and project files.".into(),
            );
        }
        if self.project.web.id.is_empty() {
            self.project.web.id = rusqlite::Connection::open_in_memory()
                .map_err(err)?
                .query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))
                .map_err(err)?;
            self.dirty = true;
        }
        let p = self.project.clone();
        let view = self.view;
        let (tx, rx) = mpsc::channel();
        let token: speed::Cancel = Default::default();
        let progress = Arc::new(AtomicUsize::new(0));
        self.web_job = Some(Build {
            preparing: true,
            review: None,
            changed_only: true,
            label: "Preparing site review",
            cancel: token.clone(),
            progress: progress.clone(),
            rx,
        });
        let expected = self.workflow_folder_id;
        self.note.clear();
        std::thread::spawn(move || {
            speed::background_io();
            let _ = tx.send(
                prepare(&p, &dir, &token, &progress, view, expected)
                    .map(Box::new)
                    .map(Finished::Review),
            );
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
        Ok(())
    }
    pub(super) fn cancel_web_review(&mut self) {
        if self.web_job.as_ref().is_some_and(|job| job.preparing) {
            self.web_job = None;
            self.note = "Review cancelled. No files published.".into();
        }
    }

    pub(super) fn show_web_review(&mut self, ctx: &egui::Context) -> bool {
        let Some(job) = self.web_job.as_mut() else {
            return false;
        };
        let Some(site) = job.review.as_ref() else {
            return false;
        };
        match review::show(ctx, site, &mut job.changed_only) {
            None => return true,
            Some(review::Choice::Cancel) => self.cancel_web_review(),
            Some(review::Choice::Publish) => {
                let staged = job.review.take().unwrap();
                let (tx, rx) = mpsc::channel();
                job.preparing = false;
                job.rx = rx;
                job.label = "Verifying and publishing locally";
                job.progress.store(0, Ordering::Relaxed);
                let progress = job.progress.clone();
                let token = job.cancel.clone();
                let p = self.project.clone();
                let wake = ctx.clone();
                std::thread::spawn(move || {
                    speed::background_io();
                    let _ = tx.send(staged.install(&p, &token, &progress).map(Finished::Web));
                    wake.request_repaint_of(egui::ViewportId::ROOT);
                });
            }
        }
        ctx.request_repaint();
        true
    }

    pub(super) fn poll_web(&mut self, ctx: &egui::Context) {
        let Some(job) = &mut self.web_job else { return };
        if job.review.is_some() {
            return;
        }
        match job.rx.try_recv() {
            Ok(Ok(Finished::Review(staged))) => {
                if !speed::cancelled(&job.cancel) && !self.closing {
                    job.review = Some(staged);
                    ctx.request_repaint();
                    return;
                }
                self.note = "Review cancelled. No files published.".into();
            }
            Ok(Ok(Finished::Pdf(path))) => self.note = format!("Saved {}", path.display()),
            Ok(Ok(Finished::Web(report))) => {
                self.project
                    .web
                    .sites
                    .retain(|site| site.dir != report.site.dir);
                self.note = format!(
                    "{} rendered · {} reused · Save this project privately. Open {}",
                    report.site.photos.len() - report.reused,
                    report.reused,
                    report.site.dir.join("index.html").display()
                );
                for item in &mut self.project.items {
                    if report.site.photos.contains_key(&id(item.id)) {
                        item.workflow_source = None;
                    }
                }
                self.project.web.sites.push(report.site);
                self.dirty = true;
            }
            Ok(Err(e)) => self.note = e,
            Err(mpsc::TryRecvError::Disconnected) => self.note = "Web build interrupted".into(),
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
        }
        self.web_job = None;
    }
    pub(super) fn web_controls(&mut self, ui: &mut egui::Ui) {
        let proof = self.view.base == 3;
        ui.separator();
        ui.strong("Site information");
        ui.horizontal_wrapped(|ui| {
            self.dirty |= ui
                .add(
                    egui::TextEdit::singleline(&mut self.project.web.title)
                        .hint_text("Public title")
                        .desired_width(160.)
                        .char_limit(128),
                )
                .changed();
        });
        ui.separator();
        ui.strong("Local output");
        ui.horizontal_wrapped(|ui| {
            let folder = ui.button(if proof {
                "Proof folder…"
            } else {
                "Gallery folder…"
            });
            crate::guidance::anchor(
                ui.ctx(),
                "Site folder",
                folder.rect.intersect(ui.clip_rect()),
            );
            if folder.clicked()
                && let Some(dir) = rfd::FileDialog::new().pick_folder()
            {
                self.workflow_folder_id = None;
                self.web_destination = Some(dir)
            }
            let import = proof.then(|| ui.button("Import favourites…"));
            if let Some(reply) = import {
                crate::guidance::anchor(
                    ui.ctx(),
                    "Import favourites",
                    reply.rect.intersect(ui.clip_rect()),
                );
                if reply.clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Client favourites", &["json"])
                        .pick_file()
                {
                    match self.project.web.import(&path) {
                        Ok(reply) => {
                            self.reply_review =
                                Some(Box::new(ReplyReview::new(&self.project, reply)));
                            ui.ctx().request_repaint();
                        }
                        Err(e) => self.note = e,
                    }
                }
                if ui
                    .button("Paste choices…")
                    .on_hover_text("Review the JSON your client sent using Copy choices.")
                    .clicked()
                {
                    self.reply_paste = Some(std::time::Instant::now());
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    ui.ctx().request_repaint();
                }
            }
        });
        if let Some(dir) = &self.web_destination {
            ui.weak(dir.to_string_lossy());
        }
        ui.small("Local only · Unwatermarked previews up to 1600 px. Use a private project file outside the proof folder. Updates keep old image files. Use an empty folder for a clean copy.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_render_failure_allows_first_build_retry_and_preserves_existing_proofs() {
        let lab = super::super::tests::Lab::new();
        let dir = lab.0.join("gallery");
        fs::create_dir(&dir).unwrap();
        let a = lab.0.join("a.jpg");
        let b = lab.0.join("b.jpg");
        let frame = image::RgbImage::from_pixel(120, 80, image::Rgb([27, 90, 120]));
        frame.save(&a).unwrap();
        fs::write(&b, b"broken jpeg").unwrap();
        let mut p = Project::default();
        p.web.id = "b".repeat(32);
        p.include(vec![a.clone(), b.clone()], false);
        let mut w = Workspace::default();
        views::apply(&mut w, 3, "");
        let run = |project: &Project, count: &AtomicUsize| {
            build(project, &dir, &Default::default(), count, w.view)
        };
        let snapshot = || {
            fs::read_dir(&dir)
                .unwrap()
                .map(|entry| {
                    let e = entry.unwrap();
                    (e.file_name(), fs::read(e.path()).unwrap())
                })
                .collect::<BTreeMap<_, _>>()
        };
        let count = AtomicUsize::default();
        assert!(run(&p, &count).is_err());
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert!(snapshot().is_empty());
        frame.save(&b).unwrap();
        let first = run(&p, &AtomicUsize::default()).unwrap();
        p.web.sites.push(first.site);
        fs::write(dir.join("unrelated.txt"), b"keep").unwrap();
        let before = snapshot();
        image::RgbImage::from_pixel(150, 90, image::Rgb([220, 100, 100]))
            .save(&a)
            .unwrap();
        fs::write(&b, b"broken jpeg").unwrap();
        let count = AtomicUsize::default();
        assert!(run(&p, &count).is_err());
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert_eq!(snapshot(), before);
        frame.save(&b).unwrap();
        let report = run(&p, &AtomicUsize::default()).unwrap();
        assert_ne!(report.site.index, p.web.sites[0].index);
        let refreshed = snapshot();
        for (name, bytes) in before {
            if name != "index.html" {
                assert_eq!(refreshed[&name], bytes);
            }
        }
    }

    #[test]
    fn interrupted_proof_install_only_rolls_back_its_own_unchanged_files() {
        let lab = super::super::tests::Lab::new();
        let a = lab.0.join("a.jpg");
        let b = lab.0.join("b.jpg");
        let c = lab.0.join("c.jpg");
        {
            let mut pending = PendingAssets::new(crate::ingest::directory_id(&lab.0).unwrap());
            for path in [&a, &b, &c] {
                pending
                    .add(path.clone(), b"preview", hash(b"preview"))
                    .unwrap();
                assert!(!path.exists());
            }
            fs::write(&c, b"other job").unwrap();
            assert!(pending.install(&Default::default()).is_err());
            assert!(a.exists() && b.exists());
            fs::write(&b, b"external edit").unwrap();
        }
        assert!(!a.exists());
        assert_eq!(fs::read(b).unwrap(), b"external edit");
        assert_eq!(fs::read(c).unwrap(), b"other job");
    }

    #[test]
    fn rollback_leaves_an_identical_asset_on_a_replacement_volume_alone() {
        let lab = super::super::tests::Lab::new();
        let dir = lab.0.join("client");
        let original = lab.0.join("disconnected");
        fs::create_dir(&dir).unwrap();
        let photo = dir.join("preview.jpg");
        let bytes = b"identical preview";
        {
            let mut pending = PendingAssets::new(crate::ingest::directory_id(&dir).unwrap());
            pending.add(photo.clone(), bytes, hash(bytes)).unwrap();
            pending.install(&Default::default()).unwrap();
            fs::rename(&dir, &original).unwrap();
            fs::create_dir(&dir).unwrap();
            fs::write(&photo, bytes).unwrap();
        }
        // Digest equality cannot prove that the file belongs to this job.
        assert_eq!(fs::read(photo).unwrap(), bytes);
        assert_eq!(fs::read(original.join("preview.jpg")).unwrap(), bytes);
    }

    #[test]
    fn public_folders_exclude_private_projects_and_separate_jpeg_jobs() {
        let lab = super::super::tests::Lab::new();
        let site = lab.0.join("client");
        let nested = site.join("nested");
        let sibling = lab.0.join("client-private");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir(&sibling).unwrap();
        let alias = sibling.join("..").join("client").join("nested");
        let mut w = Workspace::default();
        w.web_destination = Some(site.clone());
        assert!(w.public_folder(&site));
        assert!(w.public_folder(&alias));
        assert!(!w.public_folder(&sibling));
        w.web_destination = None;
        w.project.web.sites.push(Site {
            dir: site,
            proof: true,
            index: 0,
            photos: BTreeMap::new(),
        });
        assert!(w.public_folder(&alias));
        assert!(!w.public_folder(&sibling));
        w.destination = Some(alias);
        w.status.insert(1, Status::New);
        w.run(egui::Context::default(), true);
        assert!(w.job.is_none() && w.destination.is_none() && w.status.is_empty());
        assert!(w.note.contains("JPEG destination"));
        assert!(fs::read_dir(nested).unwrap().next().is_none());
    }

    #[test]
    #[ignore = "exercise a complete 800-photo client proof with 12 changes"]
    fn web_twelve_of_eight_hundred() {
        let lab = super::super::tests::Lab::new();
        let dir = lab.0.join("proof");
        fs::create_dir(&dir).unwrap();
        let mut p = Project::default();
        p.web.id = "3".repeat(32);
        let paths = (0..800)
            .map(|i| lab.0.join(format!("confidential-source-{i}.jpg")))
            .collect::<Vec<_>>();
        let frame = image::RgbImage::from_pixel(120, 80, image::Rgb([27, 90, 120]));
        for path in &paths {
            frame.save(path).unwrap();
        }
        p.include(paths.clone(), false);
        let mut w = Workspace::default();
        views::apply(&mut w, 3, "");
        let run = |project: &Project| {
            build(
                project,
                &dir,
                &Default::default(),
                &AtomicUsize::default(),
                w.view,
            )
        };
        let first = run(&p).unwrap();
        assert_eq!(first.reused, 0);
        p.web.sites.push(first.site);
        p.web.picks.insert(id(6), "private note".into());
        p.web.picks.insert(id(401), "keep this one".into());
        let revised = [1, 6, 70, 139, 202, 311, 400, 402, 511, 604, 702, 800].map(id);
        // An older timestamp distinguishes genuine reuse from identical rewrites,
        // even on filesystems with coarse timestamp resolution.
        let marker = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        for (key, photo) in &p.web.sites[0].photos {
            for file in photo.filenames(key) {
                fs::OpenOptions::new()
                    .write(true)
                    .open(dir.join(file))
                    .unwrap()
                    .set_modified(marker)
                    .unwrap();
            }
        }
        let changed = image::RgbImage::from_pixel(150, 90, image::Rgb([220, 120, 100]));
        for (i, path) in paths.iter().enumerate() {
            if revised.contains(&id(i as u64 + 1)) {
                changed.save(path).unwrap();
            }
        }
        p.items.reverse();
        let token = speed::Cancel::default();
        let staged = prepare(&p, &dir, &token, &AtomicUsize::default(), w.view, None).unwrap();
        assert_eq!(
            staged
                .rows
                .iter()
                .filter(|row| row.2 == Change::Changed)
                .count(),
            12
        );
        assert_eq!(
            staged
                .rows
                .iter()
                .filter(|row| row.2 == Change::Reused)
                .count(),
            788
        );
        assert_eq!(staged.pending.entries.len(), 24);
        assert_eq!(
            fingerprint(&dir.join("index.html")).unwrap(),
            p.web.sites[0].index
        );
        let next = staged.install(&p, &token, &AtomicUsize::default()).unwrap();
        assert_eq!(next.reused, 788);
        assert_eq!(next.site.photos.len(), 800);
        let index = dir.join("index.html");
        let html = fs::read_to_string(&index).unwrap();
        assert!(!html.contains("private note") && !html.contains("confidential-source"));
        assert!(!html.contains("keep this one"));
        assert_eq!(p.web.picked(6), Some("private note"));
        assert_eq!(p.web.picked(401), Some("keep this one"));
        for (key, photo) in &next.site.photos {
            let previous = p.web.sites[0].photos[key].filenames(key);
            let now = photo.filenames(key);
            assert!(photo.matches(key, &dir));
            for (file, old) in now.iter().zip(previous) {
                assert!(html.contains(file));
                if revised.contains(key) {
                    assert_ne!(file, &old);
                } else {
                    assert_eq!(file, &old);
                    assert_eq!(
                        fs::metadata(dir.join(file)).unwrap().modified().unwrap(),
                        marker
                    );
                }
            }
        }
        p.web.sites[0] = next.site;
        fs::remove_file(&paths[799]).unwrap();
        assert!(run(&p).is_err());
        assert_eq!(fs::read_to_string(index).unwrap(), html);
    }

    #[test]
    fn refresh_reuses_derivatives_preserves_favourites_and_rejects_missing_sources() {
        let lab = super::super::tests::Lab::new();
        let folder = lab.0.join("gallery");
        fs::create_dir(&folder).unwrap();
        let mut p = Project::default();
        p.web.id = "e".repeat(32);
        p.web.title = "Proof </script> test".into();
        let paths = (1..=3)
            .map(|i| lab.0.join(format!("confidential-filename-{i}.jpg")))
            .collect::<Vec<_>>();
        for path in &paths {
            image::RgbImage::from_pixel(100, 50, image::Rgb([20, 140, 100]))
                .save(path)
                .unwrap();
        }
        p.include(paths.clone(), false);
        p.items[0].caption = "private caption".into();
        let mut w = Workspace::default();
        views::apply(&mut w, 3, "");
        let run = |p: &Project| {
            build(
                p,
                &folder,
                &Default::default(),
                &AtomicUsize::default(),
                w.view,
            )
        };
        let first = run(&p).unwrap();
        assert_eq!(first.reused, 0);
        p.web.sites.push(first.site);
        let reply =
            json!({"project":p.web.id,"revision":1,"picks":{"P0002":"private retouch request"}});
        let incoming = p
            .web
            .read_reply(&serde_json::to_vec(&reply).unwrap())
            .unwrap();
        assert_eq!(ReplyReview::new(&p, incoming).apply(&mut p).unwrap(), 1);
        let mut invalid = reply.clone();
        invalid["picks"]["P0333"] = "unknown".into();
        assert!(
            p.web
                .read_reply(&serde_json::to_vec(&invalid).unwrap())
                .is_err()
        );
        p.items.reverse();
        let project_path = lab.0.join("proof.fbdelivery");
        p.save(&project_path, None).unwrap();
        let (mut p, _) = Project::load(&project_path).unwrap();
        let again = run(&p).unwrap();
        assert_eq!(again.reused, 3);
        p.web.sites[0] = again.site;
        assert_eq!(p.web.picked(2), Some("private retouch request"));
        let index = folder.join("index.html");
        let html = fs::read_to_string(&index).unwrap();
        assert!(html.contains("\"proof\":true"));
        assert!(html.find("\"id\":\"P0003\"").unwrap() < html.find("\"id\":\"P0001\"").unwrap());
        for private in [
            "confidential-filename",
            "private caption",
            "private retouch request",
            "Proof </script>",
        ] {
            assert!(!html.contains(private));
        }
        image::RgbImage::from_pixel(200, 100, image::Rgb([100, 10, 120]))
            .save(&paths[0])
            .unwrap();
        let third = run(&p).unwrap();
        assert_eq!(third.reused, 2);
        p.web.sites[0] = third.site;
        let intact = fs::read(&index).unwrap();
        let mut portfolio = w.view;
        portfolio.base = 2;
        assert!(
            build(
                &p,
                &folder,
                &Default::default(),
                &AtomicUsize::default(),
                portfolio
            )
            .is_err()
        );
        assert_eq!(fs::read(&index).unwrap(), intact);
        fs::remove_file(&paths[2]).unwrap();
        assert!(run(&p).is_err());
        assert_eq!(fs::read(index).unwrap(), intact);
    }
}

pub(super) fn render_pdf(
    prefs: &crate::output::Defaults,
    path: &Path,
    items: &[Item],
    token: &speed::Cancel,
    progress: impl FnMut(usize) -> Result<()>,
) -> Result<()> {
    let files: Vec<_> = items.iter().map(|item| item.path.clone()).collect();
    if items.iter().all(|item| item.version.is_none()) {
        return crate::output::delivery_sheet(prefs, path, &files, token, progress);
    }
    // A project may place several edits of one original on the same sheet.
    // The global slot index survives page breaks and determines copy identity.
    crate::output::delivery_sheet_with_edits(
        prefs,
        path,
        &files,
        token,
        |i| {
            let item = &items[i];
            item.current(0)
                .map(|(_, recipe)| recipe)
                .map_err(|why| format!("Photo {} · {why}", i + 1))
        },
        progress,
    )
}

#[cfg(test)]
mod pdf_tests;
