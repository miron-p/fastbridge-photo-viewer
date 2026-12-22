//! Explicit one-version handoff. Keep the Browse selection and master separate.
use super::*;

pub(super) struct SavedCopy {
    pub(super) path: PathBuf,
    label: String,
    check: deliver::CopyCheck,
    recipe: develop::Recipe,
}

fn proof_home() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("GRAINSTRIDE_DATA_HOME").expect("isolated profile"));
    let root = home.canonicalize().unwrap();
    assert_eq!(
        std::env::current_dir().unwrap().canonicalize().unwrap(),
        root
    );
    for folder in ["photos", "proof", "target"] {
        let path = root.join(folder);
        assert_eq!(path.canonicalize().unwrap(), path);
    }
    root
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Decision {
    Wait,
    Cancel,
    Send,
}

fn confirm(
    ctx: &egui::Context,
    page: Page,
    label: &str,
    dirty: usize,
    blocked: Option<&str>,
) -> Decision {
    let mut decision = Decision::Wait;
    let modal = egui::Modal::new("send-develop-copy".into()).show(ctx, |ui| {
        ui.set_width(390_f32.min(ctx.screen_rect().width() - 48.));
        ui.heading(format!("Send version to {}?", page.title()));
        ui.strong(format!("“{label}”"));
        if let Some(reason) = blocked {
            ui.colored_label(ui.visuals().warn_fg_color, reason);
        } else {
            ui.label(if page == Page::Workflow {
                "Save this version and use it as the only Workflow input. Review the dry run before starting."
            } else {
                "Save this version and add it to the current Deliver project. If already included, update its edits and keep its proof number. Nothing will be published."
            });
            if dirty > 0 {
                let noun = if dirty == 1 { "photo" } else { "photos" };
                ui.label(format!("Leaving Develop will also save working edits on {dirty} {noun}. Only the named version will be sent."));
            } else {
                ui.small("The working edit and Browse selection stay unchanged.");
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Keep editing").clicked() {
                decision = Decision::Cancel;
            }
            if blocked.is_none() && ui.button(if dirty == 0 { "Save version and send" } else { "Save all and send version" }).clicked() {
                decision = Decision::Send;
            }
        });
    });
    if modal.should_close() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        Decision::Cancel
    } else {
        decision
    }
}

impl Browser {
    pub(super) fn copy_handoff_prompt(&mut self, ctx: &egui::Context, page: Page) -> bool {
        let e = self.editor.as_mut().unwrap();
        let dirty = e.pending_working_edits();
        let blocked = if !e.can_send_copy() {
            Some("Finish reviewing this version first.".to_owned())
        } else if self.desk.export_dialog.retained() || self.desk.export_dialog.busy() {
            Some("Finish the current output job first.".to_owned())
        } else if page == Page::Deliver {
            self.delivery.ready_for_handoff().err()
        } else {
            None
        };
        // Keep the preview visible, but do not pass modal keys through to Develop.
        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(t) = &e.texture {
                ui.centered_and_justified(|ui| {
                    ui.add(
                        egui::Image::new(t)
                            .max_size(ui.available_size())
                            .maintain_aspect_ratio(true),
                    );
                });
            }
        });
        let answer = confirm(
            ctx,
            page,
            e.named.editing_name().unwrap_or_default(),
            dirty,
            blocked.as_deref(),
        );
        if answer == Decision::Wait {
            return true;
        }
        self.studio.copy_prompt = None;
        ctx.request_repaint();
        if answer == Decision::Cancel {
            return true;
        }
        self.send_copy(ctx, page)
    }

    fn send_copy(&mut self, ctx: &egui::Context, page: Page) -> bool {
        let e = self.editor.as_mut().unwrap();
        let dirty = e.pending_working_edits();
        let (label, check, recipe) = match e.commit_output_copy() {
            Ok(copy) => copy,
            Err(error) => {
                e.status = error;
                return true;
            }
        };
        let copy = SavedCopy {
            path: e.file.clone(),
            label,
            check,
            recipe,
        };
        if dirty > 0 {
            // The named version and the working edits use separate transactions.
            // If the latter fails, keep the working drafts open for recovery.
            if let Err(why) = e.save() {
                e.status = format!("Version saved. Working edits could not be saved. {why}");
                return true;
            }
            e.finishing = true;
            self.studio.clean_exit = false;
            self.studio.after_editor = Some(page);
            self.studio.copy_output = Some(Box::new(copy));
        } else {
            self.copied = e.copied.take();
            self.editor = None;
            self.open_saved_copy(ctx, page, copy);
        }
        true
    }

    pub(crate) fn copy_smoke_step(&mut self, ctx: &egui::Context, mode: &str) {
        let e = self.editor.as_mut().unwrap();
        assert!(
            self.nav.last_selection.elapsed().as_secs() < 60,
            "{}",
            e.status
        );
        if e.settled_for_test() {
            if self.review_frames == 0 {
                if mode == "copy-deliver" {
                    e.recipe.exposure = -0.75;
                }
                if mode == "copy-proof" {
                    let dir = proof_home().join("photos");
                    assert_eq!(self.paths.len(), 2);
                    assert_eq!(e.file.canonicalize().unwrap(), dir.join("02-landscape.png"));
                    let portrait = dir.join("01-portrait.png");
                    assert!(
                        self.paths
                            .iter()
                            .any(|p| p.canonicalize().unwrap() == portrait)
                    );
                    let (w, h) = image::image_dimensions(&e.file).unwrap();
                    let (pw, ph) = image::image_dimensions(&portrait).unwrap();
                    assert!(w > h && pw < ph);
                }
                // The fixture requires a disposable file under the isolated profile.
                e.start_window_smoke();
                e.named.window_request = None;
                e.recipe.exposure = 0.8;
                e.recipe.crop = [0.2, 0., 0.2, 0.];
                if mode == "copy-proof" {
                    crate::advanced::proof_test_mask(&mut e.recipe.advanced);
                }
                self.review_frames = 1;
            } else if self.review_frames == 1 {
                self.review_frames = 2;
                self.send_copy(
                    ctx,
                    if mode == "copy-deliver" {
                        Page::Deliver
                    } else {
                        Page::Workflow
                    },
                );
                if mode == "copy-proof" {
                    let (file, others, _) = self
                        .desk
                        .export_job
                        .as_mut()
                        .expect("Saved version in Workflow");
                    others.push(self.paths.iter().find(|p| *p != file).unwrap().clone());
                    self.desk
                        .export_dialog
                        .proof_smoke_start(proof_home().join("proof"));
                    println!("PROOF_DEVELOP_COPY,crop,radial");
                }
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }

    pub(super) fn capture_copy_output(&mut self, ctx: &egui::Context) {
        assert!(
            self.review_frames < 6000,
            "Copy output never reached a stable preview"
        );
        self.review_frames += 1;
        let proof = std::env::var("GRAINSTRIDE_RAW_TEST").as_deref() == Ok("copy-proof");
        if proof {
            if ctx.data(|d| {
                d.get_temp::<bool>(egui::Id::new("proof-finished"))
                    .unwrap_or_default()
            }) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            assert!(
                self.nav.last_selection.elapsed().as_secs() < 90,
                "Proof review timed out"
            );
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            if self.studio.page == Page::Workflow {
                if self.review_frames >= 12 {
                    self.desk.export_dialog.proof_smoke_check(ctx);
                }
                return;
            }
            if !self
                .delivery
                .proof_smoke_review(ctx, &proof_home().join("proof"))
            {
                return;
            }
        } else if self.studio.page == Page::Deliver && !self.delivery.copy_preview_ready() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return;
        }
        if self.review_frames > 12 {
            if let Some(img) = ctx.input(|i| {
                i.events.iter().find_map(|event| match event {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            }) {
                let pixels: Vec<_> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
                image::save_buffer(
                    "target/editor.png",
                    &pixels,
                    img.width() as u32,
                    img.height() as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
                if proof {
                    assert!(
                        std::fs::read_dir(proof_home().join("proof"))
                            .unwrap()
                            .next()
                            .is_none()
                    );
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("proof-finished"), true));
                    println!("PROOF_DELIVER_REVIEW,2,unpublished");
                    if std::env::var("GRAINSTRIDE_PROOF_PUBLISH").as_deref() == Ok("1") {
                        self.delivery
                            .proof_smoke_publish(&proof_home().join("proof"));
                    }
                    self.delivery = Default::default();
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }

    pub(super) fn open_saved_copy(&mut self, ctx: &egui::Context, page: Page, copy: SavedCopy) {
        self.ensure_views();
        let SavedCopy {
            path,
            label,
            check,
            recipe,
        } = copy;
        if page == Page::Deliver {
            match self.delivery.accept_copy(path, label, check) {
                Ok(()) => self.studio.page = Page::Deliver,
                Err(why) => self.desk.message = format!("Version saved. {why}"),
            }
        } else if page == Page::Workflow {
            if self.desk.export_dialog.retained() || self.desk.export_dialog.busy() {
                self.desk.message = "Version saved. Finish the current Workflow job first.".into();
                return;
            }
            self.desk.export_job = Some((path, vec![], recipe));
            self.desk
                .export_dialog
                .open_browser(&self.desk.output_defaults);
            self.desk
                .export_dialog
                .set_project_copies(vec![Some((label, Some(check)))]);
            self.studio.project_flow();
        }
        ctx.request_repaint();
    }
}

#[test]
fn compact_version_prompt_requires_a_deliberate_choice() {
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};
    for (page, dirty, blocked, label, expected) in [
        (
            Page::Workflow,
            0,
            None,
            "Save version and send",
            Decision::Send,
        ),
        (
            Page::Deliver,
            2,
            None,
            "Save all and send version",
            Decision::Send,
        ),
        (
            Page::Deliver,
            0,
            Some("Finish the current job first."),
            "Keep editing",
            Decision::Cancel,
        ),
    ] {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(685., 384.));
        let frame = |events| {
            let mut action = Decision::Wait;
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    action = confirm(
                        ctx,
                        page,
                        "Client selection · warm portrait",
                        dirty,
                        blocked,
                    );
                },
            );
            (action, out)
        };
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        for _ in 0..3 {
            assert_eq!(frame(vec![]).0, Decision::Wait);
        }
        let (action, out) = frame(vec![key(Key::Enter)]);
        assert_eq!(action, Decision::Wait);
        let mut pos = None;
        for shape in out.shapes {
            if let Shape::Text(t) = shape.shape {
                if blocked.is_some() {
                    assert!(!t.galley.text().contains("and send"));
                }
                if t.galley.text() == label {
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    assert!(screen.contains_rect(rect) && shape.clip_rect.contains_rect(rect));
                    pos = Some(rect.center());
                }
            }
        }
        let pos = pos.expect("visible handoff action");
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(pos), press(true)]);
        assert_eq!(frame(vec![press(false)]).0, expected);
        assert_eq!(frame(vec![key(Key::Escape)]).0, Decision::Cancel);
    }
}
