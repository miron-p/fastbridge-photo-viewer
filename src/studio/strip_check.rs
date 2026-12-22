//! Exercise a detached native Develop window with an isolated smoke-test profile.
use super::*;

impl Browser {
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
        assert_eq!(self.selected, 0);
        assert_eq!(self.paths.as_slice(), &root[root.len() - 1..]);
        self.paths = root;
        self.selected = selected;
        self.review_frames += 1;
    }
}
