//! Exercise a detached native Develop window with an isolated smoke-test profile.
use super::*;

impl Browser {
    pub(crate) fn prepare_batch_child(&mut self, ctx: &egui::Context) -> bool {
        if self.studio.child.is_none() {
            self.detach_editor(ctx);
            self.studio.follow = false;
        }
        let child = self.studio.child.as_ref().unwrap();
        assert_eq!(Some(&child.file), self.paths.last());
        child.settled_for_test()
    }

    pub(super) fn check_batch_child(&mut self, ctx: &egui::Context) {
        let (before, after) = match self.review_frames {
            6 => (0.75, 0.875),
            8 => (0.875, 1.125),
            _ => unreachable!(),
        };
        if self.editor.as_ref().unwrap().recipe.exposure == before {
            assert!(matches!(
                self.switch_editor(ctx, 1),
                crate::roll::Switch::Deferred
            ));
            let e = self.editor.as_mut().unwrap();
            assert!(e.status.starts_with("Browse is updating"));
            assert_eq!(Some(&e.file), self.paths.last());
            e.recipe.exposure = after;
        }
    }

    pub(crate) fn verify_batch_child(&mut self) {
        let child = self.studio.child.take().unwrap();
        assert_eq!(Some(&child.file), self.paths.last());
        assert_eq!(child.recipe.exposure, 1.125);
        assert_eq!(develop::saved_recipe(&child.file).unwrap().exposure, 0.75);
        assert!(!child.browse_writing);
        println!("DONE_CHILD,protected,unsaved");
    }

    pub(crate) fn pinned_strip_smoke(&mut self, ctx: &egui::Context) -> bool {
        assert!(std::env::var_os("GRAINSTRIDE_DATA_HOME").is_some());
        assert!(self.paths.len() >= 5 && self.selected + 1 < self.paths.len());
        let index = self.selected;
        match self.review_frames {
            0 => {
                self.develop = false;
                self.detach_editor(ctx);
                self.studio.follow = false;
                assert!(self.studio.child.is_some());
                self.review_frames = 1;
            }
            1 | 3 | 5 => {
                let child = self.studio.child.as_mut().unwrap();
                if !child.settled_for_test() {
                    return false;
                }
                if self.review_frames == 1 {
                    assert_eq!(child.file, self.paths[index]);
                    child.recipe.exposure = 0.875;
                    bench::sample("pinned-first", 0.);
                } else if self.review_frames == 3 {
                    assert_eq!(child.file, self.paths[index + 1]);
                    assert_eq!(child.roll.drafts[&self.paths[index]].recipe.exposure, 0.875);
                    bench::sample("pinned-next", 0.);
                } else {
                    assert_eq!(child.file, self.paths[index]);
                    assert_eq!(child.recipe.exposure, 0.875);
                    assert!(child.roll.drafts.get(&child.file).is_none());
                    self.studio.child = None;
                    self.review_frames = 6;
                    bench::sample("pinned-restored", 0.);
                    return true;
                }
                self.review_frames += 1;
            }
            2 | 4 => {}
            // Native close can take another repaint to reach the root viewport.
            6 => return true,
            _ => panic!("Unexpected strip check step"),
        }
        false
    }

    pub(super) fn strip_check_frame(&mut self, ctx: &egui::Context) {
        let key = match self.review_frames {
            2 => egui::Key::PageDown,
            4 => egui::Key::PageUp,
            _ => return self.edit_film(ctx),
        };
        // Substitute a disjoint Browse listing only for the detached input pass.
        // Leave the root's real scan, thumbnails and files untouched.
        let root = std::mem::take(&mut self.paths);
        let selected = self.selected;
        self.paths.push(root.last().unwrap().clone());
        self.selected = 0;
        self.strip_key(ctx, key);
        assert_eq!(self.selected, 0);
        assert_eq!(self.paths.as_slice(), &root[root.len() - 1..]);
        self.paths = root;
        self.selected = selected;
        self.review_frames += 1;
    }

    pub(crate) fn strip_key(&mut self, ctx: &egui::Context, key: egui::Key) {
        let focus = ctx.input_mut(|input| {
            let was = input.focused;
            input.focused = true;
            input.events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            });
            was
        });
        self.edit_film(ctx);
        ctx.input_mut(|input| input.focused = focus);
    }

    pub(crate) fn done_strip_start(&mut self) {
        let home = PathBuf::from(std::env::var_os("GRAINSTRIDE_DATA_HOME").unwrap());
        let folder = home.join("photos").canonicalize().unwrap();
        let large = std::env::var_os("FASTBRIDGE_BATCH_STRESS").is_some();
        assert_eq!(self.paths.len(), if large { 802 } else { 24 });
        assert!(
            self.paths
                .iter()
                .all(|p| p.canonicalize().unwrap().parent() == Some(&folder))
        );
        self.choose(self.paths.len() - 1, egui::Modifiers::NONE);
        self.choose(0, egui::Modifiers::COMMAND);
        assert_eq!(self.desk.multi.len(), 2);
    }

    pub(crate) fn done_strip_edit(editor: &mut develop::Editor, paths: &[PathBuf], step: &mut u32) {
        if editor.settled_for_test() {
            match *step {
                0 => {
                    assert_eq!(editor.file, paths[0]);
                    editor.recipe.exposure = -0.5;
                    *step = 1;
                }
                2 => {
                    assert_eq!(Some(&editor.file), paths.last());
                    editor.recipe.exposure = 0.75;
                    *step = 3;
                }
                3 => editor.roll.done = true,
                _ => unreachable!(),
            }
        }
    }

    pub(crate) fn done_strip_verify(&self) {
        let target = self.paths.last().unwrap();
        assert_eq!(self.selected, self.paths.len() - 1);
        assert_eq!(self.desk.anchor, Some(self.selected));
        assert_eq!(
            self.selection(),
            vec![target.clone(), self.paths[0].clone()]
        );
        assert_eq!(develop::saved_recipe(target).unwrap().exposure, 0.75);
        assert_eq!(
            develop::saved_recipe(&self.paths[0]).unwrap().exposure,
            -0.5
        );
        assert_eq!(
            develop::saved_recipe(&self.paths[1]).unwrap(),
            develop::Recipe::default()
        );
        assert!(!self.pending && self.photo.as_ref().unwrap().detail == "ADJUSTED");
        println!("DONE_STRIP,{},2,adjusted", self.paths.len());
    }
}
