//! A reviewed branch becomes a new private project. The ordinary Deliver
//! review and publish controls remain the only path to writing a website.
use super::*;

pub(super) type SiteRow = (
    PathBuf,
    Option<(String, CopyCheck)>,
    crate::metadata::PhotoId,
);

#[derive(Clone, Debug)]
pub(crate) struct SiteDraft {
    pub(crate) proof: bool,
    pub(crate) folder: PathBuf,
    pub(crate) folder_id: (u64, u64),
    pub(crate) rows: Vec<SiteRow>,
}

impl SiteDraft {
    fn validate(&self) -> Result<()> {
        if !(1..=5000).contains(&self.rows.len()) {
            return Err("Choose 1–5000 photos for the site.".into());
        }
        if !self.folder.is_absolute() {
            return Err("Choose a local site folder in Workflow.".into());
        }
        // The worker checks files and destinations. Keep filesystem and
        // recipe reads out of this UI handoff, even for removable drives.
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        for (path, copy, _) in &self.rows {
            if !path.is_absolute() || path.starts_with(&self.folder) {
                return Err("Choose a site folder separate from the source photos.".into());
            }
            if let Some((name, check)) = copy {
                if name.trim().is_empty() {
                    return Err("Choose a named copy in Deliver and repeat the dry run.".into());
                }
                if let Some(id) = &check.id {
                    if id.len() != 32
                        || !id
                            .bytes()
                            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                    {
                        return Err("Invalid named copy identity.".into());
                    }
                    if !ids.insert((path, id)) {
                        return Err("The branch includes the same copy twice.".into());
                    }
                }
            }
            if !names.insert((path, copy.as_ref().map(|(name, _)| name))) {
                return Err("The branch includes the same edit twice.".into());
            }
        }
        Ok(())
    }
}

impl Workspace {
    pub(crate) fn ready_for_handoff(&self) -> Result<()> {
        if self.closing
            || self.job.is_some()
            || self.web_job.is_some()
            || self.confirm.is_some()
            || self.reply_review.is_some()
            || self.reply_paste.is_some()
        {
            return Err("Finish the current job or review in Deliver first.".into());
        }
        Ok(())
    }

    // Develop has committed this version. Output rechecks its identity and
    // digest before rendering, just as for Project → Copy.
    pub(crate) fn accept_copy(
        &mut self,
        path: PathBuf,
        label: String,
        check: CopyCheck,
    ) -> Result<()> {
        self.ready_for_handoff()?;
        let id = check
            .id
            .filter(|id| {
                id.len() == 32
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            })
            .ok_or("Save the named copy before sending it to Deliver.")?;
        if !path.is_absolute() || label.trim().is_empty() || label.chars().any(char::is_control) {
            return Err("Choose a saved photo and named copy first.".into());
        }
        if self
            .web_destination
            .as_ref()
            .is_some_and(|dir| path.starts_with(dir))
        {
            return Err("Choose a site folder separate from the source photos.".into());
        }
        let count = self.project.items.len();
        let (index, changed) = self.project.receive_copy(path, label, check.digest, id)?;
        self.choose_frame(index);
        self.slide = None;
        self.copies = None;
        if changed {
            self.dirty = true;
            self.proxies = None;
            self.status.remove(&self.project.items[index].id);
        }
        self.note = if index == count {
            "Added the saved copy to this project. Review before publishing."
        } else if changed {
            "Updated the saved copy. Review it before publishing again."
        } else {
            "Selected the saved copy already in this project."
        }
        .into();
        Ok(())
    }

    pub(crate) fn accept_site(&mut self, draft: SiteDraft, ctx: &egui::Context) -> Result<()> {
        self.ready_for_handoff()?;
        if self.dirty {
            return Err("Save the current project in Deliver before opening a new site.".into());
        }
        draft.validate()?;
        let mut fresh = Self {
            project: Project::from_site_rows(draft.rows),
            web_destination: Some(draft.folder),
            workflow_folder_id: Some(draft.folder_id),
            dirty: true,
            ..Default::default()
        };
        views::apply(&mut fresh, if draft.proof { 3 } else { 2 }, "");
        fresh.note = format!(
            "Workflow · {} photos. Choose {} to check the site before publishing.",
            fresh.project.items.len(),
            fresh.web_action()
        );
        *self = fresh;
        ctx.request_repaint();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deliver::tests::Lab;
    use std::fs;

    fn draft(dir: &Path) -> SiteDraft {
        let path = dir.join("portrait.nef");
        fs::create_dir(dir.join("web")).unwrap();
        SiteDraft {
            proof: true,
            folder: dir.join("web"),
            folder_id: crate::ingest::directory_id(&dir.join("web")).unwrap(),
            rows: vec![
                (
                    path.clone(),
                    Some((
                        "Print".into(),
                        CopyCheck {
                            digest: 53,
                            id: Some("a".repeat(32)),
                        },
                    )),
                    (1, 2, 3, 4),
                ),
                (path, None, (1, 2, 3, 4)),
            ],
        }
    }

    fn check(id: &str, digest: u64) -> CopyCheck {
        CopyCheck {
            id: Some(id.repeat(32)),
            digest,
        }
    }

    #[test]
    fn develop_copy_keeps_project_order_and_follows_identity_across_rename() {
        let lab = Lab::new();
        let path = lab.0.join("photo.nef");
        let mut w = Workspace::default();
        w.include(vec![path.clone()], false);
        w.project.items[0].caption = "Private caption".into();
        w.accept_copy(path.clone(), "Print".into(), check("a", 1))
            .unwrap();
        assert_eq!((w.page, w.reveal), (Some(1), Some(1)));
        assert!(w.dirty && w.project.items[0].version.is_none());
        assert_eq!(w.project.items[0].caption, "Private caption");
        w.project.web.picks.insert("P0002".into(), "Client".into());
        w.dirty = false;
        w.accept_copy(path.clone(), "Print".into(), check("a", 1))
            .unwrap();
        assert!(!w.dirty);
        w.accept_copy(path.clone(), "New".into(), check("a", 2))
            .unwrap();
        assert!(w.dirty && w.note.contains("Review"));
        assert_eq!(w.project.items.len(), 2);
        assert_eq!(w.project.items[1].id, 2);
        assert_eq!(w.project.items[1].copy_hash, Some(2));
        assert_eq!(w.project.web.picks["P0002"], "Client");
        w.accept_copy(path, "New".into(), check("b", 3)).unwrap();
        assert_eq!(w.project.items[2].id, 3);
        assert_eq!(w.project.items[1].copy_hash, Some(2));
        let file = lab.0.join("copies.fbdelivery");
        w.project.save(&file, None).unwrap();
        let (project, _) = Project::load(&file).unwrap();
        let copies = project.workflow_rows(false).workflow_copies();
        assert!(copies[0].is_none());
        for (index, id, digest) in [(1, "a", 2), (2, "b", 3)] {
            let (label, check) = copies[index].as_ref().unwrap();
            assert_eq!(label, "New");
            let check = check.as_ref().unwrap();
            assert_eq!(check.id, Some(id.repeat(32)));
            assert_eq!(check.digest, digest);
        }
    }

    #[test]
    fn develop_copy_rejects_busy_or_unidentified_input_without_changing_draft() {
        let lab = Lab::new();
        let path = lab.0.join("photo.nef");
        let mut w = Workspace::default();
        w.confirm = Some(Confirm::Open);
        assert!(
            w.accept_copy(path.clone(), "A".into(), check("a", 1))
                .is_err()
        );
        w.confirm = None;
        assert!(
            w.accept_copy(
                path.clone(),
                "A".into(),
                CopyCheck {
                    id: None,
                    digest: 1
                }
            )
            .is_err()
        );
        assert!(w.project.items.is_empty() && !w.dirty && w.page.is_none());
        w.accept_copy(path, "A".into(), check("a", 1)).unwrap();
        assert_eq!(w.project.items.len(), 1);
        assert_eq!(w.project.items[0].id, 1);
        assert_eq!(w.project.items[0].version.as_deref(), Some("A"));
    }

    #[test]
    fn site_handoff_keeps_slots_private_and_requires_explicit_review() {
        let lab = Lab::new();
        let ctx = egui::Context::default();
        let mut w = Workspace::default();
        let file = lab.0.join("old.fbdelivery");
        w.project.web.title = "Old client".into();
        w.project.web.picks.insert("P0001".into(), "Private".into());
        w.file = Some((file.clone(), w.project.save(&file, None).unwrap()));
        let before = fs::read(&file).unwrap();
        let mut d = draft(&lab.0);
        for proof in [true, false] {
            d.proof = proof;
            w.accept_site(d.clone(), &ctx).unwrap();
            assert!(w.dirty && w.file.is_none() && w.web_job.is_none());
            assert_eq!(w.view.base, if proof { 3 } else { 2 });
            assert!(w.web_mode && w.note.contains(w.web_action()));
            assert_eq!(w.web_destination.as_ref(), Some(&d.folder));
            assert_eq!(w.page, Some(0));
            assert!(w.project.web.title.is_empty() && w.project.web.picks.is_empty());
            assert_eq!(w.project.items[0].copy_hash, Some(53));
            assert_eq!(w.project.items[0].version.as_deref(), Some("Print"));
            assert!(w.project.items[1].version.is_none());
            w.project.include(vec![lab.0.join("more.jpg")], false);
            assert_eq!(
                w.project.items.iter().map(|i| i.id).collect::<Vec<_>>(),
                [1, 2, 3]
            );
            assert!(fs::read_dir(&d.folder).unwrap().next().is_none());
            assert_eq!(fs::read(&file).unwrap(), before);
            w.new_project();
        }
    }

    #[test]
    fn site_handoff_rejects_bad_drafts_and_protects_pending_changes() {
        let lab = Lab::new();
        let mut w = Workspace::default();
        let ctx = egui::Context::default();
        let original = lab.0.join("keep.png");
        w.include(vec![original.clone()], false);
        let d = draft(&lab.0);
        assert!(w.accept_site(d.clone(), &ctx).unwrap_err().contains("Save"));
        w.dirty = false;
        w.confirm = Some(Confirm::Open);
        assert!(w.accept_site(d.clone(), &ctx).is_err());
        w.confirm = None;
        for count in [0, 5001] {
            let mut invalid = d.clone();
            invalid.rows = vec![d.rows[1].clone(); count];
            assert!(w.accept_site(invalid, &ctx).unwrap_err().contains("5000"));
        }
        let mut duplicated = d.clone();
        duplicated.rows.push(d.rows[0].clone());
        duplicated.rows[2].1.as_mut().unwrap().0 = "Renamed".into();
        assert!(w.accept_site(duplicated, &ctx).is_err());
        let mut duplicate_working = d.clone();
        duplicate_working.rows.push(d.rows[1].clone());
        assert!(w.accept_site(duplicate_working, &ctx).is_err());
        let mut unsafe_dir = d;
        unsafe_dir.folder = lab.0.clone();
        assert!(w.accept_site(unsafe_dir, &ctx).is_err());
        assert_eq!(w.project.items.len(), 1);
        assert_eq!(w.project.items[0].path, original);
    }
}
