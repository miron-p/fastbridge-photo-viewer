use super::*;
use egui::{Pos2, Rect, Ui, Vec2, vec2};
#[derive(Default)]
struct Cell {
    path: PathBuf,
    texture: Option<colour::Preview>,
    error: String,
}
struct Quad {
    cells: Vec<Cell>,
    rx: mpsc::Receiver<(usize, Result<egui::ColorImage, String>)>,
    cancel: speed::Cancel,
    zoom: f32,
    offset: Vec2,
}
impl Drop for Quad {
    fn drop(&mut self) {
        speed::stop(&self.cancel);
    }
}
impl Quad {
    fn new(paths: Vec<PathBuf>, mut store: speed::Store, ctx: &egui::Context) -> Self {
        let cells = paths
            .iter()
            .map(|p| Cell {
                path: p.clone(),
                ..Default::default()
            })
            .collect();
        let cancel = speed::Cancel::default();
        let token = cancel.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        store.edge = if paths.len() > 4 { 512 } else { 1280 };
        std::thread::spawn(move || {
            for (i, p) in paths.into_iter().enumerate() {
                if speed::cancelled(&token) {
                    break;
                }
                let img = store.read(&p, false, false, &token).map(|p| {
                    egui::ColorImage::from_rgba_unmultiplied(
                        [p.img.width() as usize, p.img.height() as usize],
                        p.img.as_raw(),
                    )
                });
                if tx.send((i, img)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            cells,
            rx,
            cancel,
            zoom: 1.,
            offset: Vec2::ZERO,
        }
    }
    fn zoom(&mut self, sign: f32) {
        self.zoom = if sign > 0. {
            (self.zoom * 2.).min(8.)
        } else {
            (self.zoom * 0.5).max(1.)
        };
        if self.zoom == 1. {
            self.offset = Vec2::ZERO;
        }
    }
}
impl Browser {
    fn start_quad(&mut self, ctx: &egui::Context) {
        let Some(p) = self.desk.compare.path.clone() else {
            return;
        };
        let Some(current) = self.paths.get(self.selected).cloned() else {
            return;
        };
        let mut candidates = vec![p];
        for path in std::iter::once(&current)
            .chain(self.desk.compare.candidates.iter())
            .chain(
                self.paths
                    .iter()
                    .cycle()
                    .skip(self.selected)
                    .take(self.paths.len()),
            )
        {
            if !candidates.contains(path) {
                candidates.push(path.clone())
            }
            if candidates.len() == 4 {
                break;
            }
        }
        let c = &mut self.desk.compare;
        c.scale = 0.;
        c.offset = Vec2::ZERO;
        c.full.release();
        c.tiles.clear_tiles();
        c.quad = Some(Quad::new(candidates, self.store.clone(), ctx));
    }
    fn quad_ui(&mut self, ui: &mut Ui) {
        let Some(q) = self.desk.compare.quad.as_mut() else {
            return;
        };
        while let Ok((i, result)) = q.rx.try_recv() {
            match result {
                Ok(img) => {
                    q.cells[i].texture = Some(colour::Preview::new(ui.ctx(), "compare-grid", img))
                }
                Err(e) => q.cells[i].error = e,
            }
        }
        let mut two = false;
        ui.horizontal_wrapped(|ui| {
            two = ui.button("2-up").clicked();
            if ui.button("Fit").clicked() {
                q.zoom = 1.;
                q.offset = Vec2::ZERO;
            }
            if ui.button("−").clicked() {
                q.zoom(-1.);
            }
            ui.label(format!("{:.0}×", q.zoom));
            if ui.button("+").clicked() {
                q.zoom(1.);
            }
            ui.small("Linked previews · click a photo to rate · 2-up for native detail");
        });
        let (area, hit) = ui.allocate_exact_size(
            ui.available_size().max(vec2(1., 1.)),
            egui::Sense::click_and_drag(),
        );
        let touch = crate::touch::gesture(ui, area, "compare-four");
        if let Some(p) = touch.pinch {
            q.zoom = (q.zoom * p.factor).clamp(1., 8.);
            let bound = (1. - 1. / q.zoom) * 0.5;
            q.offset = (q.offset + p.delta / (area.size().max(Vec2::splat(1.)) * 0.5 * q.zoom))
                .clamp(Vec2::splat(-bound), Vec2::splat(bound));
        }
        if !touch.multi && hit.double_clicked() {
            if q.zoom == 1. {
                q.zoom = 2.;
            } else {
                q.zoom = 1.;
                q.offset = Vec2::ZERO;
            }
        }
        let size = area.size() * 0.5;
        if !touch.multi && hit.dragged() && q.zoom > 1. {
            let bound = (1. - 1. / q.zoom) * 0.5;
            q.offset = (q.offset + hit.drag_delta() / (size * q.zoom))
                .clamp(Vec2::splat(-bound), Vec2::splat(bound));
        }
        let mut pick = None;
        for (i, cell) in q.cells.iter_mut().enumerate() {
            let r =
                Rect::from_min_size(area.min + vec2((i % 2) as f32, (i / 2) as f32) * size, size)
                    .shrink(2.);
            if r.width() < 4. || r.height() < 4. {
                continue;
            }
            let active = self.paths.get(self.selected) == Some(&cell.path);
            let painter = ui.painter_at(r);
            painter.rect_filled(r, 0., if active { accent() } else { bg() });
            let panel = r.shrink(2.);
            let painter = ui.painter_at(panel);
            painter.rect_filled(panel, 0., bg());
            if let Some(t) = &mut cell.texture {
                let t = t.get();
                let dim = t.size_vec2();
                let fit = (panel.width() / dim.x).min(panel.height() / dim.y);
                let extent = dim * fit * q.zoom;
                painter.image(
                    t.id(),
                    Rect::from_center_size(panel.center() + q.offset * extent, extent),
                    Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                    C::WHITE,
                );
            } else {
                painter.text(
                    panel.center(),
                    egui::Align2::CENTER_CENTER,
                    if cell.error.is_empty() {
                        "Loading preview…"
                    } else {
                        &cell.error
                    },
                    egui::FontId::proportional(13.),
                    accent(),
                );
            }
            let stars = self.org.mark(&cell.path).map_or(0, |m| m.stars);
            let label = format!(
                "{}  {}  ·  {}",
                if i == 0 {
                    "A · Pinned"
                } else if active {
                    "Active"
                } else {
                    "Photo"
                },
                name(&cell.path),
                "★".repeat(stars as usize)
            );
            painter.rect_filled(
                Rect::from_min_size(panel.min, vec2(panel.width(), 23.)),
                0.,
                C::from_black_alpha(185),
            );
            painter.text(
                panel.min + vec2(6., 4.),
                egui::Align2::LEFT_TOP,
                label,
                egui::FontId::proportional(13.),
                C::WHITE,
            );
            if !touch.multi
                && (hit.clicked() || hit.secondary_clicked())
                && let Some(at) = hit.interact_pointer_pos()
                && panel.contains(at)
            {
                pick = Some((cell.path.clone(), at));
            }
        }
        if two {
            if self.paths.get(self.selected) == q.cells.first().map(|c| &c.path)
                && let Some(i) = q
                    .cells
                    .iter()
                    .skip(1)
                    .find_map(|cell| self.paths.iter().position(|v| v == &cell.path))
            {
                self.choose(i, egui::Modifiers::NONE);
            }
            self.desk.compare.quad = None;
            return;
        }
        if let Some((p, at)) = pick {
            if let Some(i) = self.paths.iter().position(|v| v == &p) {
                self.choose(i, egui::Modifiers::NONE);
                if hit.secondary_clicked() {
                    self.image_context(i, at);
                }
            } else {
                self.desk.message = "Photo outside the current filter".into();
            }
        }
    }
}
#[derive(Default)]
pub struct Comparison {
    survey: Option<Survey>,
    quad: Option<Quad>,
    candidates: Vec<PathBuf>,
    path: Option<PathBuf>,
    rx: Option<mpsc::Receiver<Result<egui::ColorImage, String>>>,
    cancel: speed::Cancel,
    preview: Option<colour::Preview>,
    display: colour::Stamp,
    error: String,
    full: speed::Inspection,
    tiles: review::Review,
    scale: f32,
    offset: Vec2,
    independent: bool,
    b_offset: Vec2,
}
impl Drop for Comparison {
    fn drop(&mut self) {
        speed::stop(&self.cancel);
        self.full.release();
    }
}
impl Comparison {
    pub fn active(&self) -> bool {
        self.path.is_some()
    }
    pub fn native(&self) -> bool {
        self.active() && self.scale > 0.
    }
    pub fn zoom(&mut self, sign: f32) {
        if let Some(q) = &mut self.quad {
            q.zoom(sign);
            return;
        }
        self.scale = if sign > 0. {
            (self.scale * 2.).clamp(1., 8.)
        } else if self.scale > 1. {
            self.scale / 2.
        } else {
            0.
        };
        if self.scale == 0. {
            self.offset = Vec2::ZERO;
            self.b_offset = Vec2::ZERO;
        }
    }
}
impl Browser {
    pub fn toggle_compare(&mut self, ctx: &egui::Context) {
        if self.desk.compare.active() {
            self.desk.compare = Default::default();
            self.review.reset();
            return;
        }
        if self.paths.len() < 2 {
            self.desk.message = "Compare needs two visible photos".into();
            return;
        }
        let mut a = self.selected;
        let mut b = (a + 1) % self.paths.len();
        if self.desk.multi.len() > 1 {
            b = a;
            if let Some(i) = self
                .selection()
                .iter()
                .filter_map(|p| self.paths.iter().position(|v| v == p))
                .find(|i| *i != b)
            {
                a = i;
            }
        }
        self.desk.compare.candidates = self
            .selection()
            .into_iter()
            .filter(|v| v != &self.paths[a] && v != &self.paths[b])
            .take(2)
            .collect();
        self.choose(b, egui::Modifiers::NONE);
        self.review.reset();
        self.nav.focus = true;
        self.pin_reference(ctx, self.paths[a].clone());
    }
    fn pin_reference(&mut self, ctx: &egui::Context, p: PathBuf) {
        let c = &mut self.desk.compare;
        c.path = Some(p.clone());
        let mut store = self.store.clone();
        store.edge = 1536;
        let ctx = ctx.clone();
        let token = c.cancel.clone();
        let (tx, rx) = mpsc::channel();
        c.rx = Some(rx);
        std::thread::spawn(move || {
            let result = store.read(&p, false, false, &token).map(|p| {
                egui::ColorImage::from_rgba_unmultiplied(
                    [p.img.width() as usize, p.img.height() as usize],
                    p.img.as_raw(),
                )
            });
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    pub fn comparison(&mut self, ui: &mut Ui) {
        if self.desk.compare.display.changed() {
            self.desk.compare.tiles.clear_tiles();
        }
        if let Some(q) = &self.desk.compare.quad {
            if let Some(current) = self.paths.get(self.selected)
                && !q.cells.iter().any(|c| &c.path == current)
            {
                self.start_quad(ui.ctx());
            }
            self.quad_ui(ui);
            return;
        }
        let mut quad = false;
        let c = &mut self.desk.compare;
        let Some(p) = &c.path else { return };
        if let Some(rx) = &c.rx
            && let Ok(v) = rx.try_recv()
        {
            match v {
                Ok(img) => c.preview = Some(colour::Preview::new(ui.ctx(), "pin", img)),
                Err(e) => c.error = e,
            }
            c.rx = None;
        }
        ui.horizontal_wrapped(|ui| {
            quad = ui
                .add_enabled(self.paths.len() >= 4, egui::Button::new("4-up"))
                .clicked();
            ui.colored_label(accent(), format!("A   {}", name(p)));
            if ui.selectable_label(c.scale == 0., "Fit").clicked() {
                c.scale = 0.;
                c.offset = Vec2::ZERO;
                c.b_offset = Vec2::ZERO;
            }
            if ui.selectable_label(c.scale == 1., "100%").clicked() {
                c.scale = 1.;
            }
            if c.scale > 1. {
                ui.label(format!("{:.0}%", 100. * c.scale));
            }
            if c.scale > 0. {
                if ui
                    .selectable_label(!c.independent, "Link pan")
                    .on_hover_text("Turn off to inspect different details. Linking aligns B to A.")
                    .clicked()
                {
                    c.independent = !c.independent;
                    c.b_offset = c.offset;
                }
                ui.small(if c.independent {
                    "Drag either photo"
                } else {
                    "Drag to pan both"
                });
            } else {
                ui.small("Double-click a detail for 100%");
            }
            if let Some(b) = self.paths.get(self.selected) {
                ui.strong(format!("B   {}", name(b)));
            }
        });
        if quad {
            self.start_quad(ui.ctx());
            return;
        }
        if c.scale > 0. {
            // Stagger LibRaw scratch buffers. The changing B frame has priority.
            if self.inspect.img.is_some()
                || self.inspect.error.is_some()
                || (!self.pending && self.busy.is_none() && self.photo.is_none())
            {
                c.full.edits = self.store.edits.clone();
                c.full.update(ui.ctx(), p, 1);
            }
        } else {
            c.full.release();
            c.tiles.clear_tiles();
        }
        let (rect, response) = ui.allocate_exact_size(
            ui.available_size().max(vec2(1., 1.)),
            egui::Sense::click_and_drag(),
        );
        let touch = crate::touch::gesture(ui, rect, "compare-two");
        if let Some(p) = touch.pinch {
            if c.scale > 0. {
                let next = c.scale * p.factor;
                c.scale = if next < 0.98 { 0. } else { next.clamp(1., 8.) };
                if c.scale == 0. {
                    c.offset = Vec2::ZERO;
                    c.b_offset = Vec2::ZERO;
                }
            } else if p.factor > 1.01 {
                c.scale = 1.;
                ui.ctx().request_repaint();
            }
        }
        let zoom_point = (!touch.multi && response.double_clicked() && c.scale == 0.)
            .then(|| response.interact_pointer_pos())
            .flatten();
        if !touch.multi && response.double_clicked() {
            if c.scale == 0. {
                c.scale = 1.
            } else {
                c.scale = 0.;
                c.offset = Vec2::ZERO;
                c.b_offset = Vec2::ZERO;
            }
        }
        for side in 0..2 {
            let mut r = rect;
            if side == 0 {
                r.max.x = rect.center().x - 3.
            } else {
                r.min.x = rect.center().x + 3.
            }
            let painter = ui.painter_at(r);
            painter.rect_filled(r, 0., bg());
            let (preview, native, tiles, ev, error) = if side == 0 {
                (
                    c.preview
                        .as_mut()
                        .map(colour::Preview::get)
                        .map(|t| (t.id(), t.size_vec2(), egui::pos2(1., 1.))),
                    &c.full,
                    &mut c.tiles,
                    0.,
                    c.error.as_str(),
                )
            } else {
                let preview = self.photo.as_ref().and_then(|p| {
                    let id = self
                        .frame
                        .as_ref()
                        .map(|f| f.id)
                        .or_else(|| self.texture.as_ref().map(|t| t.id()))?;
                    Some((
                        id,
                        vec2(p.img.width() as f32, p.img.height() as f32),
                        self.frame
                            .as_ref()
                            .map_or(egui::pos2(1., 1.), gpu::Frame::uv),
                    ))
                });
                (
                    preview,
                    &self.inspect,
                    &mut self.review,
                    self.ev,
                    self.info.as_str(),
                )
            };
            let offset = if c.independent && side == 1 {
                &mut c.b_offset
            } else {
                &mut c.offset
            };
            if let Some(point) = zoom_point
                && r.contains(point)
                && let Some((_, size, _)) = preview
            {
                let fit = (r.width() / size.x).min(r.height() / size.y);
                *offset = ((r.center() - point) / (size * fit))
                    .clamp(Vec2::splat(-0.5), Vec2::splat(0.5));
            }
            if c.scale > 0.
                && let Some(img) = &native.img
            {
                let size = vec2(img.width() as f32, img.height() as f32)
                    * (c.scale / ui.ctx().pixels_per_point());
                if let Some(p) = touch.pinch
                    && r.contains(p.center)
                {
                    *offset = (*offset + p.delta / size).clamp(Vec2::splat(-0.5), Vec2::splat(0.5));
                } else if !touch.multi
                    && response.dragged()
                    && response
                        .interact_pointer_pos()
                        .is_some_and(|p| r.contains(p))
                {
                    *offset = (*offset + response.drag_delta() / size)
                        .clamp(Vec2::splat(-0.5), Vec2::splat(0.5));
                    ui.ctx().request_repaint();
                }
                tiles.paint_tiles(
                    ui.ctx(),
                    &painter,
                    img,
                    r.center() - size * 0.5 + *offset * size,
                    c.scale / ui.ctx().pixels_per_point(),
                    r,
                    ev,
                );
            } else {
                if let Some((id, size, uv)) = preview {
                    let fit = (r.width() / size.x).min(r.height() / size.y);
                    painter.image(
                        id,
                        Rect::from_center_size(r.center(), size * fit),
                        Rect::from_min_max(Pos2::ZERO, uv),
                        C::WHITE,
                    );
                }
                if preview.is_none() || c.scale > 0. {
                    let text = if preview.is_none() {
                        if error.is_empty() {
                            "Loading preview…"
                        } else {
                            error
                        }
                    } else {
                        native.error.as_deref().unwrap_or("Loading native detail…")
                    };
                    painter.text(
                        r.center_top(),
                        egui::Align2::CENTER_TOP,
                        text,
                        egui::FontId::proportional(14.),
                        accent(),
                    );
                }
            }
        }
        if response.secondary_clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            if at.x < rect.center().x {
                let Some(index) = self.paths.iter().position(|v| v == p) else {
                    self.desk.message = "The pinned frame is outside the current filter".into();
                    return;
                };
                if index != self.selected
                    && let Some(previous) = self.paths.get(self.selected).cloned()
                {
                    // Keep both frames visible when the reference becomes the active photo.
                    let (scale, offset) = (c.scale, c.offset);
                    *c = Default::default();
                    c.scale = scale;
                    c.offset = offset;
                    self.pin_reference(ui.ctx(), previous);
                }
                self.image_context(index, at);
            } else {
                self.image_context(self.selected, at);
            }
        }
    }
}

impl Browser {
    pub fn desk_smoke(&mut self, ctx: &egui::Context, mode: &str) -> bool {
        if mode == "second" {
            return self.pane_smoke();
        }
        if mode == "context" {
            if self.review_frames == 0 {
                self.context_smoke();
            }
            self.review_frames += 1;
            if self.review_frames < 5 {
                return false;
            }
            assert!(
                self.desk.popup.is_open(),
                "Image menu was lost between frames"
            );
            return true;
        }
        if self.review_frames == 0 {
            self.check_shortcuts();
            if mode == "settings" {
                self.settings = true;
            } else {
                self.develop = false;
                self.desk.film = true;
                self.toggle_compare(ctx);
                if mode == "quad" {
                    self.start_quad(ctx);
                }
                if mode == "native" {
                    self.desk.compare.zoom(1.);
                }
            }
        }
        self.review_frames += 1;
        assert!(
            self.nav.last_selection.elapsed().as_secs() < 40,
            "Desk smoke timeout"
        );
        let c = &self.desk.compare;
        assert!(
            c.error.is_empty() && c.full.error.is_none() && self.inspect.error.is_none(),
            "{} {:?} {:?}",
            c.error,
            c.full.error,
            self.inspect.error
        );
        if mode == "quad" {
            let q = c.quad.as_ref().unwrap();
            assert_eq!(q.cells.len(), 4);
            for cell in &q.cells {
                assert!(cell.error.is_empty(), "{}", cell.error);
                if cell.texture.is_none() {
                    return false;
                }
            }
        } else if mode != "settings" && c.preview.is_none() {
            return false;
        }
        if mode == "native" && (c.tiles.tile_count() == 0 || self.review.tile_count() == 0) {
            return false;
        }
        if self.review_frames < 6 {
            return false;
        }
        bench::sample(mode, 0.);
        true
    }
}

// The survey owns only temporary previews. Excluding a photo never edits it.
struct Survey {
    remaining: std::collections::VecDeque<PathBuf>,
    finalists: Vec<PathBuf>,
    grid: Quad,
    included: Vec<usize>,
    removed: Vec<(usize, usize)>,
    pin: Option<usize>,
    cursor: usize,
}
impl Survey {
    fn next_group(&mut self, store: speed::Store, ctx: &egui::Context) {
        let n = survey_group(self.remaining.len());
        if n == 0 {
            return;
        }
        self.finalists.extend(
            self.included
                .iter()
                .map(|&i| self.grid.cells[i].path.clone()),
        );
        self.grid = Quad::new(self.remaining.drain(..n).collect(), store, ctx);
        self.included = (0..n).collect();
        self.removed.clear();
        self.pin = None;
        self.cursor = 0;
    }
    fn exclude(&mut self) {
        if self.included.len() > 1 && self.pin != Some(self.included[self.cursor]) {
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
}
fn survey_group(len: usize) -> usize {
    // Keep at least two candidates for the final comparison.
    if len == 25 { 23 } else { len.min(24) }
}
#[test]
fn large_survey_never_strands_a_single_final_candidate() {
    for mut n in 2..4000 {
        while n > 0 {
            let take = survey_group(n);
            assert!((2..=24).contains(&take));
            n -= take;
        }
    }
}
impl Browser {
    pub fn begin_survey(&mut self, ctx: &egui::Context) {
        let mut paths: Vec<_> = self
            .paths
            .iter()
            .filter(|p| self.desk.multi.contains(*p))
            .cloned()
            .collect();
        if paths.len() < 2 {
            self.desk.message = "Select two or more photographs for Survey".into();
            return;
        }
        let remaining = paths.split_off(survey_group(paths.len())).into();
        let cursor = self
            .paths
            .get(self.selected)
            .and_then(|current| paths.iter().position(|p| p == current))
            .unwrap_or_default();
        let n = paths.len();
        self.desk.compare = Comparison::default();
        self.desk.compare.survey = Some(Survey {
            remaining,
            finalists: vec![],
            grid: Quad::new(paths, self.store.clone(), ctx),
            included: (0..n).collect(),
            removed: vec![],
            pin: None,
            cursor,
        });
    }
    pub fn survey_ui(&mut self, ctx: &egui::Context) -> bool {
        let Some(s) = self.desk.compare.survey.as_mut() else {
            return false;
        };
        while let Ok((i, result)) = s.grid.rx.try_recv() {
            let cell = &mut s.grid.cells[i];
            match result {
                Ok(img) => cell.texture = Some(colour::Preview::new(ctx, "survey", img)),
                Err(e) => cell.error = e,
            }
        }
        let mut apply = false;
        let mut advance = false;
        let mut exit = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        egui::CentralPanel::default().show(ctx, |ui| {
            let count = s.included.len();
            let cols =
                ((count as f32 * ui.available_width() / ui.available_height().max(1.) * 0.72)
                    .sqrt()
                    .ceil() as usize)
                    .clamp(1, count);
            let mut remove = false;
            ui.horizontal_wrapped(|ui| {
                ui.heading(format!("Survey   {} / {}", count, s.grid.cells.len()));
                ui.label("Arrows to move  ·  Delete to hide");
                remove = ui.button("Hide").clicked();
                if ui
                    .add_enabled(!s.removed.is_empty(), egui::Button::new("Restore last"))
                    .clicked()
                {
                    s.restore();
                }
                let i = s.included[s.cursor];
                if ui.selectable_label(s.pin == Some(i), "Pin").clicked() {
                    s.pin = (s.pin != Some(i)).then_some(i);
                }
                if s.remaining.is_empty() {
                    apply = ui.button("Select finalists").clicked();
                } else {
                    advance = ui.button(format!("Keep {count} and continue")).clicked();
                    ui.small(format!("{} remaining", s.remaining.len()));
                }
                if !s.finalists.is_empty() {
                    ui.small(format!("{} already kept", s.finalists.len()));
                }
                exit |= ui.button("Cancel").clicked();
            });
            let key = |k| ctx.input(|i| i.key_pressed(k));
            if key(egui::Key::ArrowRight) {
                s.cursor = (s.cursor + 1) % s.included.len();
            }
            if key(egui::Key::ArrowLeft) {
                s.cursor = s.cursor.checked_sub(1).unwrap_or(s.included.len() - 1);
            }
            if key(egui::Key::ArrowUp) {
                s.cursor = s.cursor.saturating_sub(cols);
            }
            if key(egui::Key::ArrowDown) {
                s.cursor = (s.cursor + cols).min(s.included.len() - 1);
            }
            if key(egui::Key::Backspace) {
                s.restore();
            }
            let area = ui.available_rect_before_wrap();
            let step = area.size() / vec2(cols as f32, s.included.len().div_ceil(cols) as f32);
            for (j, &i) in s.included.iter().enumerate() {
                let cell = &mut s.grid.cells[i];
                let r = Rect::from_min_size(
                    area.min + step * vec2((j % cols) as f32, (j / cols) as f32),
                    step,
                )
                .shrink(3.);
                if r.width() < 12. || r.height() < 12. {
                    continue;
                }
                let p = ui.painter_at(r);
                let hide = Rect::from_min_size(r.right_top() - vec2(36., 0.), vec2(36., 36.));
                if ui
                    .interact(r, ui.id().with(i), egui::Sense::click())
                    .clicked()
                {
                    s.cursor = j;
                }
                if let Some(t) = &mut cell.texture {
                    let t = t.get();
                    let dim = t.size_vec2();
                    let extent = dim * (r.width() / dim.x).min(r.height() / dim.y);
                    p.image(
                        t.id(),
                        Rect::from_center_size(r.center(), extent),
                        Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                        C::WHITE,
                    );
                } else {
                    p.text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        if cell.error.is_empty() {
                            "Loading…"
                        } else {
                            "Unavailable"
                        },
                        egui::FontId::default(),
                        muted(),
                    );
                }
                p.rect_filled(
                    Rect::from_min_size(r.left_bottom() - vec2(0., 22.), vec2(r.width(), 22.)),
                    0.,
                    C::from_black_alpha(180),
                );
                p.text(
                    r.left_bottom() + vec2(6., -4.),
                    egui::Align2::LEFT_BOTTOM,
                    name(&cell.path),
                    egui::FontId::default(),
                    C::WHITE,
                );
                if s.cursor == j {
                    p.rect_stroke(r, 2., (2., accent()), egui::StrokeKind::Inside);
                }
                if s.pin == Some(i) {
                    p.text(
                        r.right_top(),
                        egui::Align2::RIGHT_TOP,
                        "Pinned",
                        egui::FontId::proportional(14.),
                        accent(),
                    );
                } else if ui
                    .put(hide, egui::Button::new("−"))
                    .on_hover_text("Hide from Survey only")
                    .clicked()
                {
                    remove = true;
                    s.cursor = j;
                }
            }
            if remove || key(egui::Key::Delete) {
                s.exclude();
                ctx.request_repaint();
            }
        });
        if advance && !exit {
            s.next_group(self.store.clone(), ctx);
            ctx.request_repaint();
        }
        if exit || apply {
            let s = self.desk.compare.survey.take().unwrap();
            if apply && !exit {
                let focus = &s.grid.cells[s.pin.unwrap_or(s.included[s.cursor])].path;
                let mut chosen: std::collections::BTreeSet<_> = s
                    .included
                    .iter()
                    .map(|&i| s.grid.cells[i].path.clone())
                    .chain(s.finalists)
                    .collect();
                chosen.retain(|p| self.desk.multi.contains(p));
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
            ctx.request_repaint();
        }
        true
    }
}
#[test]
fn survey_removal_is_reversible() {
    let mut s = Survey {
        remaining: Default::default(),
        finalists: vec![],
        grid: Quad::new(vec![], speed::Store::new(), &egui::Context::default()),
        included: vec![0, 1, 2],
        removed: vec![],
        pin: Some(0),
        cursor: 0,
    };
    s.exclude();
    assert!(s.removed.is_empty());
    s.cursor = 1;
    s.exclude();
    assert_eq!(s.included, [0, 2]);
    s.restore();
    assert_eq!(s.included, [0, 1, 2]);
}
