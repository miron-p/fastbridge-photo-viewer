use super::*;
use image::ImageEncoder;
use std::io::ErrorKind;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Status {
    New,
    Changed,
    Current,
    Missing,
    Blocked(String),
}
impl Status {
    pub fn label(&self) -> &str {
        match self {
            Self::New => "New",
            Self::Changed => "Changed",
            Self::Current => "Published",
            Self::Missing => "Missing",
            Self::Blocked(e) => e,
        }
    }
    pub fn queued(&self) -> bool {
        matches!(self, Self::Changed | Self::New)
    }
}
fn inspect(item: &Item, dir: &Path, revision: &Revision) -> Result<Status> {
    let out = item.file(dir);
    match out.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Status::New),
        Err(e) => Err(err(e)),
        Ok(_) => {
            let prev = item.publication(dir).ok_or("Name already in use")?;
            if fingerprint(&out)? != prev.hash {
                return Err("Destination modified externally".into());
            }
            Ok(if &prev.revision == revision {
                Status::Current
            } else {
                Status::Changed
            })
        }
    }
}
pub(super) type FolderId = (u64, u64);
const RECONNECT: &str = "JPEG destination changed or disconnected. Reconnect or choose a folder, then check changes again.";

fn folder_id(dir: &Path) -> Result<FolderId> {
    dir.canonicalize()
        .and_then(|path| crate::ingest::directory_id(&path))
        .map_err(|_| RECONNECT.to_owned())
}

fn verify(dir: &Path, expected: FolderId) -> Result<()> {
    if folder_id(dir)? != expected {
        return Err(RECONNECT.into());
    }
    Ok(())
}

pub(super) fn run_one(
    item: &Item,
    dir: &Path,
    edge: u32,
    approved: Option<FolderId>,
    cancel: &speed::Cancel,
) -> Result<(Status, Option<Publication>)> {
    if !item.path.is_file() {
        return Ok((Status::Missing, None));
    }
    let (revision, recipe) = item.current(edge)?;
    let status = inspect(item, dir, &revision)?;
    let Some(folder) = approved.filter(|_| status.queued()) else {
        return Ok((status, None));
    };
    verify(dir, folder)?;
    let pixels = develop::edited_pixels(&item.path, recipe, edge, cancel)?;
    let mut bytes = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 92);
    enc.set_icc_profile(crate::colour::Space::Srgb.bytes()?)
        .map_err(err)?;
    enc.encode_image(&image::DynamicImage::ImageRgba8(pixels).to_rgb8())
        .map_err(err)?;
    if item.current(edge)?.0 != revision || speed::cancelled(cancel) {
        return Err("Cancelled or changed during render".into());
    }
    let output = item.file(dir);
    stage_checked(
        &output,
        &bytes,
        if status == Status::Changed {
            item.publication(dir).map(|p| p.hash)
        } else {
            None
        },
        || {
            if speed::cancelled(cancel) {
                return Err("Cancelled".into());
            }
            verify(dir, folder)
        },
    )?;
    Ok((
        Status::Current,
        Some(Publication {
            revision,
            output,
            hash: hash(&bytes),
        }),
    ))
}

enum Update {
    Row(usize, Status, Option<Publication>),
    Finished(Result<FolderId>),
}

pub(super) struct Job {
    rx: mpsc::Receiver<Update>,
    pub cancel: speed::Cancel,
    pub done: usize,
    pub written: usize,
}
impl Drop for Job {
    fn drop(&mut self) {
        speed::stop(&self.cancel)
    }
}
// Keep the identity from Check changes for the whole publication. A mount
// point can be writable again even though the reviewed disk has gone away.
fn batch(
    project: &Project,
    dir: &Path,
    reviewed: Option<FolderId>,
    allowed: &HashSet<u64>,
    token: &speed::Cancel,
    mut report: impl FnMut(Update) -> Result<()>,
) -> Result<FolderId> {
    let folder = folder_id(dir)?;
    if reviewed.is_some_and(|id| id != folder) {
        return Err(RECONNECT.into());
    }
    let sources: HashSet<_> = project
        .items
        .iter()
        .filter_map(|i| i.path.canonicalize().ok())
        .collect();
    for (index, item) in project.items.iter().enumerate() {
        if speed::cancelled(token) {
            break;
        }
        let (status, published) = if item
            .file(dir)
            .canonicalize()
            .is_ok_and(|f| sources.contains(&f))
        {
            (Status::Blocked("Would replace source".into()), None)
        } else {
            let approved = reviewed.filter(|_| allowed.contains(&item.id));
            match run_one(item, dir, project.edge, approved, token) {
                Ok(row) => row,
                Err(e) if e == RECONNECT => return Err(e),
                Err(e) => {
                    verify(dir, folder)?;
                    (Status::Blocked(e), None)
                }
            }
        };
        report(Update::Row(index, status, published))?;
    }
    verify(dir, folder)?;
    Ok(folder)
}

impl Workspace {
    pub fn run(&mut self, ctx: egui::Context, write: bool) {
        let Some(dir) = self.destination.clone() else {
            return;
        };
        if self.public_folder(&dir) {
            self.status.clear();
            self.destination = None;
            self.note =
                "Choose a JPEG destination outside your web gallery and proof folders.".into();
            return;
        }
        let reviewed = self.reviewed_jpeg_folder.take();
        if write && (reviewed.is_none() || self.status.len() != self.project.items.len()) {
            self.status.clear();
            self.note = "Check changes before publishing JPEGs.".into();
            return;
        }
        let reviewed = reviewed.filter(|_| write);
        let (tx, rx) = mpsc::channel();
        let token: speed::Cancel = Default::default();
        self.job = Some(Job {
            rx,
            cancel: token.clone(),
            done: 0,
            written: 0,
        });
        let mut p = self.project.clone();
        if self.view.base == 6 && self.view.prefs.reuse {
            p.edge = self.view.prefs.edge;
        }
        let allowed: HashSet<_> = self
            .status
            .iter()
            .filter(|(_, s)| s.queued())
            .map(|(id, _)| *id)
            .collect();
        self.status.clear();
        self.note.clear();
        std::thread::spawn(move || {
            speed::background_io();
            let result = batch(&p, &dir, reviewed, &allowed, &token, |update| {
                tx.send(update).map_err(|_| "Delivery closed".to_owned())?;
                ctx.request_repaint();
                Ok(())
            });
            let _ = tx.send(Update::Finished(result));
            ctx.request_repaint();
        });
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(j) = self.job.as_mut() else { return };
        loop {
            let update = match j.rx.try_recv() {
                Ok(update) => update,
                Err(mpsc::TryRecvError::Disconnected) => Update::Finished(Err(
                    "JPEG publication interrupted. Check changes again.".into(),
                )),
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(150));
                    break;
                }
            };
            match update {
                Update::Row(index, status, publi) => {
                    if let Some(item) = self.project.items.get_mut(index) {
                        if let Some(p) = publi {
                            item.record(p);
                            self.dirty = true;
                            j.written += 1;
                        }
                        self.status.insert(item.id, status);
                    }
                    j.done += 1;
                }
                Update::Finished(Err(reason)) => {
                    self.status.clear();
                    self.note = format!("{reason} {} written.", j.written);
                    if j.written > 0 {
                        self.note
                            .push_str(" Save the project to keep publication history.");
                    }
                    self.job = None;
                    break;
                }
                Update::Finished(Ok(folder)) => {
                    self.reviewed_jpeg_folder = Some(folder);
                    let blocked = self
                        .status
                        .values()
                        .filter(|s| matches!(s, Status::Blocked(_) | Status::Missing))
                        .count();
                    self.note = format!(
                        "{} checked · {} written · {} unavailable{}",
                        j.done,
                        j.written,
                        blocked,
                        if speed::cancelled(&j.cancel) {
                            " · Cancelled"
                        } else if j.written > 0 {
                            " · Save project to keep publication history"
                        } else {
                            ""
                        }
                    );
                    self.job = None;
                    break;
                }
            }
        }
    }
}

#[test]
fn jpeg_batch_stops_when_the_destination_changes_between_photos() {
    let lab = super::tests::Lab::new();
    let dir = lab.0.join("client");
    let offline = lab.0.join("offline");
    std::fs::create_dir(&dir).unwrap();
    let mut project = Project::default();
    let paths = [lab.0.join("first.jpg"), lab.0.join("second.jpg")];
    for path in &paths {
        image::RgbImage::new(120, 80).save(path).unwrap();
    }
    project.include(paths.to_vec(), true);
    let allowed = project.items.iter().map(|i| i.id).collect();
    let reviewed = folder_id(&dir).unwrap();
    let mut rows = 0;
    let result = batch(
        &project,
        &dir,
        Some(reviewed),
        &allowed,
        &Default::default(),
        |event| {
            assert!(matches!(event, Update::Row(0, Status::Current, Some(_))));
            rows += 1;
            std::fs::rename(&dir, &offline).unwrap();
            std::fs::create_dir(&dir).unwrap();
            Ok(())
        },
    );
    assert_eq!(result.unwrap_err(), RECONNECT);
    assert_eq!(rows, 1);
    assert!(project.items[0].file(&offline).is_file());
    assert!(!project.items[1].file(&offline).exists());
    assert_eq!(std::fs::read_dir(dir).unwrap().count(), 0);
}
