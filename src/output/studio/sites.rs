//! A site is handed to Deliver for review. It is never a file-queue task.
use super::*;
use crate::{
    deliver::{CopyCheck, SiteDraft},
    metadata::{PhotoId, safe_id},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum SiteKind {
    Proof,
    Gallery,
}

impl SiteKind {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Proof => "Client Proofing",
            Self::Gallery => "Web Gallery",
        }
    }
}

impl Branch {
    pub(super) fn site(kind: SiteKind) -> Self {
        Self {
            site: Some(kind),
            title: kind.title().into(),
            ..Default::default()
        }
    }

    pub(super) fn validate_site(&self) -> Result<()> {
        if self.site.is_some()
            && (self.pdf.is_some()
                || self.edits != flow::Edits::Saved
                || self.adjust != Adjust::default())
        {
            return Err("Web branches use saved edits only. Use separate branches for adjustments and PDFs.".into());
        }
        Ok(())
    }
}

impl Studio {
    pub(super) fn site_settings(ui: &mut egui::Ui, b: &mut Branch, base: &Path) {
        ui.strong("Local site");
        for kind in [SiteKind::Proof, SiteKind::Gallery] {
            if ui.radio(b.site == Some(kind), kind.title()).clicked() {
                if b.site.is_some_and(|old| b.title == old.title()) {
                    b.title = kind.title().into();
                }
                b.site = Some(kind);
            }
        }
        ui.small("Each photo uses its saved edit or selected version. Choose an empty folder for this branch. After the dry run, open the draft in Deliver to review and publish locally.");
        ui.small("The branch name stays private. Set the public title in Deliver.");
        Self::destination(ui, b, base);
    }
}

struct Row {
    path: PathBuf,
    identity: PhotoId,
    version: Option<(String, CopyCheck)>,
}

pub(super) struct Site {
    kind: SiteKind,
    label: String,
    folder: PathBuf,
    canonical: PathBuf,
    folder_id: (u64, u64),
    rows: Vec<Row>,
}

fn empty_destination(folder: &Path) -> Result<PathBuf> {
    if crate::library::is_link(folder)
        || !folder.is_dir()
        || fs::read_dir(folder).map_err(err)?.next().is_some()
    {
        return Err("Choose an empty local folder without links for the new site.".into());
    }
    folder.canonicalize().map_err(err)
}

impl Site {
    pub(super) fn new(kind: SiteKind, branch: &Branch, folder: &Path) -> Result<Self> {
        let canonical =
            empty_destination(folder).map_err(|why| format!("{} · {why}", branch.title))?;
        Ok(Self {
            kind,
            label: branch.title.clone(),
            folder: folder.into(),
            canonical,
            folder_id: crate::ingest::directory_id(folder).map_err(err)?,
            rows: Vec::new(),
        })
    }
    pub(super) fn add(
        &mut self,
        input: &Input,
        check: Option<&CopyCheck>,
        receipts: &BTreeMap<&Path, PhotoId>,
    ) -> Result<()> {
        if self.rows.len() >= 5000 {
            return Err("A site supports up to 5000 photos.".into());
        }
        let identity = safe_id(&input.path)?;
        if receipts
            .get(input.path.as_path())
            .is_some_and(|original| original != &identity)
        {
            return Err("Imported photo changed. Recheck the selection.".into());
        }
        let version = match &input.version {
            Some(label) => Some((
                label.clone(),
                check
                    .cloned()
                    .ok_or("Confirm the named copy in Deliver first.")?,
            )),
            None => None,
        };
        let row = Row {
            path: input.path.clone(),
            identity,
            version,
        };
        row.check_version()?;
        self.rows.push(row);
        Ok(())
    }
    pub(super) fn count(&self) -> usize {
        self.rows.len()
    }
    fn verify(&self, stop: &speed::Cancel) -> Result<()> {
        if empty_destination(&self.folder)? != self.canonical
            || crate::ingest::directory_id(&self.folder).ok() != Some(self.folder_id)
        {
            return Err("Site destination changed. Repeat the dry run.".into());
        }
        for row in &self.rows {
            if speed::cancelled(stop) {
                return Err("Cancelled".into());
            }
            if safe_id(&row.path)? != row.identity {
                return Err(format!("{} changed. Repeat the dry run.", name(&row.path)));
            }
            row.check_version()?;
        }
        Ok(())
    }
    fn draft(&self) -> SiteDraft {
        SiteDraft {
            proof: self.kind == SiteKind::Proof,
            folder: self.folder.clone(),
            folder_id: self.folder_id,
            rows: self
                .rows
                .iter()
                .map(|r| (r.path.clone(), r.version.clone(), r.identity))
                .collect(),
        }
    }
}
impl Row {
    fn check_version(&self) -> Result<()> {
        if let Some((label, check)) = &self.version {
            crate::deliver::resolve_copy(
                &self.path,
                label,
                Some(check),
                develop::versions::delivery_versions,
            )?;
        }
        Ok(())
    }
}

impl Plan {
    pub(super) fn check_sites(&self) -> Result<()> {
        for (i, site) in self.sites.iter().enumerate() {
            if self.sites[..i]
                .iter()
                .any(|other| other.canonical == site.canonical)
            {
                return Err("Choose separate empty folders for each local site.".into());
            }
            for batch in &self.batches {
                if batch
                    .folder
                    .canonicalize()
                    .map_err(err)?
                    .starts_with(&site.canonical)
                {
                    return Err("Keep exported images and PDFs outside the site folder.".into());
                }
            }
        }
        Ok(())
    }
}

impl Studio {
    pub(super) fn site_actions(&mut self, ui: &mut egui::Ui, busy: bool, notice: &mut String) {
        let Some(plan) = &self.plan else { return };
        if plan.sites.is_empty() {
            return;
        }
        let mut selected = None;
        // Reviewing a site never launches a file queue. Existing JPEG/PDF
        // outputs from a previous run need not block an independent draft.
        let mut button = |ui: &mut egui::Ui, i: usize, site: &Site| {
            let label = if site.label.trim().is_empty() {
                site.kind.title()
            } else {
                site.label.as_str()
            };
            if ui
                .add_enabled(
                    !busy,
                    egui::Button::new(format!("Review {} in Deliver… ({})", label, site.count()))
                        .truncate(),
                )
                .on_hover_text(format!(
                    "{} · {}\nOpen a new project without publishing. Run any file outputs first.",
                    site.kind.title(),
                    site.folder.display()
                ))
                .clicked()
            {
                selected = Some(i);
                if plan.sites.len() > 1 {
                    ui.close_menu();
                }
            }
        };
        if plan.sites.len() == 1 {
            button(ui, 0, &plan.sites[0]);
        } else {
            ui.menu_button(
                format!("Review in Deliver… ({} sites)", plan.sites.len()),
                |ui| {
                    ui.set_max_width(360.);
                    egui::ScrollArea::vertical()
                        .max_height(240.)
                        .show(ui, |ui| {
                            for (i, site) in plan.sites.iter().enumerate() {
                                ui.push_id(i, |ui| button(ui, i, site));
                            }
                        });
                },
            );
        }
        if let Some(index) = selected {
            self.review_site(index, ui.ctx(), notice);
        }
    }

    fn review_site(&mut self, index: usize, ctx: &egui::Context, notice: &mut String) {
        let mut plan = self.plan.take().unwrap();
        let stop = speed::Cancel::default();
        let token = stop.clone();
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        match std::thread::Builder::new()
            .name("workflow-site-check".into())
            .spawn(move || {
                let result = plan.sites[index].verify(&token);
                plan.ready_site = Some(index);
                let _ = tx.send(result.map(|_| plan));
                wake.request_repaint();
            }) {
            Ok(_) => {
                self.pending = Some(Pending {
                    stop,
                    rx,
                    launching: false,
                })
            }
            Err(e) => *notice = err(e),
        }
    }
}

impl Dialog {
    pub(crate) fn proof_smoke_start(&mut self, dir: PathBuf) {
        let mut branch = Branch::site(SiteKind::Proof);
        branch.folder = Some(dir);
        self.studio
            .get_or_insert_with(Default::default)
            .replace("Local proof".into(), vec![branch]);
        // Use the ordinary one-shot dry run, including the project copy checks.
        self.import_review = true;
    }

    pub(crate) fn proof_smoke_check(&mut self, ctx: &egui::Context) {
        let s = self.studio.as_mut().unwrap();
        if s.pending.is_some() {
            return;
        }
        let plan = s
            .plan
            .as_ref()
            .unwrap_or_else(|| panic!("Proof dry run failed: {}", self.notice));
        assert!(plan.batches.is_empty() && plan.sites.len() == 1);
        let rows = &plan.sites[0].rows;
        assert_eq!(rows.len(), 2);
        assert!(rows[0].version.is_some() && rows[1].version.is_none());
        println!("PROOF_WORKFLOW_CHECK,2");
        s.review_site(0, ctx, &mut self.notice);
    }

    #[cfg(test)]
    pub(crate) fn proof_test_draft(
        &self,
        paths: &[PathBuf],
        dir: &Path,
        active: Recipe,
    ) -> Result<SiteDraft> {
        let inputs = paths
            .iter()
            .enumerate()
            .map(|(i, path)| Input {
                path: path.clone(),
                version: self.project_versions.get(&i).cloned(),
                stars: 0,
                label: String::new(),
            })
            .collect();
        let mut branch = Branch::site(SiteKind::Proof);
        branch.folder = Some(dir.to_owned());
        let plan = inspect_project(
            inputs,
            vec![branch],
            dir.to_owned(),
            paths[0].clone(),
            active,
            &Default::default(),
            &self.project_copy_checks,
            None,
        )?;
        plan.check_sites()?;
        plan.sites[0].verify(&Default::default())?;
        Ok(plan.sites[0].draft())
    }

    pub(crate) fn take_site(&mut self) -> Option<SiteDraft> {
        let plan = self.studio.as_mut()?.plan.as_mut()?;
        let i = plan.ready_site.take()?;
        Some(plan.sites.get(i)?.draft())
    }
    pub(crate) fn site_error(&mut self, why: String) {
        self.notice = why;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, Pos2, RawInput, Rect, vec2};

    #[test]
    fn filtered_proof_requires_review_before_deliver_and_detects_changes() {
        let root = std::env::temp_dir().join(format!(
            "fb-local-proof-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let folder = root.join("site");
        fs::create_dir_all(&folder).unwrap();
        let photos = [
            root.join("first.png"),
            root.join("second.png"),
            root.join("third.png"),
        ];
        for p in &photos {
            image::RgbImage::new(32, 18).save(p).unwrap();
        }
        let inputs = || {
            photos
                .iter()
                .enumerate()
                .map(|(i, path)| Input {
                    version: None,
                    path: path.clone(),
                    stars: [2, 5, 4][i],
                    label: "Red".into(),
                })
                .collect()
        };
        let mut branch = Branch::site(SiteKind::Proof);
        branch.folder = Some(folder.clone());
        branch.stars = 4;
        branch.extension = "png".into();
        let run = |branches| {
            inspect(
                inputs(),
                branches,
                root.clone(),
                photos[0].clone(),
                Default::default(),
                &Default::default(),
            )
        };
        let plan = run(vec![branch.clone(), Branch::proof()]).unwrap();
        assert_eq!(plan.sites.len(), 1);
        assert_eq!(plan.batches.len(), 1);
        let draft = plan.sites[0].draft();
        assert_eq!(draft.rows.len(), 2);
        assert_eq!(draft.rows[0].0, photos[1]);
        assert_eq!(draft.rows[1].0, photos[2]);
        assert!(draft.proof);
        assert!(run(vec![branch.clone(), branch.clone()]).is_err());
        let mut disabled = branch.clone();
        disabled.disconnected = true;
        assert!(run(vec![disabled]).unwrap().sites.is_empty());
        let mut invalid = branch.clone();
        invalid.edits = flow::Edits::Active;
        assert!(run(vec![invalid]).is_err());
        let portable = serde_json::to_string(&branch).unwrap();
        assert!(!portable.contains("fb-local-proof-"));
        assert_eq!(
            serde_json::from_str::<Branch>(&portable).unwrap().site,
            branch.site
        );
        let ctx = egui::Context::default();
        let mut studio = Studio {
            plan: Some(plan),
            ..Default::default()
        };
        let frame = |studio: &mut Studio, events: Vec<Event>| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760., 460.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        studio.site_actions(ui, false, &mut String::new());
                    });
                },
            )
        };
        frame(&mut studio, vec![]);
        let out = frame(&mut studio, vec![]);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().contains("in Deliver") => {
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    s.clip_rect.contains_rect(rect).then_some(rect.center())
                }
                _ => None,
            })
            .expect("visible handoff button");
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(&mut studio, vec![Event::PointerMoved(pos), button(true)]);
        frame(&mut studio, vec![button(false)]);
        let pending = studio.pending.take().unwrap();
        let plan = pending
            .rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        assert_eq!(plan.ready_site, Some(0));
        studio.plan = Some(plan);
        let mut dialog = Dialog {
            studio: Some(Box::new(studio)),
            ..Default::default()
        };
        let mut delivery = crate::deliver::Workspace::default();
        delivery
            .accept_site(dialog.take_site().unwrap(), &ctx)
            .unwrap();
        assert!(dialog.take_site().is_none());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        let site = &dialog.studio.as_ref().unwrap().plan.as_ref().unwrap().sites[0];
        let detached = root.join("detached");
        fs::rename(&folder, &detached).unwrap();
        assert!(site.verify(&Default::default()).is_err());
        fs::create_dir(&folder).unwrap();
        assert!(site.verify(&Default::default()).is_err());
        fs::remove_dir(&folder).unwrap();
        fs::rename(&detached, &folder).unwrap();
        site.verify(&Default::default()).unwrap();
        let outside = folder.join("private.txt");
        fs::write(&outside, b"external").unwrap();
        assert!(site.verify(&Default::default()).is_err());
        assert!(run(vec![branch.clone()]).is_err());
        fs::remove_file(outside).unwrap();
        fs::write(&photos[1], b"changed").unwrap();
        assert!(site.verify(&Default::default()).is_err());
        assert!(!root.join("Proof.pdf").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn compact_flowchart_adds_gallery_and_completes_the_review_request() {
        let root = std::env::temp_dir().join(format!(
            "fb-gallery-handoff-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let folder = root.join("site");
        fs::create_dir_all(&folder).unwrap();
        let file = root.join("test.png");
        image::RgbImage::new(32, 18).save(&file).unwrap();
        let mut dialog = Dialog::default();
        views::apply(&mut dialog, views::FLOW, "");
        dialog.folder = root.clone();
        let ctx = egui::Context::default();
        let org = crate::organize::Organizer::isolated(ctx.clone());
        dialog.studio = Some(Box::new(Studio {
            loaded: true,
            branches: vec![Branch::proof()],
            ..Default::default()
        }));
        let frame = |d: &mut Dialog, events: Vec<Event>| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760., 460.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        d.workflow_workspace(
                            ui,
                            &file,
                            &[],
                            Recipe::default(),
                            &mut String::new(),
                            &org,
                        );
                    });
                },
            )
        };
        let click = |d: &mut Dialog, text: &str| {
            frame(d, vec![]);
            let out = frame(d, vec![]);
            let pos = out
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text().starts_with(text) => {
                        let r = Rect::from_min_size(t.pos, t.galley.size());
                        s.clip_rect.contains_rect(r).then_some(r.center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {text} in compact Flowchart"));
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(d, vec![Event::PointerMoved(pos), button(true)]);
            frame(d, vec![button(false)]);
        };
        click(&mut dialog, "+ Web Gallery");
        let s = dialog.studio.as_mut().unwrap();
        assert_eq!(s.branches.len(), 2);
        assert!(s.node == flow::Node::Output);
        s.branches[1].folder = Some(folder.clone());
        let wait = |d: &mut Dialog| {
            let deadline = std::time::Instant::now() + Duration::from_secs(8);
            while d.studio.as_ref().unwrap().pending.is_some() {
                assert!(std::time::Instant::now() < deadline);
                frame(d, vec![]);
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(d.studio.as_ref().unwrap().plan.is_some(), "{}", d.notice);
        };
        click(&mut dialog, "Dry run workflow");
        wait(&mut dialog);
        assert!(dialog.take_site().is_none());
        click(&mut dialog, "Review Web Gallery in Deliver");
        wait(&mut dialog);
        let draft = dialog.take_site().unwrap();
        assert!(!draft.proof);
        assert_eq!(draft.rows[0].0, file);
        assert!(!dialog.busy() && dialog.queue.is_empty());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        assert!(!root.join("Proof.pdf").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
