use super::*;
use std::time::Duration;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Slides {
    pub(super) fill: bool,
    pub(super) fade: bool,
    pub(super) caption: String,
    pub(super) seconds: u32,
    pub(super) repeat: bool,
}
impl Default for Slides {
    fn default() -> Self {
        Self {
            fill: false,
            fade: false,
            caption: "{name}  ·  {index} / {count}".into(),
            seconds: 4,
            repeat: false,
        }
    }
}
impl Slides {
    fn next(&self, index: usize, len: usize) -> Option<usize> {
        if index + 1 < len {
            Some(index + 1)
        } else if self.repeat && len > 0 {
            Some(0)
        } else {
            None
        }
    }
}
impl Desk {
    pub(crate) fn remember_folder(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(12);
    }
}
fn promote(groups: &mut [Vec<PathBuf>], path: &Path) -> bool {
    for group in groups {
        if let Some(i) = group.iter().position(|p| p == path) {
            group[..=i].rotate_right(1);
            return true;
        }
    }
    false
}
impl Browser {
    pub(crate) fn slide_button(&mut self, ui: &mut Ui) {
        if self.desk.playing.is_some()
            && ui
                .button(if self.desk.paused {
                    "Resume slideshow"
                } else {
                    "Pause slideshow"
                })
                .on_hover_text("Space")
                .clicked()
        {
            self.desk.paused = !self.desk.paused;
            self.desk.playing = Some(Instant::now());
            ui.ctx().request_repaint();
        }
    }
    pub(crate) fn promote_manual(&mut self, path: &Path) {
        let mut groups = self.desk.manual.clone();
        if !promote(&mut groups, path) {
            self.desk.message = "Choose a member of a manual stack".into();
            return;
        }
        match db().and_then(|c| put(&c, "stacks", &groups)) {
            Ok(()) => {
                self.desk.manual = groups;
                if let Some(g) = self.desk.groups.get(path) {
                    for p in g.iter() {
                        self.desk.expanded.remove(p);
                    }
                }
                if let Some(i) = self.paths.iter().position(|p| p == path) {
                    self.choose(i, Modifiers::NONE);
                }
                self.org.dirty = true;
                self.desk.message = format!("Stack cover set to {}", name(path));
            }
            Err(e) => self.desk.message = e,
        }
    }
    pub(super) fn recent_menu(&mut self, ui: &mut Ui) {
        if self.desk.recent.is_empty() {
            ui.weak("No recent folders");
            return;
        }
        for i in 0..self.desk.recent.len() {
            let path = &self.desk.recent[i];
            if ui.button(path.display().to_string()).clicked() {
                self.navigate(path.clone());
                ui.close_menu();
                break;
            }
        }
        ui.separator();
        if ui.button("Clear Recent Folders").clicked() {
            self.desk.recent.clear();
            if let Err(e) = db().and_then(|c| put(&c, "recent087", &self.desk.recent)) {
                self.desk.message = e;
            }
            ui.close_menu();
        }
    }
    pub(super) fn tab_menu(&mut self, res: &egui::Response, i: usize, active: bool) -> bool {
        let mut changed = false;
        res.context_menu(|ui| {
            if ui.button("Duplicate Tab").clicked() {
                if active {
                    self.duplicate_tab();
                } else {
                    let copy = self.desk.tabs[i].clone();
                    self.desk.tabs.push(copy);
                    self.tab(self.desk.tabs.len() - 1, false);
                }
                changed = true;
            }
            ui.add_enabled_ui(self.desk.tabs.len() > 1, |ui| {
                if ui.button("Close Other Tabs").clicked() {
                    if !active {
                        self.tab(i, false);
                    }
                    let chosen = self.desk.tabs[i].clone();
                    for (j, t) in std::mem::take(&mut self.desk.tabs).into_iter().enumerate() {
                        if i != j {
                            self.desk.keep_closed(t);
                        }
                    }
                    self.desk.tabs = vec![chosen];
                    self.desk.tab = 0;
                    changed = true;
                }
                if ui.button("Close Tab").clicked() {
                    if active {
                        self.tab(i, true);
                    } else {
                        let old = self.desk.tabs.remove(i);
                        self.desk.keep_closed(old);
                        if i < self.desk.tab {
                            self.desk.tab -= 1;
                        }
                    }
                    changed = true;
                }
            });
            if changed {
                ui.close_menu();
            }
        });
        changed
    }
    pub(super) fn toggle_only(&mut self) {
        self.desk.captions.only = self.desk.details || !self.desk.captions.only;
        self.desk.details = false;
        self.nav.focus = false;
        self.nav.reveal = true;
    }
    pub(super) fn slide_options(&mut self) {
        self.settings = true;
        self.desk.section = 0;
        self.desk.search = "slideshow".into();
    }
    pub(super) fn start_slides(&mut self, ctx: &egui::Context) {
        if self.paths.is_empty() {
            self.desk.message = "Open a folder with photos first".into();
            return;
        }
        if !self.fullscreen {
            self.desk.return_focus = self.nav.focus;
        }
        self.desk.compare = Default::default();
        self.review.zoom = None;
        self.nav.focus = true;
        self.fullscreen = true;
        self.desk.playing = Some(Instant::now());
        self.desk.paused = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        ctx.request_repaint();
    }
    pub(super) fn slide_tick(&mut self, ctx: &egui::Context) {
        let Some(start) = self.desk.playing else {
            return;
        };
        if !self.fullscreen
            || self.paths.is_empty()
            || ctx.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::F11))
        {
            self.desk.playing = None;
            return;
        }
        if ctx.wants_keyboard_input() || self.desk.popup.is_open() {
            self.desk.playing = Some(Instant::now());
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
            self.desk.paused = !self.desk.paused;
            self.desk.playing = Some(Instant::now());
            ctx.request_repaint();
            return;
        }
        if self.desk.paused {
            return;
        }
        if self.pending
            || self.busy.is_some()
            || ctx.input(|i| {
                i.keys_down.iter().any(|k| {
                    matches!(
                        k,
                        Key::ArrowRight
                            | Key::ArrowLeft
                            | Key::ArrowUp
                            | Key::ArrowDown
                            | Key::Home
                            | Key::End
                    )
                })
            })
        {
            self.desk.playing = Some(Instant::now());
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        let delay = Duration::from_secs(self.desk.slides.seconds.clamp(1, 60) as u64);
        let remaining = delay.saturating_sub(start.elapsed());
        if !remaining.is_zero() {
            ctx.request_repaint_after(remaining);
            return;
        }
        if let Some(next) = self.desk.slides.next(self.selected, self.paths.len()) {
            self.choose(next, Modifiers::NONE);
            self.desk.playing = Some(Instant::now());
        } else {
            self.desk.playing = None;
            self.fullscreen = false;
            self.nav.focus = self.desk.return_focus;
            self.nav.reveal = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
        ctx.request_repaint();
    }
}

impl Browser {
    pub(crate) fn slide_image(
        &self,
        ui: &mut Ui,
        id: egui::TextureId,
        uv: egui::Pos2,
        size: [u32; 2],
    ) -> bool {
        let Some(start) = self.desk.playing else {
            return false;
        };
        if !self.fullscreen {
            return false;
        }
        let s = &self.desk.slides;
        let (rect, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        let paint = ui.painter_at(rect);
        let dims = egui::vec2(size[0] as f32, size[1] as f32);
        let scale = rect.size() / dims;
        let factor = if s.fill {
            scale.x.max(scale.y)
        } else {
            scale.x.min(scale.y)
        };
        let opacity = if s.fade && !self.desk.paused {
            (start.elapsed().as_secs_f32() * 4.).min(1.)
        } else {
            1.
        };
        if opacity < 1. {
            ui.ctx().request_repaint();
        }
        paint.rect_filled(rect, 0., C::BLACK);
        paint.image(
            id,
            egui::Rect::from_center_size(rect.center(), dims * factor),
            egui::Rect::from_min_max(egui::Pos2::ZERO, uv),
            C::WHITE.gamma_multiply(opacity),
        );
        if let Some(p) = self.paths.get(self.selected) {
            let text = s
                .caption
                .replace("{index}", &(self.selected + 1).to_string())
                .replace("{count}", &self.paths.len().to_string())
                .replace(
                    "{stars}",
                    &self.org.mark(p).map_or(0, |m| m.stars).to_string(),
                )
                .replace("{folder}", &p.parent().map(name).unwrap_or_default())
                .replace("{name}", &name(p));
            if !text.is_empty() {
                let at = rect.center_bottom() - egui::vec2(0., 15.);
                let font = egui::FontId::proportional(17.);
                paint.text(
                    at + egui::vec2(1., 1.),
                    egui::Align2::CENTER_BOTTOM,
                    &text,
                    font.clone(),
                    C::BLACK,
                );
                paint.text(at, egui::Align2::CENTER_BOTTOM, text, font, C::WHITE);
            }
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_recents() {
        let mut d = Desk::default();
        for n in 0..15 {
            d.remember_folder(Path::new(&n.to_string()));
        }
        d.remember_folder(Path::new("10"));
        assert_eq!(d.recent.len(), 12);
        assert_eq!(d.recent[0], Path::new("10"));
        assert_eq!(d.recent[1], Path::new("14"));
        assert_eq!(d.recent.iter().collect::<HashSet<_>>().len(), 12);
    }
    #[test]
    fn promotion_preserves_filtered_members() {
        let mut groups = vec![vec!["a".into(), "b".into(), "c".into()]];
        assert!(!promote(&mut groups, Path::new("other")));
        assert!(promote(&mut groups, Path::new("c")));
        assert_eq!(groups[0], ["c", "a", "b"].map(PathBuf::from));
    }
    #[test]
    fn slide_ends_or_loops() {
        let mut s = Slides::default();
        assert_eq!(s.next(1, 3), Some(2));
        assert_eq!(s.next(2, 3), None);
        s.repeat = true;
        assert_eq!(s.next(2, 3), Some(0));
        assert_eq!(s.next(0, 0), None);
    }
}
