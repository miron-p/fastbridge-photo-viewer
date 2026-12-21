use super::*;
#[path = "lenses.rs"]
mod lenses;
use std::collections::HashMap;

#[derive(Default)]
struct Shortlist {
    included: Vec<usize>,
    removed: Vec<(usize, usize)>,
    pin: Option<usize>,
    cursor: usize,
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
    // Return foreground first, alternating left and right neighbours. With
    // an even number of photos the opposite member is drawn only once.
    fn slots(&self, carousel: bool, wide: bool) -> Vec<(usize, i32)> {
        let n = self.included.len();
        if !carousel {
            let start = self.cursor / 9 * 9;
            return (start..(start + 9).min(n))
                .map(|j| (j, (j - start) as i32))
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
            && let Some(j) = self.included.iter().position(|&i| i == pin)
        {
            result.last_mut().unwrap().0 = j;
        }
        result
    }
}

type Job = (
    usize,
    speed::Cancel,
    mpsc::Receiver<Result<egui::ColorImage, String>>,
);
#[derive(Default)]
pub(super) struct Survey {
    paths: Vec<PathBuf>,
    list: Shortlist,
    carousel: bool,
    lenses: lenses::Lenses,
    // At most nine small textures and one pending decode, regardless of folder size.
    images: HashMap<usize, Result<colour::Preview, String>>,
    job: Option<Job>,
    motion: Option<(f64, i32)>,
}
impl Drop for Survey {
    fn drop(&mut self) {
        if let Some((_, token, _)) = &self.job {
            speed::stop(token)
        }
    }
}
impl Survey {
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
                    result.map(|img| colour::Preview::new(ctx, "review-photo", img)),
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
            let result = store.read(&path, false, false, &token).map(|p| {
                egui::ColorImage::from_rgba_unmultiplied(
                    [p.img.width() as usize, p.img.height() as usize],
                    p.img.as_raw(),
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
            1 => (0.35, 0.44, 0.26, 0.63),
            _ => (0.44, 0.34, 0.11, 0.39),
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
    ((n as f32 * area.width() / area.height().max(1.) * 0.72)
        .sqrt()
        .ceil() as usize)
        .clamp(1, n)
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
            lenses: Default::default(),
            images: Default::default(),
            job: None,
            motion: None,
        }));
        ctx.request_repaint();
    }
    pub fn survey_ui(&mut self, ctx: &egui::Context) -> bool {
        let Some(s) = self.desk.compare.survey.as_mut() else {
            return false;
        };
        let key = |k| ctx.input(|i| i.key_pressed(k));
        use egui::Key;
        let mut exit = key(Key::Escape);
        let mut apply = key(Key::Enter);
        let mut hide = key(Key::Delete);
        let mut restore = key(Key::Backspace);
        let mut step = i32::from(key(Key::ArrowRight)) - i32::from(key(Key::ArrowLeft));
        let mut pin = key(Key::P);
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
                ui.selectable_value(&mut s.carousel, true, "Carousel");
                ui.selectable_value(&mut s.carousel, false, "Survey")
                    .on_hover_text("G  ·  Switch layout");
                ui.separator();
                if ui
                    .button("‹")
                    .on_hover_text("Previous  ·  Left arrow")
                    .clicked()
                {
                    step = -1
                }
                ui.label(format!("{} / {}", s.list.cursor + 1, count));
                if ui
                    .button("›")
                    .on_hover_text("Next  ·  Right arrow")
                    .clicked()
                {
                    step = 1
                }
                pin |= ui
                    .selectable_label(s.list.pin == Some(current), "Pin")
                    .on_hover_text("P  ·  Protect this photo and keep it in the carousel")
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
                let stars = self.org.mark(&s.paths[current]).map_or(0, |m| m.stars);
                ui.add_enabled_ui(self.org.ready, |ui| {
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
                            .on_hover_text(format!("Rate this photo only  ·  {n}"))
                            .clicked()
                            || self.org.ready && key(k)
                        {
                            rating = Some(n as u8)
                        }
                    }
                });
                if !s.lenses.active(current) {
                    ui.weak(if s.carousel {
                        "Drag to turn  ·  ↓ to hide  ·  Click for detail"
                    } else {
                        "Click for detail  ·  G for carousel"
                    });
                }
            });
            if toggle {
                s.lenses.toggle(current, Vec2::splat(0.5))
            }
            if pin {
                s.list.pin = (s.list.pin != Some(current)).then_some(current)
            }
            let area = ui.available_rect_before_wrap().shrink(4.);
            if area.width() < 32. || area.height() < 32. {
                return;
            }
            let slots = s.list.slots(s.carousel, area.width() > 840.);
            let visible: Vec<_> = slots.iter().map(|&(j, _)| s.list.included[j]).collect();
            s.load(ctx, &visible, &self.store);
            if s.carousel {
                hide |= key(Key::ArrowDown);
                restore |= key(Key::ArrowUp);
            } else {
                let cols = columns(slots.len(), area);
                if key(Key::ArrowDown) {
                    target = Some((s.list.cursor + cols).min(count - 1))
                }
                if key(Key::ArrowUp) {
                    target = Some(s.list.cursor.saturating_sub(cols))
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
                let p = ui.painter_at(r);
                p.rect_filled(r, 5., C::from_gray(22));
                let mut photo = r.shrink(4.);
                photo.max.y -= 24.;
                let mut image = None;
                if let Some(Ok(preview)) = s.images.get_mut(&i) {
                    let t = preview.get();
                    let dim = t.size_vec2();
                    let size = dim * (photo.width() / dim.x).min(photo.height() / dim.y);
                    let rect = Rect::from_center_size(photo.center(), size);
                    p.image(
                        t.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                        C::WHITE,
                    );
                    image = Some(rect);
                } else {
                    p.text(
                        photo.center(),
                        egui::Align2::CENTER_CENTER,
                        if s.images.contains_key(&i) {
                            "Unavailable"
                        } else {
                            "Loading…"
                        },
                        egui::FontId::default(),
                        muted(),
                    );
                }
                let hit = ui.interact(
                    r,
                    ui.id().with(("review-card", i)),
                    egui::Sense::click_and_drag(),
                );
                if hit.clicked() {
                    target = Some(j);
                    if (front || !s.carousel)
                        && let Some(rect) = image
                        && let Some(at) = hit.interact_pointer_pos()
                        && rect.contains(at)
                    {
                        s.lenses.toggle(i, (at - rect.min) / rect.size());
                    }
                }
                if hit.drag_stopped()
                    && s.carousel
                    && let Some(delta) = ctx
                        .input(|i| {
                            i.pointer
                                .press_origin()
                                .zip(i.pointer.latest_pos())
                                .map(|(a, b)| b - a)
                        })
                        .or_else(|| ui.data(|d| d.get_temp::<Vec2>(hit.id)))
                {
                    if delta.y > 64. && delta.y > delta.x.abs() {
                        target = Some(j);
                        hide = true
                    } else if delta.x.abs() > 42. {
                        step = if delta.x > 0. { -1 } else { 1 }
                    }
                }
                if hit.dragged()
                    && let Some(delta) = ctx.input(|i| {
                        i.pointer
                            .press_origin()
                            .zip(i.pointer.latest_pos())
                            .map(|(a, b)| b - a)
                    })
                {
                    ui.data_mut(|d| d.insert_temp(hit.id, delta));
                }
                if let Some(rect) = image {
                    s.lenses.draw(ui, i, &s.paths[i], rect, &self.store)
                }
                if front || s.list.pin == Some(i) {
                    p.rect_stroke(
                        r,
                        5.,
                        (if front { 2. } else { 1. }, accent()),
                        egui::StrokeKind::Inside,
                    );
                }
                let label = name(&s.paths[i]);
                p.text(
                    r.left_bottom() + vec2(7., -6.),
                    egui::Align2::LEFT_BOTTOM,
                    if s.list.pin == Some(i) {
                        format!("Pinned · {label}")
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
        if let Some(stars) = rating {
            let path = &s.paths[s.list.current()];
            let mut mark = self.org.mark(path).cloned().unwrap_or_default();
            mark.stars = stars;
            mark.mask |= 1;
            self.org.save(path, Some(mark), true);
        }
        if let Some(j) = target {
            if j != s.list.cursor {
                let n = s.list.included.len();
                let forward = (j + n - s.list.cursor) % n;
                if s.carousel && n > 2 && (forward == 1 || forward == n - 1) {
                    s.motion = Some((now, if forward == 1 { 1 } else { -1 }))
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
        if restore {
            s.list.restore();
            ctx.request_repaint()
        } else if hide {
            s.list.exclude();
            ctx.request_repaint()
        }
        if exit || apply {
            let s = self.desk.compare.survey.take().unwrap();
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
            ctx.request_repaint()
        }
        true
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
