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
pub(super) fn run_one(
    item: &Item,
    dir: &Path,
    edge: u32,
    do_write: bool,
    cancel: &speed::Cancel,
) -> Result<(Status, Option<Publication>)> {
    if !item.path.is_file() {
        return Ok((Status::Missing, None));
    }
    let (revision, recipe) = item.current(edge)?;
    let status = inspect(item, dir, &revision)?;
    if !do_write || !status.queued() {
        return Ok((status, None));
    }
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
    stage(
        &output,
        &bytes,
        if status == Status::Changed {
            item.publication(dir).map(|p| p.hash)
        } else {
            None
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

pub(super) struct Job {
    rx: mpsc::Receiver<(usize, Status, Option<Publication>)>,
    pub cancel: speed::Cancel,
    pub done: usize,
    pub written: usize,
}
impl Drop for Job {
    fn drop(&mut self) {
        speed::stop(&self.cancel)
    }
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
            let sources: HashSet<_> = p
                .items
                .iter()
                .filter_map(|i| i.path.canonicalize().ok())
                .collect();
            for (index, item) in p.items.iter().enumerate() {
                if speed::cancelled(&token) {
                    break;
                }
                let (status, published) = if item
                    .file(&dir)
                    .canonicalize()
                    .is_ok_and(|f| sources.contains(&f))
                {
                    (Status::Blocked("Would replace source".into()), None)
                } else {
                    run_one(
                        item,
                        &dir,
                        p.edge,
                        write && allowed.contains(&item.id),
                        &token,
                    )
                    .unwrap_or_else(|e| (Status::Blocked(e), None))
                };
                if tx.send((index, status, published)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(j) = self.job.as_mut() else { return };
        loop {
            match j.rx.try_recv() {
                Ok((index, status, publi)) => {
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
                Err(mpsc::TryRecvError::Disconnected) => {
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
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(150));
                    break;
                }
            }
        }
    }
}
