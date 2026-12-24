use super::*;
#[cfg(test)]
#[path = "carousel_gestures.rs"]
mod gestures_test;
#[path = "lenses.rs"]
mod lenses;
use std::collections::HashMap;

struct ReviewDrag {
    advance: Vec2,
    released: Option<Vec2>,
}

// Remember the widget that owns the press. A quick flick may finish before
// egui reports a drag, and PointerGone clears latest_pos on touch release.
// Cards use the total displacement on release, loupes consume each increment.
fn review_drag(hit: &egui::Response, blocked: bool) -> Option<ReviewDrag> {
    let ctx = &hit.ctx;
    let down = hit.is_pointer_button_down_on();
    if blocked || !(down || ctx.input(|i| i.pointer.primary_released())) {
        return None;
    }
    let pass = ctx.cumulative_pass_nr();
    let (origin, pos, released) = ctx.input(|i| {
        let p = &i.pointer;
        (p.press_origin(), p.interact_pos(), p.primary_released())
    });
    let pos = pos?;
    let key = hit.id.with("review-drag");
    let previous = ctx
        .data(|d| d.get_temp::<(u64, Pos2, Pos2)>(key))
        .filter(|(last, _, _)| last.checked_add(1) == Some(pass));
    if released {
        let (_, start, last) = previous?;
        if hit.clicked()
            || (!hit.drag_stopped()
                && pos.distance(start) <= ctx.options(|o| o.input_options.max_click_dist))
        {
            return None;
        }
        return Some(ReviewDrag {
            advance: pos - last,
            released: Some(pos - start),
        });
    }
    let start = origin?;
    let last = previous.map_or(start, |(_, _, last)| last);
    let moving = hit.dragged();
    ctx.data_mut(|d| d.insert_temp(key, (pass, start, if moving { pos } else { last })));
    moving.then_some(ReviewDrag {
        advance: pos - last,
        released: None,
    })
}

#[derive(Default)]
struct Shortlist {
    included: Vec<usize>,
    removed: Vec<(usize, usize)>,
    pin: Option<usize>,
    cursor: usize,
    reference_page: usize,
}
impl Shortlist {
    fn current(&self) -> usize {
        self.included[self.cursor]
    }
    fn step(&mut self, delta: isize) {
        self.cursor =
            (self.cursor as isize + delta).rem_euclid(self.included.len() as isize) as usize;
    }
    fn exclude(&mut self) {
        if self.included.len() > 1 && self.pin != Some(self.current()) {
            let i = self.included.remove(self.cursor);
            self.removed.push((self.cursor, i));
            self.cursor = self.cursor.min(self.included.len() - 1);
        }
    }
    fn restore(&mut self) {
        if let Some((at, i)) = self.removed.pop() {
            self.included.insert(at, i);
            self.cursor = at;
        }
    }
    // Exclusions and restores preserve the original order, so finding the
    // reference never scans a large selection or duplicates the path list.
    fn grid(&self) -> Grid {
        let reference = self
            .pin
            .and_then(|id| self.included.binary_search(&id).ok());
        let candidates = self.included.len() - usize::from(reference.is_some());
        let size = if reference.is_some() { 8 } else { 9 };
        let pages = candidates.div_ceil(size).max(1);
        let rank = if reference == Some(self.cursor) {
            None
        } else {
            Some(self.cursor - usize::from(reference.is_some_and(|p| p < self.cursor)))
        };
        let page = rank
            .map_or(self.reference_page, |i| i / size)
            .min(pages - 1);
        Grid {
            reference,
            candidates,
            size,
            pages,
            rank,
            page,
        }
    }
    fn pin_current(&mut self) {
        self.reference_page = self.cursor / 8;
        self.pin = (self.pin != Some(self.current())).then_some(self.current());
    }
    fn hide_candidate(&mut self) {
        let before = self.grid();
        self.exclude();
        if let Some(rank) = before.rank
            && self.pin == Some(self.current())
        {
            let after = self.grid();
            if after.candidates > 0 {
                self.cursor = after.index(rank.min(after.candidates - 1));
            }
        }
    }
    // Return foreground first, alternating left and right neighbours. With
    // an even number of photos the opposite member is drawn only once.
    fn slots(&self, carousel: bool, wide: bool) -> Vec<(usize, i32)> {
        let n = self.included.len();
        if !carousel {
            let grid = self.grid();
            let start = grid.page * grid.size;
            return grid
                .reference
                .into_iter()
                .chain((start..(start + grid.size).min(grid.candidates)).map(|k| grid.index(k)))
                .enumerate()
                .map(|(slot, j)| (j, slot as i32))
                .collect();
        }
        let mut result = vec![(self.cursor, 0)];
        for step in [1, -1, 2, -2].into_iter().take(if wide { 4 } else { 2 }) {
            let j = (self.cursor as i32 + step).rem_euclid(n as i32) as usize;
            if !result.iter().any(|&(p, _)| p == j) {
                result.push((j, step))
            }
        }
        if let Some(pin) = self.pin
            && !result.iter().any(|&(p, _)| self.included[p] == pin)
            && let Some(j) = self.included.binary_search(&pin).ok()
        {
            result.last_mut().unwrap().0 = j;
        }
        result
    }
}

struct Grid {
    reference: Option<usize>,
    candidates: usize,
    size: usize,
    pages: usize,
    rank: Option<usize>,
    page: usize,
}
impl Grid {
    fn index(&self, rank: usize) -> usize {
        rank + usize::from(self.reference.is_some_and(|p| p <= rank))
    }
    fn turn(&self, delta: isize) -> Option<usize> {
        let page = self.page.checked_add_signed(delta)?;
        if page >= self.pages {
            return None;
        }
        let offset = self.rank.unwrap_or(0) % self.size;
        Some(self.index((page * self.size + offset).min(self.candidates - 1)))
    }
    fn navigate(&self, step: i32, wrap: bool) -> Option<usize> {
        if self.candidates == 0 {
            return None;
        }
        let at = self.rank.map_or_else(
            || {
                let first = (self.page * self.size) as i32;
                if step > 0 { first - 1 } else { first }
            },
            |k| k as i32,
        );
        let n = self.candidates as i32;
        let rank = if wrap {
            (at + step).rem_euclid(n)
        } else {
            (at + step).clamp(0, n - 1)
        };
        Some(self.index(rank as usize))
    }
}

type Job = (
    usize,
    speed::Cancel,
    mpsc::Receiver<Result<(egui::ColorImage, PathBuf), String>>,
);
#[derive(Default)]
pub(super) struct Survey {
    paths: Vec<PathBuf>,
    list: Shortlist,
    carousel: bool,
    batch_marks: bool,
    mark_notice: Option<(String, std::time::Instant)>,
    catalog_error: String,
    lenses: lenses::Lenses,
    // At most nine small textures and one pending decode, regardless of folder size.
    images: HashMap<usize, Result<(colour::Preview, PathBuf), String>>,
    job: Option<Job>,
    motion: Option<(f64, i32)>,
    pinch: Option<lenses::PinchTrack>,
}
impl Drop for Survey {
    fn drop(&mut self) {
        if let Some((_, token, _)) = &self.job {
            speed::stop(token)
        }
    }
}
impl Survey {
    // Exercise native detail and page eviction in the real renderer, including
    // a persistent reference. Called only by the explicit survey smoke mode.
    fn capture(&mut self, ctx: &egui::Context, stage: &mut u32) {
        use egui::ViewportCommand;
        ctx.request_repaint_after(std::time::Duration::from_millis(30));
        assert!(self.images.len() <= 9);
        if *stage == 0 {
            assert!(self.paths.len() >= 11);
            self.list.cursor = 0;
            self.list.pin_current();
            self.lenses.toggle(self.list.current(), Vec2::splat(0.5));
            *stage = 1;
            return;
        }
        if *stage >= 4 {
            // End, Delete, Backspace and G arrive through the native input hook.
            // Wait for both patches after each action before requesting another.
            let last = self.paths.len() - 1;
            let removed = matches!(*stage, 6 | 7);
            let candidate = last - usize::from(removed);
            assert_eq!(self.list.current(), candidate);
            assert_eq!(self.list.pin, Some(0));
            assert_eq!(self.list.removed.len(), usize::from(removed));
            assert_eq!(self.list.grid().page, (candidate - 1) / 8);
            assert_eq!(self.carousel, *stage >= 10);
            assert!(self.lenses.active(0) && self.lenses.active(candidate));
            if *stage % 2 == 0 {
                *stage += 1;
            } else if self.lenses.ready_count() == 2 && self.job.is_none() {
                if *stage == 11 {
                    bench::sample("survey-follow", 0.);
                    *stage = 3;
                } else {
                    *stage += 1;
                }
            }
            return;
        }
        if self.job.is_some() || self.images.len() < self.list.slots(false, true).len() {
            return;
        }
        if *stage == 1 && self.lenses.ready_count() == 1 {
            self.list.cursor = self.list.grid().turn(1).unwrap();
            self.lenses.toggle(self.list.current(), Vec2::splat(0.5));
            *stage = 2;
            return;
        }
        if *stage == 2 && self.lenses.ready_count() == 2 {
            assert!(self.lenses.active(0) && self.list.grid().page == 1);
            if let Some(img) = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            }) {
                bench::sample("survey-two-loupes", 0.);
                let pixels: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
                image::save_buffer(
                    "target/survey.png",
                    &pixels,
                    img.width() as u32,
                    img.height() as u32,
                    image::ColorType::Rgba8,
                )
                .unwrap();
                if std::env::var_os("GRAINSTRIDE_SURVEY_BOUNDARY").is_some() {
                    assert_eq!((self.paths.len() - 2) % 8, 0);
                    self.lenses.follow = true;
                    *stage = 4;
                } else {
                    *stage = 3;
                }
            } else {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            }
        }
    }
    fn load(&mut self, ctx: &egui::Context, visible: &[usize], store: &speed::Store) {
        self.images.retain(|i, _| visible.contains(i));
        self.lenses.retain(visible);
        if let Some((i, token, rx)) = &self.job {
            if !visible.contains(i) {
                speed::stop(token)
            }
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err("Preview worker stopped".into()),
            };
            if !speed::cancelled(token) {
                self.images.insert(
                    *i,
                    result
                        .map(|(img, path)| (colour::Preview::new(ctx, "review-photo", img), path)),
                );
            }
            self.job = None;
        }
        let Some(i) = std::iter::once(self.list.current())
            .chain(visible.iter().copied())
            .find(|i| !self.images.contains_key(i))
        else {
            return;
        };
        let path = self.paths[i].clone();
        let mut store = store.clone();
        store.edge = if self.carousel || visible.len() <= 4 {
            1024
        } else {
            640
        };
        let token = speed::Cancel::default();
        let (tx, rx) = mpsc::sync_channel(1);
        self.job = Some((i, token.clone(), rx));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = store
                .read_with_origin(&path, false, false, &token)
                .map(|(p, source)| {
                    (
                        egui::ColorImage::from_rgba_unmultiplied(
                            [p.img.width() as usize, p.img.height() as usize],
                            p.img.as_raw(),
                        ),
                        source.to_owned(),
                    )
                });
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
}
fn frame(area: Rect, slot: i32, n: usize, carousel: bool, shift: f32) -> Rect {
    if !carousel {
        let cols = columns(n, area);
        let step = area.size() / vec2(cols as f32, n.div_ceil(cols) as f32);
        return Rect::from_min_size(
            area.min + step * vec2((slot as usize % cols) as f32, (slot as usize / cols) as f32),
            step,
        )
        .shrink(4.);
    }
    let track = |p: i32| {
        let (x, y, w, h) = match p.abs() {
            0 => (0., 0.535, if n == 1 { 0.96 } else { 0.56 }, 0.90),
            1 => (0.33, 0.47, 0.24, 0.60),
            _ => (0.43, 0.20, 0.13, 0.35),
        };
        Rect::from_center_size(
            area.min + area.size() * vec2(0.5 + x * p.signum() as f32, y),
            area.size() * vec2(w, h),
        )
    };
    let a = track(slot);
    let b = track(slot + shift.signum() as i32);
    Rect::from_min_max(
        a.min.lerp(b.min, shift.abs()),
        a.max.lerp(b.max, shift.abs()),
    )
}
fn columns(n: usize, area: Rect) -> usize {
    // Prefer the largest fitted 3:2 image, then the least empty space.
    // Rounding up a square root left three empty cells on a nine-photo laptop page.
    (1..=n)
        .max_by_key(|&cols| {
            let rows = n.div_ceil(cols);
            let width = area.width() / cols as f32 - 16.;
            let height = area.height() / rows as f32 - 40.;
            (
                (width / 1.5).min(height).round() as i32,
                std::cmp::Reverse(cols * rows),
            )
        })
        .unwrap_or(1)
}

impl Browser {
    pub(crate) fn begin_review(&mut self, ctx: &egui::Context) {
        if self.desk.multi.len() >= 2 {
            self.review_selection(ctx, true)
        } else {
            self.desk.compare = Default::default();
            self.nav.focus = true;
        }
    }
    pub(crate) fn named_review(&mut self, ctx: &egui::Context, o: desk::ReviewOptions) {
        if self.desk.multi.len() < 2 {
            self.begin_review(ctx);
            self.desk.film = false;
            self.desk.message = "Select two or more photos for Review".into();
            return;
        }
        self.review_selection(ctx, !o.survey);
        if let Some(review) = self.desk.compare.survey.as_mut() {
            review.lenses.zoom = o.zoom.min(2);
            review.lenses.linked = o.linked;
            review.lenses.follow = o.follow_loupe;
        }
    }
    pub fn begin_survey(&mut self, ctx: &egui::Context) {
        self.review_selection(ctx, false)
    }
    fn review_selection(&mut self, ctx: &egui::Context, carousel: bool) {
        let paths: Vec<_> = self
            .paths
            .iter()
            .filter(|p| self.desk.multi.contains(*p))
            .cloned()
            .collect();
        if paths.len() < 2 {
            self.desk.message = "Select two or more photographs for Review".into();
            return;
        }
        let cursor = self
            .paths
            .get(self.selected)
            .and_then(|current| paths.iter().position(|p| p == current))
            .unwrap_or_default();
        // The review already owns its visible textures. Leave a small hot
        // cache for immediate reversals and make room for native detail.
        self.store.resize(self.preview_budget().min(12));
        self.ahead.cancel();
        self.inspect.release();
        self.review.reset();
        self.desk.compare = Default::default();
        self.desk.compare.survey = Some(Box::new(Survey {
            list: Shortlist {
                included: (0..paths.len()).collect(),
                cursor,
                ..Default::default()
            },
            paths,
            carousel,
            batch_marks: false,
            mark_notice: None,
            catalog_error: String::new(),
            lenses: Default::default(),
            images: Default::default(),
            job: None,
            motion: None,
            pinch: None,
        }));
        ctx.request_repaint();
    }
    pub fn survey_ui(&mut self, ctx: &egui::Context) -> bool {
        if self.desk.compare.survey.is_some() && !ctx.wants_keyboard_input() {
            self.apply_browse_bindings(ctx);
        }
        if self.desk.compare.survey.is_some() && !ctx.wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z))
        {
            self.org.undo();
            if let Some(s) = &mut self.desk.compare.survey { s.mark_notice = None; }
            ctx.request_repaint();
        }
        let Some(s) = self.desk.compare.survey.as_mut() else {
            return false;
        };
        // The large single-photo GPU upload, storage and staging buffers are
        // invisible behind Review. Retain the pixels for instant cancellation.
        self.spare = None;
        if self
            .photo
            .as_ref()
            .is_some_and(|p| p.img.len() > 4 * 1024 * 1024)
        {
            self.frame = None;
            self.texture = None;
        }
        let current = s.list.current();
        let toggle_set = !ctx.wants_keyboard_input()
            && ctx.input(|i| i.events.iter().any(crate::browser_ui::working_key_event));
        if toggle_set && self.working_set.unavailable().is_some() {
            self.working_notice = Some((
                self.working_set.unavailable().unwrap().to_owned(),
                std::time::Instant::now(),
            ));
        } else if toggle_set {
            let (n, removed) = self.working_set.toggle(&[s.paths[current].clone()]);
            self.working_notice = Some((
                format!(
                    "{n} {} · {} in Working Set",
                    if removed { "removed" } else { "added" },
                    self.working_set.picks().len()
                ),
                std::time::Instant::now(),
            ));
            if removed
                && matches!(
                    self.path_source,
                    Some(crate::working_set::PathSource::WorkingSet)
                )
                && !self.working_set.paths().contains(&s.paths[current])
            {
                s.list.pin = s.list.pin.filter(|p| *p != current);
                s.list.removed.retain(|(_, p)| *p != current);
                s.list.included.remove(s.list.cursor);
                if s.list.included.is_empty() {
                    self.desk.compare.survey = None;
                    self.store.resize(self.preview_budget());
                    self.sync_working_source();
                    return false;
                }
                s.list.cursor = s.list.cursor.min(s.list.included.len() - 1);
            }
        }
        s.catalog_error.clone_from(&self.org.error);
        let current = s.list.current();
        let stars = self.org.mark(&s.paths[current]).map_or(0, |m| m.stars);
        let (mut exit, apply, rating) = review_frame(
            s,
            ctx,
            &self.store,
            self.org.ready,
            stars,
            &self.working_set,
        );
        if self.smoke && std::env::var("GRAINSTRIDE_DESK_TEST").as_deref() == Ok("survey") {
            assert!(
                self.nav.last_selection.elapsed().as_secs() < 90,
                "Survey timeout"
            );
            s.capture(ctx, &mut self.review_frames);
            if self.review_frames != 3 {
                return true;
            }
            exit = true;
        }
        if let Some(action) = rating {
            let targets: Vec<_> = if s.batch_marks {
                s.list.included.iter().map(|&i| s.paths[i].clone()).collect()
            } else {
                vec![s.paths[current].clone()]
            };
            let clear_label = (6..=10).contains(&action) && targets.iter().all(|p| self.org.mark(p).is_some_and(|m| m.label.eq_ignore_ascii_case(&self.org.names[(action - 6) as usize])));
            let mut edits = Vec::new();
            for path in targets {
                let mut mark = self.org.mark(&path).cloned().unwrap_or_default();
                if action <= 5 {
                    mark.set_stars(action);
                } else if action <= 10 {
                    mark.label = if clear_label { String::new() } else { self.org.names[(action - 6) as usize].clone() };
                    mark.mask |= 4;
                } else {
                    mark.set_flag(match action { 15 => 1, 17 => 2, _ => 0 });
                }
                edits.push((path, mark));
            }
            let requested = edits.len();
            let pending = self.org.pending;
            self.org.save_batch(edits);
            let count = self.org.pending.saturating_sub(pending);
            let description = match action {
                0 => "Rating cleared".to_owned(),
                1..=5 => format!("{action} stars"),
                6..=10 if clear_label => "Colour cleared".to_owned(),
                6..=10 => format!("{} label", self.org.names[(action - 6) as usize]),
                15 => "Picked".to_owned(),
                16 => "Flag cleared".to_owned(),
                _ => "Rejected".to_owned(),
            };
            let message = if count < requested {
                format!("{} · submitted {count} of {requested}", self.org.error)
            } else {
                format!("{description} · submitted for {count} photo{}", if count == 1 { "" } else { "s" })
            };
            s.mark_notice = Some((message, std::time::Instant::now()));
            ctx.request_repaint();
        }
        if exit || apply {
            let s = self.desk.compare.survey.take().unwrap();
            self.store.resize(self.preview_budget());
            if apply && !exit {
                let focus = &s.paths[s.list.pin.unwrap_or(s.list.current())];
                let chosen: std::collections::BTreeSet<_> = s
                    .list
                    .included
                    .iter()
                    .map(|&i| &s.paths[i])
                    .filter(|p| self.desk.multi.contains(*p))
                    .cloned()
                    .collect();
                if let Some(index) = self
                    .paths
                    .iter()
                    .position(|p| p == focus && chosen.contains(p))
                    .or_else(|| self.paths.iter().position(|p| chosen.contains(p)))
                {
                    self.select(index);
                    self.desk.first = Some(self.paths[index].clone());
                    self.desk.multi = chosen;
                    self.nav.focus = false;
                }
            }
            if self.photo.is_some() && self.frame.is_none() && self.texture.is_none() {
                self.refresh(ctx);
            }
            ctx.request_repaint()
        }
        if toggle_set {
            self.sync_working_source();
        }
        self.working_notice_ui(ctx);
        true
    }
}

fn review_frame(
    s: &mut Survey,
    ctx: &egui::Context,
    store: &speed::Store,
    ready: bool,
    stars: u8,
    working_set: &crate::working_set::WorkingSet,
) -> (bool, bool, Option<u8>) {
    let key = |k| !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(k));
    let mark_key = |k| !ctx.wants_keyboard_input() && ctx.input(|i| {
        i.modifiers.is_none() && i.events.iter().any(|e| matches!(e,
            egui::Event::Key { key, modifiers, pressed: true, repeat: false, .. }
                if *key == k && modifiers.is_none()))
    });
    use egui::Key;
    let mut exit = key(Key::Escape);
    let mut apply = key(Key::Enter);
    let mut hide = key(Key::Delete);
    let mut restore = key(Key::Backspace);
    let mut step = i32::from(key(Key::ArrowRight)) - i32::from(key(Key::ArrowLeft));
    let mut pin = !ctx.wants_keyboard_input() && ctx.input(|i| i.modifiers.shift && !i.modifiers.command && !i.modifiers.alt && i.key_pressed(Key::P));
    let mut toggle = key(Key::Space);
    let mut target = None;
    let mut rating = None;
    let now = ctx.input(|i| i.time);
    egui::CentralPanel::default().show(ctx, |ui| {
        if key(Key::G) {
            s.carousel = !s.carousel
        }
        let current = s.list.current();
        let count = s.list.included.len();
        ui.horizontal_wrapped(|ui| {
            ui.heading("Review");
            if !s.catalog_error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &s.catalog_error);
            } else if let Some((notice, at)) = &s.mark_notice {
                if at.elapsed() < std::time::Duration::from_secs(3) {
                    ui.colored_label(accent(), notice);
                    ctx.request_repaint_after(std::time::Duration::from_secs(3).saturating_sub(at.elapsed()));
                }
            }
            ui.selectable_value(&mut s.carousel, true, "Carousel");
            ui.selectable_value(&mut s.carousel, false, "Survey")
                .on_hover_text("G  ·  Switch layout");
            ui.separator();
            if !s.carousel {
                let grid = s.list.grid();
                if grid.pages > 1 {
                    if ui
                        .add_enabled(grid.page > 0, egui::Button::new("Prev page"))
                        .on_hover_text("Page Up")
                        .clicked()
                        || key(Key::PageUp)
                    {
                        target = grid.turn(-1);
                    }
                    ui.label(format!("Page {} / {}", grid.page + 1, grid.pages));
                    if ui
                        .add_enabled(grid.page + 1 < grid.pages, egui::Button::new("Next page"))
                        .on_hover_text("Page Down")
                        .clicked()
                        || key(Key::PageDown)
                    {
                        target = grid.turn(1);
                    }
                    ui.separator();
                }
            }
            if ui
                .button("‹")
                .on_hover_text("Previous  ·  Left arrow")
                .clicked()
            {
                step = -1
            }
            ui.label(format!("Photo {} / {}", s.list.cursor + 1, count));
            if ui
                .button("›")
                .on_hover_text("Next  ·  Right arrow")
                .clicked()
            {
                step = 1
            }
            pin |= ui
                .selectable_label(s.list.pin == Some(current), "Pin")
                .on_hover_text(
                    "Shift+P  ·  Keep this reference visible on every Survey page and in the carousel",
                )
                .clicked();
            hide |= ui
                .add_enabled(
                    count > 1 && s.list.pin != Some(current),
                    egui::Button::new("Hide"),
                )
                .on_hover_text("Hide only from this review  ·  Delete")
                .clicked();
            restore |= ui
                .add_enabled(
                    !s.list.removed.is_empty(),
                    egui::Button::new("Restore last"),
                )
                .on_hover_text("Backspace")
                .clicked();
            apply |= ui
                .button(format!("Select {count} finalists"))
                .on_hover_text("Return to Browse with these photos selected  ·  Enter")
                .clicked();
            exit |= ui
                .button("Cancel")
                .on_hover_text("Keep the original selection  ·  Esc")
                .clicked();
        });
        ui.horizontal_wrapped(|ui| {
            toggle |= ui
                .selectable_label(s.lenses.active(current), "Loupe")
                .on_hover_text("Click the photo or press Space")
                .clicked();
            s.lenses.controls(ui);
            ui.separator();
            ui.checkbox(&mut s.batch_marks, "Batch")
                .on_hover_text("Apply ratings, colours and flags to the current shortlist; hidden photos are excluded.");

            ui.add_enabled_ui(ready, |ui| {
                for (n, k) in [
                    Key::Num0,
                    Key::Num1,
                    Key::Num2,
                    Key::Num3,
                    Key::Num4,
                    Key::Num5,
                ]
                .into_iter()
                .enumerate()
                {
                    let icon = if n == 0 {
                        "×"
                    } else if n <= stars as usize {
                        "★"
                    } else {
                        "☆"
                    };
                    if ui
                        .small_button(icon)
                        .on_hover_text(format!("Rate the current photo or shortlist  ·  {n}"))
                        .clicked()
                        || ready && mark_key(k)
                    {
                        rating = Some(n as u8)
                    }
                }
            });
            if ready {
                for (k, action) in [(Key::P, 15), (Key::U, 16), (Key::X, 17)] {
                    if mark_key(k) { rating = Some(action); }
                }
                for (offset, k) in [Key::Num6, Key::Num7, Key::Num8, Key::Num9, Key::V].into_iter().enumerate() {
                    if mark_key(k) { rating = Some(6 + offset as u8); }
                }
            }
            if !s.lenses.active(current) {
                ui.weak(if ui.input(|i| i.has_touch_screen()) {
                    if s.carousel {
                        "Swipe to turn  ·  Spread for detail"
                    } else {
                        "Swipe for pages  ·  Spread for detail"
                    }
                } else if s.carousel {
                    "Drag to turn  ·  ↓ to hide  ·  Click for detail"
                } else {
                    "Click for detail  ·  G for carousel"
                });
            }
        });
        if pin {
            s.list.pin_current();
        }
        s.lenses.protect(s.list.pin);
        if toggle {
            s.lenses.toggle(current, Vec2::splat(0.5))
        }
        let area = ui.available_rect_before_wrap().shrink(4.);
        if area.width() < 32. || area.height() < 32. {
            return;
        }
        let touch = crate::touch::gesture(ui, area, "shortlist");
        let cancelled = ui.input(|input| {
            !input.focused
                || input.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Touch {
                            phase: egui::TouchPhase::Cancel,
                            ..
                        }
                    )
                })
        });
        let blocked = touch.multi || cancelled;
        if touch.pinch.is_none() || cancelled {
            s.pinch = None;
        }
        let slots = s.list.slots(s.carousel, area.width() > 840.);
        let visible: Vec<_> = slots.iter().map(|&(j, _)| s.list.included[j]).collect();
        s.load(ctx, &visible, store);
        if s.carousel {
            hide |= key(Key::ArrowDown);
            restore |= key(Key::ArrowUp);
        } else {
            let grid = s.list.grid();
            let cols = columns(slots.len(), area) as i32;
            if step != 0 {
                target = grid.navigate(step, true);
                step = 0;
            }
            if key(Key::Home) {
                target = grid.navigate(-(count as i32), false);
            }
            if key(Key::End) {
                target = grid.navigate(count as i32, false);
            }
            if key(Key::ArrowDown) {
                target = grid.navigate(cols, false)
            }
            if key(Key::ArrowUp) {
                target = grid.navigate(-cols, false)
            }
        }
        let shift = if let Some((at, direction)) = s.motion
            && s.carousel
            && now - at < 0.145
        {
            ctx.request_repaint();
            (1. - ((now - at) / 0.145).clamp(0., 1.) as f32).powi(2) * direction as f32
        } else {
            s.motion = None;
            0.
        };
        for &(j, slot) in slots.iter().rev() {
            let i = s.list.included[j];
            let front = i == current;
            let r = frame(area, slot, slots.len(), s.carousel, shift);
            if r.width() < 20. || r.height() < 38. {
                continue;
            }
            #[cfg(test)]
            ui.data_mut(|d| d.insert_temp(egui::Id::new(("test-review-card", i)), r));
            let p = ui.painter_at(r);
            p.rect_filled(r, 5., C::from_gray(22));
            let mut photo = r.shrink(4.);
            photo.max.y -= 24.;
            let mut image = None;
            let unavailable = s.images.get(&i).is_some_and(Result::is_err);
            let retry = unavailable
                && (front || !s.carousel)
                && photo.width() >= 68.
                && photo.height() >= 56.;
            if let Some(Ok((preview, _))) = s.images.get_mut(&i) {
                let t = preview.get();
                let dim = t.size_vec2();
                let size = dim * (photo.width() / dim.x).min(photo.height() / dim.y);
                let rect = Rect::from_center_size(photo.center(), size);
                #[cfg(test)]
                ui.data_mut(|d| d.insert_temp(egui::Id::new(("test-review-photo", i)), rect));
                p.image(
                    t.id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                    C::WHITE,
                );
                image = Some(rect);
            } else {
                p.text(
                    photo.center() - vec2(0., if retry { 16. } else { 0. }),
                    egui::Align2::CENTER_CENTER,
                    if unavailable {
                        "Unavailable"
                    } else {
                        "Loading…"
                    },
                    egui::FontId::default(),
                    muted(),
                );
            }
            if working_set.contains(&s.paths[i]) {
                let at = r.right_top() + vec2(-14., 14.);
                crate::browser_ui::painter_working_badge(&p, at);
            }
            let hit = ui.interact(
                r,
                ui.id().with(("review-card", i)),
                egui::Sense::click_and_drag(),
            );
            let retry_clicked = if retry {
                let button = Rect::from_center_size(photo.center() + vec2(0., 11.), vec2(66., 28.));
                ui.put(button, egui::Button::new("Retry"))
                    .on_hover_text("Reload this photo after reconnecting a drive  ·  R")
                    .clicked()
            } else {
                false
            };
            if unavailable && ((!blocked && retry_clicked) || (front && key(Key::R))) {
                // Leave the shortlist, pinned reference and other previews intact.
                // The normal single worker will load this card on the next pass.
                s.images.remove(&i);
                target = Some(j);
                ctx.request_repaint();
            }
            if !blocked && hit.clicked() {
                target = Some(j);
                if (front || !s.carousel)
                    && let Some(rect) = image
                    && let Some(at) = hit.interact_pointer_pos()
                    && rect.contains(at)
                {
                    s.lenses.place(
                        i,
                        (at - rect.min) / rect.size(),
                        ui.input(|i| i.modifiers.command),
                    );
                    ctx.request_repaint();
                }
            }
            if let Some(delta) = review_drag(&hit, blocked).and_then(|d| d.released) {
                if !s.carousel {
                    if touch.swipe != 0 {
                        target = s.list.grid().turn(touch.swipe as isize);
                    }
                } else if delta.y > 64. && delta.y > delta.x.abs() {
                    target = Some(j);
                    hide = true
                } else if delta.x.abs() > 42. && delta.x.abs() > delta.y.abs() {
                    step = if delta.x > 0. { -1 } else { 1 }
                }
            }
            if let Some(rect) = image
                && let Some(Ok((_, source))) = s.images.get(&i)
            {
                if !cancelled
                    && (front || !s.carousel)
                    && let Some(pinch) = touch.pinch
                    && s.lenses.pinch(&mut s.pinch, i, rect, pinch)
                {
                    target = Some(j);
                    ctx.request_repaint();
                }
                if front && !blocked && key(Key::R) && s.lenses.retry_detail(i) {
                    ctx.request_repaint();
                }
                s.lenses.draw(ui, i, source, rect, store, blocked)
            }
            if front || s.list.pin == Some(i) {
                p.rect_stroke(
                    r,
                    5.,
                    (if front { 2. } else { 1. }, accent()),
                    egui::StrokeKind::Inside,
                );
            }
            let mut caption = r;
            if !s.carousel && count > 1 && s.list.pin != Some(i) {
                let area = Rect::from_min_size(r.right_bottom() - vec2(30., 27.), vec2(28., 24.));
                let remove = ui
                    .interact(area, ui.id().with(("survey-hide", i)), egui::Sense::click())
                    .on_hover_text("Hide from Review only. Backspace restores.");
                if remove.hovered() {
                    p.rect_filled(area, 3., C::from_gray(68));
                }
                p.text(
                    area.center(),
                    egui::Align2::CENTER_CENTER,
                    "\u{00d7}",
                    egui::FontId::proportional(17.),
                    C::LIGHT_GRAY,
                );
                if !blocked && remove.clicked() {
                    target = Some(j);
                    hide = true;
                }
                caption.max.x = area.left();
            }
            let label = name(&s.paths[i]);
            p.with_clip_rect(caption).text(
                r.left_bottom() + vec2(7., -6.),
                egui::Align2::LEFT_BOTTOM,
                if s.list.pin == Some(i) {
                    format!("Pinned \u{00b7} {label}")
                } else {
                    label.to_string()
                },
                egui::FontId::proportional(13.),
                if front { accent() } else { C::LIGHT_GRAY },
            );
            if let Some(Err(e)) = s.images.get(&i) {
                hit.on_hover_text(e);
            }
        }
    });
    let previous = s.list.current();
    if let Some(j) = target {
        if j != s.list.cursor {
            let n = s.list.included.len();
            let forward = (j + n - s.list.cursor) % n;
            if s.carousel && n > 2 && (forward == 1 || forward == n - 1) {
                s.motion = Some((now, if forward == 1 { 1 } else { -1 }))
            }
            if !s.carousel && s.list.pin == Some(s.list.included[j]) {
                s.list.reference_page = s.list.grid().page;
            }
            s.list.cursor = j;
            ctx.request_repaint();
        }
    } else if step != 0 && s.list.included.len() > 1 {
        if s.carousel && s.list.included.len() > 2 {
            s.motion = Some((now, step))
        }
        s.list.step(step as isize);
        ctx.request_repaint();
    }
    let from = if hide { s.list.current() } else { previous };
    if restore {
        s.list.restore();
        ctx.request_repaint()
    } else if hide {
        if s.carousel {
            s.list.exclude();
        } else {
            s.list.hide_candidate();
        }
        ctx.request_repaint()
    }
    s.lenses.follow_selection(from, s.list.current());
    (exit, apply, rating)
}

#[test]
fn working_membership_follows_focused_carousel_photo_and_survives_navigation() {
    let mut survey = Survey::default();
    survey.paths = (0..3)
        .map(|i| PathBuf::from(format!("photo-{i}.jpg")))
        .collect();
    survey.list.included = vec![0, 1, 2];
    let mut set = crate::working_set::WorkingSet::default();
    let first = survey.paths[survey.list.current()].clone();
    assert_eq!(set.toggle(&[first.clone()]), (1, false));
    survey.list.step(1);
    let second = survey.paths[survey.list.current()].clone();
    assert_ne!(first, second);
    assert!(set.contains(&first));
    assert!(!set.contains(&second));
    assert_eq!(set.toggle(&[second.clone()]), (1, false));
    survey.list.step(-1);
    assert_eq!(survey.paths[survey.list.current()], first);
    assert!(set.contains(&first) && set.contains(&second));
    assert!(set.undo());
    assert!(set.contains(&first) && !set.contains(&second));
}

#[test]
fn carousel_pointer_and_keyboard_review_on_laptop() {
    use egui::{Event, Key, PointerButton};
    for size in [vec2(910., 512.), vec2(1366., 768.), vec2(1920., 1080.)] {
        let ctx = egui::Context::default();
        let store = speed::Store::new();
        let mut s = Survey::default();
        s.list.included = (0..5).collect();
        s.paths = (0..5)
            .map(|i| PathBuf::from(format!("fixture-{i}.jpg")))
            .collect();
        s.carousel = true;
        for i in 0..5 {
            let img = egui::ColorImage::from_rgb([60, 40], &[100; 7200]);
            s.images.insert(
                i,
                Ok((
                    colour::Preview::new(&ctx, "fixture", img),
                    PathBuf::from("fixture.jpg"),
                )),
            );
        }
        let mut clock = 0.;
        let mut run = |s: &mut Survey, events: Vec<Event>| {
            clock += 0.2;
            let mut answer = Default::default();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    events,
                    time: Some(clock),
                    ..Default::default()
                },
                |ctx| {
                    answer = review_frame(
                        s,
                        ctx,
                        &store,
                        true,
                        0,
                        &crate::working_set::WorkingSet::default(),
                    );
                },
            );
            answer
        };
        let at = |i: usize| {
            ctx.data(|d| {
                d.get_temp::<Rect>(egui::Id::new(("test-review-photo", i)))
                    .unwrap()
                    .center()
            })
        };
        let pointer = |pos, pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]
        };
        let key = |key| {
            [true, false]
                .into_iter()
                .map(|pressed| Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: Default::default(),
                })
                .collect::<Vec<_>>()
        };
        run(&mut s, vec![]);
        let side = at(1);
        run(&mut s, pointer(side, true));
        run(&mut s, pointer(side, false));
        assert_eq!(s.list.current(), 1);
        run(&mut s, vec![]);
        run(&mut s, vec![]);
        let front = at(1);
        run(&mut s, pointer(front, true));
        run(&mut s, vec![Event::PointerMoved(front - vec2(100., 0.))]);
        run(&mut s, pointer(front - vec2(100., 0.), false));
        assert_eq!(s.list.current(), 2);
        run(&mut s, key(Key::ArrowDown));
        assert_eq!(s.list.included, vec![0, 1, 3, 4]);
        run(&mut s, key(Key::ArrowUp));
        // The hidden card's texture was evicted. Supply it again as the
        // foreground decoder would, without relying on a camera fixture.
        let img = egui::ColorImage::from_rgb([60, 40], &[100; 7200]);
        s.images.insert(
            2,
            Ok((
                colour::Preview::new(&ctx, "fixture", img),
                PathBuf::from("fixture.jpg"),
            )),
        );
        assert_eq!(s.list.current(), 2);
        run(&mut s, key(Key::G));
        assert!(!s.carousel);
        for i in [2, 3] {
            run(&mut s, vec![]);
            let pos = at(i);
            run(&mut s, pointer(pos, true));
            run(&mut s, pointer(pos, false));
            assert!(s.lenses.active(i));
        }
        assert!(s.lenses.active(2));
        assert_eq!(run(&mut s, key(Key::Num4)).2, Some(4));
        assert!(run(&mut s, key(Key::Enter)).1);
        assert!(run(&mut s, key(Key::Escape)).0);
    }
}

#[test]
fn carousel_is_bounded_and_reversible() {
    for count in [1, 2, 3, 4, 5, 8, 9, 10, 24, 25, 10000] {
        let mut s = Shortlist {
            included: (0..count).collect(),
            ..Default::default()
        };
        s.step(-1);
        assert_eq!(s.current(), count - 1);
        for wide in [false, true] {
            let slots = s.slots(true, wide);
            assert_eq!(slots.len(), count.min(if wide { 5 } else { 3 }));
            let ids: std::collections::BTreeSet<_> = slots.iter().map(|(i, _)| i).collect();
            assert_eq!(ids.len(), slots.len());
            assert!(s.slots(false, wide).len() <= 9);
        }
        s.pin = Some(s.current());
        s.exclude();
        assert_eq!(s.included.len(), count);
        s.step(1);
        assert!(
            s.slots(true, true)
                .iter()
                .any(|&(i, _)| s.included[i] == count - 1)
        );
        s.exclude();
        s.restore();
        assert_eq!(s.included, (0..count).collect::<Vec<_>>());
    }
}
#[test]
fn survey_keeps_order_across_page_boundaries() {
    let mut s = Shortlist {
        included: (0..80).collect(),
        cursor: 8,
        ..Default::default()
    };
    s.exclude();
    s.step(1);
    s.exclude();
    assert_eq!(s.current(), 11);
    s.restore();
    s.restore();
    assert_eq!(s.current(), 8);
    assert_eq!(s.included, (0..80).collect::<Vec<_>>());
}

#[test]
fn survey_reference_is_stable_across_large_selections() {
    for n in [2, 8, 9, 10, 17, 18, 19, 10000] {
        for pin in [0, n / 2, n - 1] {
            let mut list = Shortlist {
                included: (0..n).collect(),
                cursor: pin,
                ..Default::default()
            };
            list.pin_current();
            let mut seen = Vec::new();
            for page in 0..list.grid().pages {
                list.cursor = list.grid().index(page * 8);
                let slots = list.slots(false, true);
                assert_eq!(slots[0], (pin, 0));
                assert!(slots.len() <= 9);
                seen.extend(
                    slots
                        .into_iter()
                        .skip(1)
                        .map(|(index, _)| list.included[index]),
                );
                list.reference_page = page;
                list.cursor = pin;
                assert_eq!(list.grid().page, page);
                assert_eq!(
                    list.grid().navigate(1, true),
                    Some(list.grid().index(page * 8))
                );
            }
            assert_eq!(seen, (0..n).filter(|i| *i != pin).collect::<Vec<_>>());
        }
    }
}

#[test]
fn survey_last_candidate_hide_restore_and_keyboard_paging() {
    let store = speed::Store::new();
    for pin in [None, Some(0), Some(9)] {
        let ctx = egui::Context::default();
        let mut s = Survey::default();
        s.paths = (0..10)
            .map(|i| PathBuf::from(format!("missing-{i}.jpg")))
            .collect();
        s.list.included = (0..10).collect();
        s.list.pin = pin;
        s.list.cursor = usize::from(pin == Some(0));
        let press = |s: &mut Survey, key| {
            let events = [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: Default::default(),
                })
                .collect();
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(910., 512.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    review_frame(
                        s,
                        ctx,
                        &store,
                        true,
                        0,
                        &crate::working_set::WorkingSet::default(),
                    );
                },
            );
        };
        use egui::Key;
        press(&mut s, Key::PageDown);
        assert_eq!(s.list.grid().page, 1);
        let last = s.list.current();
        assert_eq!(last, if pin == Some(9) { 8 } else { 9 });
        press(&mut s, Key::Delete);
        assert_eq!(s.list.grid().page, 0);
        assert_ne!(Some(s.list.current()), pin);
        assert_eq!(s.list.included.len(), 9);
        press(&mut s, Key::Backspace);
        assert_eq!(s.list.grid().page, 1);
        assert_eq!(s.list.current(), last);
        press(&mut s, Key::PageUp);
        assert_eq!(s.list.grid().page, 0);
        press(&mut s, Key::End);
        assert_eq!(s.list.current(), last);
        press(&mut s, Key::Home);
        assert_eq!(s.list.grid().page, 0);
    }
}

#[test]
fn survey_pointer_removes_last_card_without_hiding_the_reference() {
    let store = speed::Store::new();
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(910., 512.));
    assert_eq!(columns(9, screen), 3);
    let mut s = Survey::default();
    s.paths = (0..10)
        .map(|i| PathBuf::from(format!("missing-{i}.jpg")))
        .collect();
    s.list.included = (0..10).collect();
    s.list.pin = Some(0);
    s.list.cursor = 9;
    for i in [0, 9] {
        s.images.insert(i, Err("Broken file".into()));
    }
    let draw = |s: &mut Survey, events| {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ctx| {
                review_frame(
                    s,
                    ctx,
                    &store,
                    true,
                    0,
                    &crate::working_set::WorkingSet::default(),
                );
            },
        );
    };
    draw(&mut s, vec![]);
    let rect = ctx.data(|d| {
        d.get_temp::<Rect>(egui::Id::new(("test-review-card", 9usize)))
            .unwrap()
    });
    let pos = rect.right_bottom() - vec2(16., 15.);
    draw(&mut s, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        draw(
            &mut s,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            }],
        );
    }
    assert_eq!(s.list.removed, vec![(9, 9)]);
    assert_eq!(s.list.grid().page, 0);
    assert_eq!(s.list.current(), 8);
    assert_eq!(s.list.pin, Some(0));
}
