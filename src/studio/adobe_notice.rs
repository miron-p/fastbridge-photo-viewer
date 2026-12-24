use super::*;
use std::sync::mpsc::{self, Receiver};

#[derive(Default)]
pub(super) struct Notice {
    checked: BTreeSet<PathBuf>,
    pending: Option<Receiver<(PathBuf, bool)>>,
    shown: Option<PathBuf>,
    review: Option<PathBuf>,
}

// All filesystem and catalog work runs away from the UI thread, and only after
// an editor exists. Failure to inspect simply leaves the image untouched.
fn contains_adobe_edits(path: &Path) -> bool {
    let Ok(db) = crate::desk::db() else {
        return false;
    };
    let existing: rusqlite::Result<bool> = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM recipes WHERE path=?1)",
        [crate::catalog::key(path)],
        |r| r.get(0),
    );
    if !matches!(existing, Ok(false)) {
        return false;
    }
    let mut cache = Default::default();
    let packet = match crate::metadata::migration_sidecar(path, &mut cache) {
        Ok(Some(xml)) => Some(xml),
        Ok(None) => crate::xmp::embedded_packet(path).and_then(|b| String::from_utf8(b).ok()),
        Err(_) => None,
    };
    packet
        .as_deref()
        .is_some_and(crate::develop::migration::has_develop)
}

impl Browser {
    pub(crate) fn adobe_encounter(&mut self, ctx: &egui::Context) {
        let current = self
            .editor
            .as_ref()
            .map(|e| e.file.clone())
            .or_else(|| self.studio.child.as_ref().map(|e| e.file.clone()));
        let browse_active = self.studio.browse_active();
        let notice = &mut self.studio.adobe_notice;
        if notice
            .shown
            .as_ref()
            .is_some_and(|p| Some(p) != current.as_ref())
        {
            notice.shown = None;
        }
        if let Some(rx) = &notice.pending {
            match rx.try_recv() {
                Ok((path, found)) => {
                    notice.pending = None;
                    if found && self.desk.offer_adobe_edits && current.as_ref() == Some(&path) {
                        notice.shown = Some(path);
                    } else if found && current.as_ref() != Some(&path) {
                        notice.checked.remove(&path);
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => notice.pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.desk.offer_adobe_edits && self.org.read_xmp && notice.pending.is_none() {
            if notice.checked.len() >= 1024 {
                notice.checked.clear();
            }
            if let Some(path) = current.clone().filter(|p| notice.checked.insert(p.clone())) {
                let (tx, rx) = mpsc::channel();
                let repaint = ctx.clone();
                std::thread::spawn(move || {
                    crate::speed::background_io();
                    let found = contains_adobe_edits(&path);
                    let _ = tx.send((path, found));
                    repaint.request_repaint();
                });
                notice.pending = Some(rx);
            }
        }
        if !self.migration.visible && !self.settings && !self.metadata.visible() {
            if let Some(path) = notice.shown.clone() {
                egui::Window::new("Saved XMP settings found")
                .collapsible(false).resizable(false).show(ctx, |ui| {
                    ui.label(format!("{} has saved XMP Develop settings.", crate::name(&path)));
                    ui.label("Review compatible settings in the Adobe Migration Report after returning to Browse.");
                    ui.horizontal(|ui| {
                        if ui.button("Review when back in Browse").clicked() {
                            notice.review = Some(path.clone());
                            notice.shown = None;
                        }
                        if ui.button("Continue").clicked() { notice.shown = None; }
                    });
                });
            }
        }
        if current.is_none()
            && browse_active
            && !self.migration.visible
            && !self.settings
            && !self.metadata.visible()
            && !self.files.visible()
            && !self.relink.visible()
            && !self.ingest.visible()
            && !self.merge.visible
            && self.gallery.is_none()
            && !self.places.visible
            && !self.desk.export_dialog.visible()
            && !self.desk.rename.open
            && !self.desk.compare.reviewing()
        {
            if let Some(path) = notice.review.take() {
                self.migration.open(vec![path], ctx);
            }
        }
    }
}
