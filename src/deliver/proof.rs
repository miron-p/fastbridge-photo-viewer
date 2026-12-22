//! Lightweight layout review. Reuses the bounded browser thumbnail pool.
use super::*;
type ProxyKey = (u64, Option<String>, u32);
type Proxy = Result<egui::TextureHandle>;
struct Pending {
    key: ProxyKey,
    cancel: speed::Cancel,
    rx: mpsc::Receiver<Result<egui::ColorImage>>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        speed::stop(&self.cancel)
    }
}
// Only named copies and large single-cell layouts need a different proxy from
// the normal Browse thumbnails. Share a worker across visible page and strip cells.
#[derive(Default)]
pub(super) struct Proxies {
    ready: HashMap<ProxyKey, Proxy>,
    visible: HashSet<ProxyKey>,
    pending: Option<Pending>,
}
impl Proxies {
    pub(super) fn prepare(&mut self, ctx: &egui::Context) {
        // The layout and filmstrip mark the keys they actually use each frame.
        // Share one worker and evict keys unused during the preceding frame.
        self.ready.retain(|key, _| self.visible.contains(key));
        if let Some(job) = self.pending.take() {
            if !self.visible.contains(&job.key) {
                speed::stop(&job.cancel);
            }
            match job.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    self.pending = Some(job);
                }
                result if !speed::cancelled(&job.cancel) => {
                    let tex = result
                        .unwrap_or_else(|_| Err("Preview interrupted".into()))
                        .map(|i| {
                            ctx.load_texture(
                                "delivery-proxy",
                                crate::colour::texture(&i).unwrap_or(i),
                                Default::default(),
                            )
                        });
                    self.ready.insert(job.key.clone(), tex);
                }
                _ => {}
            }
        }
        self.visible.clear();
    }
    pub(super) fn get(&mut self, ctx: &egui::Context, item: &Item, edge: u32) -> Option<&Proxy> {
        let key = (item.id, item.version.clone(), edge);
        self.visible.insert(key.clone());
        if self.pending.is_none() && !self.ready.contains_key(&key) {
            let item = item.clone();
            let ctx = ctx.clone();
            let cancel = speed::Cancel::default();
            let (tx, rx) = mpsc::channel();
            self.pending = Some(Pending {
                key: key.clone(),
                cancel: cancel.clone(),
                rx,
            });
            std::thread::spawn(move || {
                let result = item
                    .current(edge)
                    .and_then(|(_, recipe)| {
                        develop::edited_pixels(&item.path, recipe, edge, &cancel)
                    })
                    .map(|rgba| crate::library::tile(&rgba));
                let _ = tx.send(result);
                ctx.request_repaint_of(egui::ViewportId::ROOT);
            });
        }
        self.ready.get(&key)
    }
}
impl Workspace {
    pub(crate) fn copy_preview_ready(&self) -> bool {
        if !self.slide.as_ref().is_some_and(|s| s.ready_for_capture()) {
            return false;
        }
        self.proxies.as_ref().is_some_and(|p| {
            for (key, result) in &p.ready {
                if let Err(why) = result {
                    panic!("Copy preview {key:?} failed: {why}");
                }
            }
            p.pending.is_none() && !p.ready.is_empty()
        })
    }

    pub(super) fn proof(&mut self, ui: &mut egui::Ui, tiles: &mut crate::library::Thumbs) {
        let s = self.view.prefs;
        let web = self.web_mode;
        let mobile = web && s.panels.phone;
        let (cols, rows) = if web {
            if s.layout == 1 {
                (1, 1)
            } else if mobile {
                (1, 2)
            } else if s.layout == 2 {
                (4, 3)
            } else {
                (3, 2)
            }
        } else if self.view.base == 5 {
            (3, 2)
        } else {
            self.view.shape()
        };
        let per_page = cols * rows;
        let pages = self.project.items.len().div_ceil(per_page);
        let mut page = (self.page.unwrap_or(0) / per_page).min(pages.saturating_sub(1));
        let before = page;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(page > 0, egui::Button::new("Previous"))
                .clicked()
            {
                page -= 1;
            }
            ui.label(format!(
                "{} {} / {pages}",
                if web { "Preview" } else { "Page" },
                page + 1
            ));
            if ui
                .add_enabled(page + 1 < pages, egui::Button::new("Next"))
                .clicked()
            {
                page += 1;
            }
            ui.weak("Click a photo to inspect");
        });
        if before != page {
            self.page = Some(page * per_page);
            self.reveal = self.page;
        }
        let mut request = None;
        let size = ui.available_size();
        if size.x < 40. || size.y < 60. {
            return;
        }
        let mut paper = ui.available_rect_before_wrap();
        let sheet = matches!(self.view.base, 1 | 4);
        let mut scale = 1.;
        let mut ink = egui::Color32::BLACK;
        if sheet {
            let mut dim = if s.letter {
                egui::vec2(612., 792.)
            } else {
                egui::vec2(595., 842.)
            };
            if s.landscape {
                dim = egui::vec2(dim.y, dim.x);
            }
            scale = (size.x / dim.x).min(size.y / dim.y);
            paper = egui::Rect::from_center_size(paper.center(), dim * scale);
            ui.painter().rect_filled(paper, 0., egui::Color32::WHITE);
            paper = paper.shrink(s.margin as f32 * scale);
        } else if web {
            if mobile {
                let w = size.x.min(size.y * 0.52).min(390.);
                paper = egui::Rect::from_center_size(paper.center(), egui::vec2(w, size.y));
            }
            ink = if s.dark {
                egui::Color32::from_rgb(250, 249, 247)
            } else {
                egui::Color32::from_rgb(36, 38, 40)
            };
            let bg = if s.dark {
                egui::Color32::from_rgb(17, 20, 23)
            } else {
                egui::Color32::from_rgb(248, 246, 241)
            };
            ui.painter().rect_filled(paper, 0., bg);
            let title = self.project.web.title.trim();
            let title = if title.is_empty() {
                "Your photographs"
            } else {
                title
            };
            let header = ui.painter_at(paper.shrink(5.));
            header.text(
                paper.center_top() + egui::vec2(0., 8.),
                egui::Align2::CENTER_TOP,
                title,
                egui::FontId::proportional(if mobile { 16. } else { 22. }),
                ink,
            );
            header.text(
                paper.center_top() + egui::vec2(0., 36.),
                egui::Align2::CENTER_TOP,
                if self.view.base == 3 {
                    "Choose your favourites"
                } else {
                    "Portfolio"
                },
                egui::FontId::proportional(12.),
                ink,
            );
            paper = paper.shrink(6.);
            paper.min.y += 50.;
        }
        if !paper.is_positive() {
            return;
        }
        let tile = egui::vec2(paper.width() / cols as f32, paper.height() / rows as f32);
        let origin = paper.min;
        let start = per_page * page;
        let items = &self.project.items[start..(start + per_page).min(self.project.items.len())];
        let edge = if per_page == 1 { 1024 } else { 224 };
        let proxies = self.proxies.get_or_insert_with(Default::default);

        for (seat, item) in items.iter().enumerate() {
            let pos =
                origin + egui::vec2((seat % cols) as f32 * tile.x, (seat / cols) as f32 * tile.y);
            let rect = egui::Rect::from_min_size(pos, tile);
            if ui
                .interact(rect, ui.id().with(("proof", item.id)), egui::Sense::click())
                .on_hover_text(name(&item.path))
                .clicked()
            {
                self.page = Some(per_page * page + seat);
                self.reveal = self.page;
                self.view.prefs.pages = false;
            }
            let p = ui.painter_at(rect);
            if !sheet && !web {
                p.rect_filled(rect.shrink(2.), 3., egui::Color32::WHITE);
            }
            if sheet && s.panels.guides {
                p.rect_stroke(
                    rect,
                    0.,
                    egui::Stroke::new(1_f32, egui::Color32::LIGHT_GRAY),
                    egui::StrokeKind::Inside,
                );
            }
            let number = if sheet { s.numbers } else { tile.y > 34. };
            let mut area = rect.shrink(if sheet { 0. } else { 5. });
            if sheet {
                area = area.shrink2(egui::vec2(2.5 * scale, 0.));
                area.max.y -= if number { 15. * scale } else { 5. * scale };
            } else if number {
                area.max.y -= 18.;
            }
            if number {
                let label = if sheet {
                    format!("{:03}", per_page * page + seat + 1)
                } else if web {
                    format!(
                        "P{:04}{}",
                        item.id,
                        if self.view.base == 3 { "   Choose" } else { "" }
                    )
                } else {
                    format!("#{:05}", item.id)
                };
                p.text(
                    rect.center_bottom() - egui::vec2(0., if sheet { 3. * scale } else { 5. }),
                    egui::Align2::CENTER_BOTTOM,
                    label,
                    egui::FontId::proportional(if sheet { (10. * scale).max(4.) } else { 12. }),
                    ink,
                );
            }
            if !area.is_positive() {
                continue;
            }
            let proxy = item.version.is_some() || per_page == 1;
            let texture = if proxy {
                proxies.get(ui.ctx(), item, edge)
            } else {
                tiles.get(&item.path)
            };
            match texture {
                Some(Ok(tex)) => {
                    let dim = tex.size_vec2();
                    let scale = (area.width() / dim.x).min(area.height() / dim.y);
                    p.image(
                        tex.id(),
                        egui::Rect::from_center_size(area.center(), dim * scale),
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        egui::Color32::WHITE,
                    );
                }
                state => {
                    let msg = if state.is_none() {
                        if !proxy {
                            request.get_or_insert_with(|| item.path.clone());
                        }
                        "Loading…"
                    } else {
                        "Preview unavailable"
                    };
                    p.text(
                        area.center(),
                        egui::Align2::CENTER_CENTER,
                        msg,
                        egui::FontId::proportional(13.),
                        ink,
                    );
                }
            }
        }
        if let Some(path) = request {
            tiles.request(ui.ctx(), path, None);
        }
    }
}
