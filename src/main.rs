#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod activity;
mod adjust;
mod advanced;
mod auto;
mod camera;
mod catalog;
mod collections;
mod colour;
mod compare;
mod context;
mod crop;
mod deliver;
mod desk;
mod detail;
mod develop;
mod disk;
mod dock;
mod endurance;
mod external;
mod files;
mod gallery;
mod guidance;
mod hotkeys;
mod index;
mod ingest;
mod map;
mod merge;
mod metadata;
mod optics;
mod order;
mod organize;
mod output;
mod packed;
mod panning;
mod places;
mod portable;
mod precision;
mod presets;
mod profiles;
mod quick_exif;
mod relink;
mod rename;
mod review;
mod roll;
mod ruler;
#[cfg(windows)]
mod scaled;
#[cfg(target_os = "linux")]
#[path = "scaled_linux.rs"]
mod scaled;
mod sequences;
mod sets_check;
mod speed;
mod studio;
mod touch;
mod tree;
mod working_set;
mod workspace;
mod xmp;
use std::sync::Arc;
mod bench;
mod browser_ui;
mod decode;
#[cfg(test)]
mod format_tests;
mod gpu;
#[cfg(test)]
mod jump_trial;
mod library;
mod lossy_dng;
use eframe::egui::{self, Color32 as C, RichText as Text};
use image::RgbaImage;
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::Instant,
};

mod extra;
mod theme;
use theme::{accent, bg, fg, muted, panel, raised};
fn name(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
#[derive(Clone)]
struct Photo {
    img: Arc<RgbaImage>,
    detail: String,
    metadata: String,
    dims: String,
    thumb: Option<egui::ColorImage>,
}
fn small_preview(img: &RgbaImage) -> RgbaImage {
    let scale = (224. / img.width() as f32)
        .min(168. / img.height() as f32)
        .min(1.);
    image::imageops::thumbnail(
        img,
        (img.width() as f32 * scale).round().max(1.) as u32,
        (img.height() as f32 * scale).round().max(1.) as u32,
    )
}
fn render(
    path: &Path,
    develop: bool,
    need_tile: bool,
    token: &speed::Cancel,
) -> Result<Photo, String> {
    render_at(path, develop, need_tile, token, 2560)
}
fn render_at(
    path: &Path,
    develop: bool,
    need_tile: bool,
    token: &speed::Cancel,
    edge: u32,
) -> Result<Photo, String> {
    let start = Instant::now();
    let mut size = None;
    let ((full, meta), kind) = if !decode::raw(path) {
        (decode::browse(path, edge, token, &mut size)?, "IMAGE")
    } else if develop {
        (decode::controlled(path, false, token)?, "RAW")
    } else {
        match decode::browse(path, edge, token, &mut size) {
            Ok(i) => (i, "EMBEDDED"),
            Err(_) => (decode::browser_fallback(path, edge, token)?, "RAW FALLBACK"),
        }
    };
    if speed::cancelled(token) {
        return Err("Superseded".into());
    }
    let (w, h) = size.unwrap_or((full.width(), full.height()));
    let img = if full.width().max(full.height()) > edge {
        full.thumbnail(edge, edge)
    } else {
        full
    }
    .into_rgba8();
    let thumb = need_tile.then(|| library::tile(&small_preview(&img)));
    let mb = path.metadata().map_or(0, |m| m.len()) as f64 / 1e6;
    Ok(Photo {
        metadata: meta,
        thumb,
        dims: format!("{w} × {h}   ·   {mb:.1} MB"),
        detail: format!(
            "{kind}   /   {w} × {h}   /   {} ms",
            start.elapsed().as_millis()
        ),
        img: Arc::new(img),
    })
}

type Reply = Result<Photo, String>;
struct Browser {
    studio: studio::Session,
    delivery: deliver::Workspace,
    dock: dock::Dock,
    tree: tree::Tree,
    extra: workspace::Extras,
    files: files::Dialog,
    relink: relink::Dialog,
    metadata: metadata::Dialog,
    migration: develop::migration::Dialog,
    places: places::Dialog,
    gallery: Option<Box<gallery::Dialog>>,
    merge: merge::Dialog,
    ingest: ingest::Dialog,
    activity: activity::Jobs,
    editor: Option<develop::Editor>,
    copied: Option<develop::Recipe>,
    paste_plan: Option<Box<develop::batch::Paste>>,
    hist_cache: Option<(u64, f32, develop::Histogram)>,
    desk: desk::Desk,
    org: organize::Organizer,
    paths: Vec<PathBuf>,
    working_set: working_set::WorkingSet,
    path_source: Option<working_set::PathSource>,
    folder_snapshot: Option<working_set::FolderSnapshot>,
    working_strip: bool,
    working_pick: Option<(PathBuf, Option<String>)>,
    working_notice: Option<(String, Instant)>,
    working_check: Option<(Vec<PathBuf>, mpsc::Receiver<Vec<PathBuf>>)>,
    working_missing: Option<Vec<PathBuf>>,
    working_output_check: Option<(
        Vec<working_set::Pick>,
        Vec<working_set::Pick>,
        mpsc::Receiver<Vec<PathBuf>>,
        bool,
    )>,
    working_output_choice: Option<desk::WorkingOutputChoice>,
    nav: browser_ui::Navigation,
    store: speed::Store,
    ahead: speed::Ahead,
    cancel: speed::Cancel,
    review: review::Review,
    inspect: speed::Inspection,
    fullscreen: bool,
    settings: bool,
    budget: usize,
    pressure: bool,
    throttle: bool,
    latency: f64,
    selected: usize,
    develop: bool,
    generation: u64,
    busy: Option<(u64, mpsc::Receiver<Reply>)>,
    pending: bool,
    photo: Option<Photo>,
    engine: Option<gpu::Engine>,
    frame: Option<gpu::Frame>,
    spare: Option<gpu::Frame>,
    cpu: bool,
    texture: Option<egui::TextureHandle>,
    ev: f32,
    info: String,
    adapter: String,
    smoke: bool,
    shown: u32,
    review_frames: u32,
    brush_trial: Option<Box<advanced::brush_trial::Trial>>,
    bench: Option<bench::Run>,
}
impl Browser {
    fn new(cc: &eframe::CreationContext<'_>, dir: PathBuf, smoke: bool, cpu: bool) -> Self {
        if smoke {
            match std::env::var("GRAINSTRIDE_SMALL_TEST").as_deref() {
                Ok("125") => cc.egui_ctx.set_pixels_per_point(1.25),
                Ok("150") => cc.egui_ctx.set_pixels_per_point(1.5),
                Ok("200") => cc.egui_ctx.set_pixels_per_point(2.),
                _ => {}
            }
        }
        theme::apply(&cc.egui_ctx, Default::default());
        let rs = cc.wgpu_render_state.clone().unwrap();
        let a = rs.adapter.get_info();
        let adapter = format!("{}  ·  {:?}", a.name, a.backend);
        println!("{adapter}");
        let mut engine = None;
        if !cpu && rs.device.limits().max_storage_buffers_per_shader_stage >= 2 {
            let e = gpu::Engine::new(rs);
            match e.verify() {
                Ok(n) if n <= 1 => {
                    println!("GPU verified, max channel error {n}/255");
                    engine = Some(e)
                }
                other => eprintln!("GPU comparison failed {other:?}"),
            }
        }
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let mut app = Self {
            studio: Default::default(),
            delivery: Default::default(),
            dock: Default::default(),
            tree: Default::default(),
            extra: Default::default(),
            files: Default::default(),
            relink: Default::default(),
            metadata: Default::default(),
            migration: Default::default(),
            places: Default::default(),
            gallery: None,
            merge: Default::default(),
            ingest: Default::default(),
            activity: Default::default(),
            editor: None,
            copied: None,
            paste_plan: None,
            hist_cache: None,
            desk: Default::default(),
            org: organize::Organizer::new(cc.egui_ctx.clone()),
            paths: vec![],
            working_set: working_set::WorkingSet::load(),
            path_source: None,
            folder_snapshot: None,
            working_strip: true,
            working_pick: None,
            working_notice: None,
            working_check: None,
            working_missing: None,
            working_output_check: None,
            working_output_choice: None,
            store: speed::Store::new(),
            ahead: Default::default(),
            cancel: Default::default(),
            review: Default::default(),
            inspect: Default::default(),
            fullscreen: false,
            settings: false,
            budget: speed::DEFAULT_MIB,
            pressure: false,
            throttle: false,
            latency: 0.,
            nav: browser_ui::Navigation::new(cc.egui_ctx.clone()),
            selected: 0,
            develop: false,
            generation: 0,
            busy: None,
            pending: false,
            photo: None,
            cpu: engine.is_none(),
            engine,
            frame: None,
            spare: None,
            texture: None,
            ev: 0.,
            info: String::new(),
            adapter,
            smoke,
            shown: 0,
            review_frames: 0,
            brush_trial: None,
            bench: std::env::var_os("GRAINSTRIDE_BENCH").map(|_| bench::Run {
                rendered: std::env::var_os("FASTBRIDGE_FRAME_CHECK")
                    .map(|_| Box::new(bench::rendered::Check::new())),
                endurance: endurance::Endurance::from_env(),
                scan: Some(Instant::now()),
                trace: std::env::var_os("FASTBRIDGE_VISIT_TRACE").map(|_| Box::default()),
                selections: std::env::var("GRAINSTRIDE_VISITS")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_default(),
                ..Default::default()
            }),
        };
        app.init_desk();
        if smoke && std::env::var("GRAINSTRIDE_CAPTURE").as_deref() == Ok("favorites") {
            app.dock.show(dock::Panel::Favorites);
        }
        // An explicit folder can enumerate while the edit index loads.
        // Pages are first consumed after the index is installed.
        let autoplay = std::env::args_os()
            .nth(1)
            .is_some_and(|v| v == "--autoplay");
        let restore = autoplay || std::env::args_os().len() == 1;
        if !restore && !dir.as_os_str().is_empty() {
            app.open(dir.clone());
        }
        app.refresh_edits();
        if restore && !app.try_restore_tabs() && !dir.as_os_str().is_empty() {
            app.open(dir);
        }
        if autoplay {
            app.ingest.open(false);
        }
        app
    }
    fn select(&mut self, idx: usize) {
        if self.paths.get(self.selected) != self.paths.get(idx) {
            self.working_pick = None;
        }
        self.nav.tiles.cancel_idle();
        if idx != self.selected {
            self.org.selection_changed();
        }
        self.generation += 1;
        speed::stop(&self.cancel);
        self.cancel = Default::default();
        self.review.reset();
        self.inspect.release();
        if self.nav.last_selection.elapsed() >= std::time::Duration::from_millis(300) {
            self.ahead.poll(false);
        }
        self.ahead.selected(
            self.selected,
            idx,
            &self.paths,
            self.develop,
            self.nav.columns,
        );
        self.nav.last_selection = Instant::now();
        self.selected = idx;
        self.nav.reveal = true;
        self.nav.return_grid = false;
        self.ev = 0.;
        self.photo = None;
        self.texture = None;
        if self
            .engine
            .as_ref()
            .is_some_and(|e| compact_dx12(&e.rs.adapter))
            && !self.paths.is_empty()
            && !self.cpu
        {
            if self.frame.is_some() {
                self.spare = self.frame.take();
            }
        } else {
            self.frame = None;
            self.spare = None;
        }
        self.pending = !self.paths.is_empty();
        self.info = if self.pending {
            "Loading…"
        } else {
            "Drop a photo or folder here"
        }
        .into();
    }
    fn view_size(&mut self, ctx: &egui::Context) {
        let edge = if self.nav.focus
            || self.develop
            || self.desk.captions.preview_quality == 2
            || (self.desk.captions.preview_quality != 1 && ctx.pixels_per_point() > 2.0)
        {
            2560
        } else {
            1024
        };
        let hq = self.desk.captions.preview_quality == 2;
        let quality_changed = self.store.raw_hq != hq;
        if edge == self.store.edge && !quality_changed {
            return;
        }
        self.store.raw_hq = hq;
        self.store.edge = edge;
        if self.pressure {
            self.store.resize(self.preview_budget());
        }
        self.ahead.cancel();
        if (edge == 2560 || quality_changed) && !self.develop && !self.paths.is_empty() {
            // Keep showing the same photo and preserve EV during the upgrade.
            self.generation += 1;
            speed::stop(&self.cancel);
            self.cancel = Default::default();
            self.pending = true;
            self.nav.last_selection = Instant::now();
            ctx.request_repaint();
        }
    }
    fn refresh(&mut self, ctx: &egui::Context) {
        let Some(photo) = &self.photo else { return };
        if let Some(engine) = &self.engine
            && !self.cpu
            && colour::gpu_exposure_compatible(self.ev)
        {
            self.texture = None;
            let f = self.frame.get_or_insert_with(|| {
                let adjusted = colour::mapped(&photo.img);
                let pixels = adjusted.as_ref().unwrap_or(&photo.img);
                if let Some(mut f) = self.spare.take()
                    && f.fits_preview(&photo.img, self.store.edge)
                {
                    f.replace(pixels);
                    return f;
                }
                engine.upload(pixels)
            });
            engine.adjust(f, self.ev);
        } else {
            self.frame = None;
            self.spare = None;
            let img = gpu::cpu(&photo.img, self.ev);
            let img = colour::mapped(&img).unwrap_or(img);
            self.texture = Some(ctx.load_texture(
                "CPU preview",
                egui::ColorImage::from_rgba_unmultiplied(
                    [img.width() as usize, img.height() as usize],
                    &img,
                ),
                Default::default(),
            ));
        }
    }
    fn measure(&mut self, ctx: &egui::Context) {
        let Some(mut run) = self.bench.take() else {
            return;
        };
        if let Some(check) = &run.rendered {
            if check.finished() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                self.bench = Some(run);
                ctx.request_repaint();
            }
            return;
        }
        if let Some(test) = &mut run.endurance {
            self.endurance_step(test, ctx);
            self.bench = Some(run);
            return;
        }
        if run.selections > 0 {
            let n = self.paths.len();
            let count = run.selections.min(n);
            if run.step == count {
                if run.web.is_some() || run.web_cycles.is_some() {
                    if let Some(restart) = run.poll_web(ctx) {
                        if restart {
                            self.select(0);
                            ctx.request_repaint();
                        }
                        self.bench = Some(run);
                    } else {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                } else if self.measure_filters(ctx) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    self.bench = Some(run);
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                return;
            }
            run.frames += 1;
            let ms = run.started.unwrap().elapsed().as_secs_f64() * 1000.;
            if let Some(trace) = &mut run.trace {
                trace.frame(run.frames, ms, self.pressure, self.throttle);
            }
            if run.frames == 2 {
                bench::sample(
                    if self.photo.is_some() {
                        "visit"
                    } else {
                        "failed"
                    },
                    ms,
                );
                run.trimmed += usize::from(self.pressure);
                run.throttled += usize::from(self.throttle);
                run.step += 1;
                if run.step.is_multiple_of(32) || run.step == count {
                    let [ram, disk, rendered] = self
                        .store
                        .counts
                        .each_ref()
                        .map(|n| n.load(std::sync::atomic::Ordering::Relaxed));
                    println!("CACHE,{},{ram},{disk},{rendered}", run.step);
                }
                if run.step == count {
                    run.report_ready();
                    if let Some(job) = &run.web {
                        assert!(!job.finished(), "Export ended before the last visit");
                        self.bench = Some(run);
                        ctx.request_repaint();
                    } else if std::env::var_os("GRAINSTRIDE_FILTER_BENCH").is_some() {
                        self.bench = Some(run);
                        ctx.request_repaint();
                    } else {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    return;
                }
                // Spread sequential blocks across the entire sorted folder.
                let block = 32.min(count);
                let i = run.step / block;
                let offset = i * block + i * (n - count) / count.div_ceil(block);
                self.select((offset + run.step % block).min(n - 1));
                run.started = Some(Instant::now());
                run.frames = 0;
            }
            self.bench = Some(run);
            ctx.request_repaint();
            return;
        }
        assert!(self.photo.is_some(), "{}", self.info);

        let label = if self.develop { "raw" } else { "preview" };
        let n = self.paths.len();
        run.frames += 1;
        if run.frames == 2 {
            bench::sample(label, run.started.unwrap().elapsed().as_secs_f64() * 1000.);
        }
        if (3..=8).contains(&run.frames) {
            if run.frames == 3 {
                run.slider = Some(Instant::now())
            }
            self.ev = (run.frames as f32 - 5.) * 0.25;
            self.refresh(ctx);
        }
        if run.frames == 9 {
            bench::sample(
                "slider",
                run.slider.unwrap().elapsed().as_secs_f64() * 1000. / 6.,
            );
        }
        if run.frames == 11 {
            run.step += 1;
            let laps = std::env::var("GRAINSTRIDE_LAPS")
                .ok()
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(2)
                .clamp(2, 100);
            if run.step == (laps + 1) * n
                || (run.step == laps * n && std::env::var_os("GRAINSTRIDE_PREVIEWS_ONLY").is_some())
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            self.develop = run.step >= laps * n;
            self.select(
                if !self.develop && run.step / n >= 2 && (run.step / n).is_multiple_of(2) {
                    (n - 2.min(n) + n - run.step % n) % n
                } else {
                    run.step % n
                },
            );
            run.frames = 0;
            run.started = Some(Instant::now());
        }
        self.bench = Some(run);
        ctx.request_repaint();
    }
    fn work(&mut self, ctx: &egui::Context) {
        if !self.pending || self.develop || !self.ahead.waiting(&self.paths[self.selected]) {
            self.ahead
                .poll(self.nav.last_selection.elapsed() < std::time::Duration::from_millis(300));
        }
        // A prefetched photo can already be waiting. Drain it on the selection frame.
        if self.pending
            && !self.develop
            && let Some(token) =
                self.ahead
                    .promote(&self.paths[self.selected], self.generation, &mut self.busy)
        {
            self.pending = false;
            self.cancel = token;
            if let Some(run) = &mut self.bench {
                run.promotions += 1;
            }
        }
        if let Some((generation, rx)) = &self.busy {
            match rx.try_recv() {
                Ok(res) => {
                    let id = *generation;
                    self.busy = None;
                    if id != self.generation && self.smoke {
                        println!("Discarded stale decode {id}");
                    }
                    if id == self.generation {
                        match res {
                            Ok(mut photo) => {
                                if let Some(run) = &mut self.bench
                                    && run.selections > 0
                                    && let Some(start) = run.started
                                {
                                    run.first_delivery(start.elapsed().as_secs_f64() * 1000.);
                                    if let Some(trace) = &mut run.trace {
                                        trace.delivery(&photo.detail, self.store.write_pressure());
                                    }
                                }
                                if let Some(tile) = photo.thumb.take() {
                                    self.nav.tiles.put(
                                        ctx,
                                        self.paths[self.selected].clone(),
                                        Ok(tile),
                                    );
                                }
                                self.info = photo.detail.clone();
                                self.latency =
                                    self.nav.last_selection.elapsed().as_secs_f64() * 1000.;
                                if self.bench.as_ref().is_none_or(|b| b.selections == 0) {
                                    println!("{} {}", name(&self.paths[self.selected]), self.info);
                                }
                                if self.frame.is_some() {
                                    self.spare = self.frame.take();
                                }
                                self.hist_cache = None;
                                self.photo = Some(photo);
                                self.refresh(ctx);
                            }
                            Err(e) => {
                                self.nav.tiles.put(
                                    ctx,
                                    self.paths[self.selected].clone(),
                                    Err(e.clone()),
                                );
                                self.info = e;
                            }
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    if *generation == self.generation {
                        self.info = "Decode worker stopped".into();
                    }
                    self.busy = None;
                }
                Err(_) => {}
            }
        }
        if self.busy.is_none() && self.pending {
            self.pending = false;
            if !self.develop
                && let Some((token, rx)) = self.ahead.take(&self.paths[self.selected])
            {
                self.cancel = token;
                if let Some(run) = &mut self.bench {
                    run.promotions += 1;
                }
                self.busy = Some((self.generation, rx));
                ctx.request_repaint();
                return;
            }
            let (tx, rx) = mpsc::sync_channel(1);
            self.busy = Some((self.generation, rx));
            let (file, dev, ctx) = (self.paths[self.selected].clone(), self.develop, ctx.clone());
            let need_tile =
                (!dev || !decode::raw(&file)) && !matches!(self.nav.tiles.get(&file), Some(Ok(_)));
            let store = self.store.clone();
            let token = self.cancel.clone();
            std::thread::spawn(move || {
                let _ = tx.send(store.read(&file, dev, need_tile, &token));
                ctx.request_repaint();
            });
        }
    }
}
impl eframe::App for Browser {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        if self.smoke
            && input.viewport_id == egui::ViewportId::ROOT
            && self.desk.compare.reviewing()
            && std::env::var_os("GRAINSTRIDE_SURVEY_BOUNDARY").is_some()
        {
            use egui::Key;
            let key = match self.review_frames {
                4 => Some(Key::End),
                6 => Some(Key::Delete),
                8 => Some(Key::Backspace),
                10 => Some(Key::G),
                _ => None,
            };
            if let Some(key) = key {
                for pressed in [true, false] {
                    input.events.push(egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed,
                        repeat: false,
                        modifiers: Default::default(),
                    });
                }
            }
        }
        if input.viewport_id == egui::ViewportId::ROOT
            && let Some(trial) = &mut self.brush_trial
        {
            trial.input(input);
        }
        if input.viewport_id == egui::ViewportId::ROOT
            && let Some(check) = self.bench.as_mut().and_then(|b| b.rendered.as_mut())
        {
            check.input(
                input,
                self.photo.as_ref(),
                self.selected,
                self.paths.len(),
                self.engine.as_ref().map(|g| &g.rs.device),
            );
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.working_set.set_close_frame(false);
        if let Some(trace) = self.bench.as_mut().and_then(|b| b.trace.as_mut()) {
            trace.begin_update(Instant::now());
        }
        let guide = !self.smoke && self.bench.is_none();
        if guide {
            guidance::begin(ctx);
        }
        self.observe_main_review();
        self.activity_begin(ctx);
        self.root_frame(ctx, frame);
        self.activity_end(ctx);
        if guide {
            guidance::show(ctx);
        }
        if !self.smoke || std::env::var("GRAINSTRIDE_RAW_TEST").as_deref() != Ok("shared-layout") {
            self.studio_windows(ctx);
        }
        self.adobe_encounter(ctx);
        if let Some(trace) = self.bench.as_mut().and_then(|b| b.trace.as_mut()) {
            trace.end_update();
        }
    }
}
impl Browser {
    fn root_frame(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if colour::follow_monitor(ctx, frame) {
            self.nav.tiles.clear();
            self.review.clear_tiles();
            self.frame = None;
            self.spare = None;
            self.refresh(ctx);
            if let Some(editor) = self.editor.as_mut() {
                editor.invalidate_display();
            }
        }
        self.output_background(ctx);
        self.delivery.background(ctx);
        if self.batch_progress(ctx) {
            return;
        }
        if self.smoke
            && self.review_frames >= 5
            && std::env::var("GRAINSTRIDE_RAW_TEST").as_deref() == Ok("done-strip")
        {
            self.check_batch_cache();
            return;
        }
        if self.smoke
            && self.shown >= 7
            && (self.settings
                || self.merge.visible
                || self.migration.visible
                || self.places.visible
                || self.ingest.visible()
                || self.metadata.visible())
        {
            self.review_frames += 1;
            // The shoot fixture uses at most five visible photos. Frame count
            // alone is unreliable while the asynchronous thumbnail reader runs.
            let awaiting_sheet = self.ingest.visible()
                && std::env::var("GRAINSTRIDE_DIALOG_TEST").as_deref() == Ok("shoot")
                && !self.ingest.sheet_capture_ready(ctx);
            assert!(
                !awaiting_sheet || self.review_frames < 3000,
                "Import sheet timeout"
            );
            // Frame counts alone can capture translucent controls on fast GPUs.
            let opened = ctx.data_mut(|data| {
                *data
                    .get_temp_mut_or_insert_with(egui::Id::new("smoke-dialog-opened"), Instant::now)
            });
            if !awaiting_sheet
                && opened.elapsed() >= std::time::Duration::from_millis(350)
                && self.review_frames >= if self.ingest.visible() { 45 } else { 15 }
            {
                if let Some(img) = ctx.input(|i| {
                    i.events.iter().find_map(|e| {
                        if let egui::Event::Screenshot { image, .. } = e {
                            Some(image.clone())
                        } else {
                            None
                        }
                    })
                }) {
                    let pixels: Vec<u8> = img.pixels.iter().flat_map(|p| p.to_array()).collect();
                    image::save_buffer(
                        "target/dialog.png",
                        &pixels,
                        img.width() as u32,
                        img.height() as u32,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                    println!("Dialog rendered {} × {}", img.width(), img.height());
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(70));
        }
        theme::apply(ctx, self.desk.appearance_preview(self.settings));
        if !self.smoke && self.bench.is_none() {
            if let Some(editor) = &mut self.editor {
                if editor.guard_window_close(ctx) {
                    return;
                }
            } else {
                if ctx.input(|i| i.viewport().close_requested()) && !self.activity.intercepted {
                    if self.guard_studio_close(ctx) {
                        return;
                    }
                    self.remember_tabs();
                }
                if !self.activity.intercepted && self.delivery.guard_close(ctx) {
                    return;
                }
            }
        }
        if !self.smoke
            && self.bench.is_none()
            && self.editor.is_none()
            && !self.activity.intercepted
        {
            let dialog = egui::Id::new("working-set-close-failure");
            let bypass = egui::Id::new("working-set-close-without-saving");
            let force_close = ctx
                .data_mut(|d| d.remove_temp::<bool>(bypass))
                .unwrap_or(false);
            let warning_open = ctx.data(|d| d.get_temp::<bool>(dialog)).unwrap_or(false);
            let close_requested = ctx.input(|i| i.viewport().close_requested());
            let mut closing_frame = close_requested && force_close;
            if close_requested && !force_close {
                if warning_open || self.working_set.close_pending() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                } else {
                    match self.working_set.begin_close() {
                        Ok(true) => closing_frame = true,
                        Ok(false) => ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose),
                        Err(error) => {
                            self.working_set.error = Some(error);
                            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                            ctx.data_mut(|d| d.insert_temp(dialog, true));
                        }
                    }
                }
            }
            if self.working_set.close_pending() {
                match self.working_set.poll_close() {
                    Some(Ok(())) => {
                        ctx.data_mut(|d| d.insert_temp(bypass, true));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Some(Err(_)) => ctx.data_mut(|d| d.insert_temp(dialog, true)),
                    None => {
                        egui::Window::new("Saving Working Set")
                            .collapsible(false).resizable(false).show(ctx, |ui| {
                                ui.label("Waiting for the Working Set to be saved...");
                            });
                        ctx.request_repaint_after(std::time::Duration::from_millis(50));
                        return;
                    }
                }
                if !ctx.data(|d| d.get_temp::<bool>(dialog)).unwrap_or(false) {
                    return;
                }
            }
            if ctx.data(|d| d.get_temp::<bool>(dialog)).unwrap_or(false) {
                egui::Window::new("Working Set could not be saved")
                    .collapsible(false).resizable(false).show(ctx, |ui| {
                        ui.label(self.working_set.error.as_deref().unwrap_or("The latest Working Set could not be saved."));
                        ui.label("Keep the window open to retry, or close and lose unsaved Working Set changes.");
                        ui.horizontal(|ui| {
                            if ui.button("Keep open").clicked() { ctx.data_mut(|d| d.remove::<bool>(dialog)); }
                            if ui.button("Close without saving").clicked() {
                                ctx.data_mut(|d| { d.remove::<bool>(dialog); d.insert_temp(bypass, true); });
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                    });
                return;
            }
            if closing_frame {
                self.working_set.set_close_frame(true);
                suppress_close_frame_input(ctx);
            }
        }
        // Review owns its shortlist until Enter or Escape. Keep the module
        // and folder controls from navigating behind it or changing inputs.
        if self.editor.is_none() && self.desk.compare.reviewing() {
            self.update_catalog(ctx);
            if self.survey_ui(ctx) {
                return;
            }
        }
        if self.editor.is_none()
            && let Some(engine) = &self.engine
        {
            adjust::release_idle(&engine.sensor, ctx);
        }
        self.poll_working_output_check();
        self.working_output_chooser_ui(ctx);
        if self.workspace_frame(ctx) {
            return;
        }
        if !self.desk.compare.reviewing() {
            self.custom_key(ctx);
        }
        let mut wait_for_gpu = self.throttle;
        // Keep the configured cache as an upper bound. Only trim idle previews
        // under sustained pressure and resume speculative reads after recovery.
        #[cfg(any(windows, target_os = "linux"))]
        if self.editor.is_none()
            && !self.develop
            && let Some(mb) = bench::working_set()
        {
            crate::develop::trim_sources(mb);
            let pressure = preview_pressure(self.pressure, mb);
            // Evict old previews first. Keep one directional reader until
            // there is too little headroom for another foreground decode.
            let throttle = preview_throttle(self.throttle, mb);
            if throttle && !self.throttle && !self.nav.focus {
                self.ahead.cancel();
            }
            self.throttle = throttle;
            // Parallel export owns transient CPU buffers. Retain the small
            // cache and cache-only prefetch without stalling every grid frame.
            wait_for_gpu = throttle && drain_preview_gpu(mb, output::parallel_active());
            if pressure != self.pressure {
                self.pressure = pressure;
                self.store.resize(self.preview_budget());
            }
        }
        // On DX12, rapid full-screen or comparison redraws can accumulate large outstanding
        // presentation resources. Drain before rendering another full frame.
        if (wait_for_gpu || self.fullscreen || self.desk.compare.active() || self.editor.is_some())
            && let Some(rs) = frame.wgpu_render_state()
            && compact_dx12(&rs.adapter)
        {
            let start = self.bench.as_ref().map(|_| Instant::now());
            crate::gpu::wait(&rs.device, wgpu::Maintain::Wait);
            if let (Some(t), Some(run)) = (start, &mut self.bench) {
                run.waits += 1;
                run.longest_wait_ms = run.longest_wait_ms.max(t.elapsed().as_secs_f64() * 1000.);
            }
        }
        let shared_layout =
            self.smoke && std::env::var("GRAINSTRIDE_RAW_TEST").as_deref() == Ok("shared-layout");
        let done_strip =
            self.smoke && std::env::var("GRAINSTRIDE_RAW_TEST").as_deref() == Ok("done-strip");
        if self.editor.is_some() && !shared_layout {
            if done_strip && self.review_frames == 1 {
                self.strip_key(ctx, egui::Key::PageDown);
                self.review_frames = 2;
            } else {
                self.edit_film(ctx);
            }
        }
        if let Some(editor) = &mut self.editor {
            let save_test = self.smoke
                && std::env::var("GRAINSTRIDE_RAW_TEST").as_deref() == Ok("save")
                && std::env::var_os("GRAINSTRIDE_DATA_HOME").is_some();
            let done = if shared_layout && editor.texture.is_some() {
                self.studio.capture_shared_layout(ctx, editor);
                false
            } else {
                editor.tick(ctx)
            } || self
                .bench
                .as_mut()
                .and_then(|b| b.endurance.as_mut())
                .is_some_and(|test| test.editor_tick(editor, ctx));
            if save_test && editor.detail.is_some() {
                editor.save().unwrap();
            }
            self.nav.collect_saved_settings(editor);
            if done || editor.saved && !editor.finishing {
                let saved = editor.saved;
                let quit = editor.quit_after_close();
                let target = editor.file.clone();
                let changed = editor.changed_paths();
                let editor_edge = editor.dimensions.into_iter().max().unwrap_or(1);
                let handoff = Instant::now();
                let prime = editor.browser_preview(self.store.edge);
                self.copied = editor.copied.take();
                self.editor = None;
                if saved {
                    self.update_saved(&changed);
                    self.nav.tiles.invalidate(&changed);
                    self.ahead.cancel();
                    self.desk.compare = Default::default();
                    self.select_after_develop(&target);
                    self.hist_cache = None;
                    if let Some((path, recipe, photo)) = prime
                        && self.store.edits.get(&path) == Some(recipe.clone())
                    {
                        self.nav.tiles.put(
                            ctx,
                            path.clone(),
                            Ok(library::tile(&small_preview(&photo.img))),
                        );
                        if self.paths.get(self.selected) == Some(&path) {
                            self.pending = false;
                            self.info = format!("{} · {} · Adjusted", name(&path), photo.dims);
                            self.photo = Some(photo.clone());
                            self.refresh(ctx);
                        }
                        if photo.img.width().max(photo.img.height())
                            >= self.store.edge.min(editor_edge)
                        {
                            self.store.prime_edit(&path, recipe, photo);
                        }
                        if self.smoke {
                            println!(
                                "Done preview handoff {:.2} ms",
                                handoff.elapsed().as_secs_f64() * 1000.
                            );
                        }
                        if save_test {
                            assert!(self.photo.is_some() && !self.pending);
                            let cached = self
                                .store
                                .read(&path, false, false, &Default::default())
                                .unwrap();
                            assert!(cached.detail.contains("RAM"));
                            println!("Saved edit visible in browser: {}", cached.detail);
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
                // Workflow snapshots the active recipe and selection on entry.
                // Finish updating Browse and the saved edit cache first.
                self.editor_return(ctx, saved, &target);
                if let Some(trial) = self.brush_trial.take() {
                    assert!(saved && !self.pending);
                    trial.verify_done(&target, self.photo.as_ref().unwrap());
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                if done_strip {
                    self.done_strip_verify();
                    self.review_frames = 4;
                }
                if quit {
                    self.close_window(ctx);
                }
                ctx.request_repaint();
            } else if self.smoke && std::env::var_os("GRAINSTRIDE_RAW_TEST").is_some() {
                if editor.texture.is_some() {
                    let test = std::env::var("GRAINSTRIDE_RAW_TEST").unwrap_or_default();
                    if done_strip {
                        assert!(
                            self.nav.last_selection.elapsed().as_secs() < 60,
                            "{}",
                            editor.status
                        );
                        Self::done_strip_edit(editor, &self.paths, &mut self.review_frames);
                        ctx.request_repaint_after(std::time::Duration::from_millis(16));
                        return;
                    }
                    if matches!(
                        test.as_str(),
                        "copy-deliver" | "copy-workflow" | "copy-proof"
                    ) {
                        self.copy_smoke_step(ctx, &test);
                        return;
                    }
                    if test == "linked-review" && self.review_frames < 2 {
                        assert!(
                            self.nav.last_selection.elapsed().as_secs() < 60,
                            "{}",
                            editor.status
                        );
                        self.studio.review_smoke(editor, &mut self.review_frames);
                        ctx.request_repaint_after(std::time::Duration::from_millis(16));
                        return;
                    }
                    if matches!(
                        test.as_str(),
                        "two-versions" | "linked-detail" | "recover-detail"
                    ) {
                        assert!(
                            self.nav.last_selection.elapsed().as_secs() < 60,
                            "{}",
                            editor.status
                        );
                        if self.review_frames == 3 {
                            self.nav.check_previous(&editor.file, "Dark", -1.);
                        }
                        if test == "recover-detail"
                            && self.review_frames == 2
                            && ctx.data(|d| d.get_temp::<u8>(egui::Id::new("recover-develop")))
                                != Some(14)
                        {
                            self.restore_smoke(ctx);
                        } else if self.studio.copy_window_smoke(
                            ctx,
                            editor,
                            &mut self.review_frames,
                            test != "two-versions",
                        ) {
                            self.nav.check_previous(&editor.file, "Light", 0.75);
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        ctx.request_repaint_after(std::time::Duration::from_millis(16));
                        return;
                    }
                    if self.review_frames == 0 {
                        editor.state.jump = matches!(
                            test.as_str(),
                            "mask"
                                | "full-brush"
                                | "foreground"
                                | "corner-linear"
                                | "corner-radial"
                                | "advanced"
                                | "mixer"
                                | "grading"
                                | "split-toning"
                        );
                        match test.as_str() {
                            "shared" => self.studio.open_shared_test(),
                            "transfer" => {
                                let mut source = editor.recipe.clone();
                                source.exposure = 0.75;
                                editor.single_paste = Some(develop::batch::Transfer::new(
                                    &source,
                                    Some("Reference image.NEF".into()),
                                ));
                            }
                            "export" => editor.output.open(&editor.defaults),
                            "corner-linear" | "corner-radial" => {
                                editor.state.tab = 3;
                                editor.state.advanced_ui.gradient_smoke(
                                    &mut editor.recipe.advanced,
                                    test == "corner-radial",
                                );
                            }
                            "mask-picker" => {
                                editor.state.tab = 3;
                                editor
                                    .state
                                    .advanced_ui
                                    .gradient_smoke(&mut editor.recipe.advanced, false);
                                editor.state.advanced_ui.open_mask_picker();
                            }
                            "brush-trial" => {
                                editor.state.tab = 3;
                                editor.state.jump = true;
                                advanced::brush_trial::prepare(
                                    &mut editor.state.advanced_ui,
                                    &mut editor.recipe.advanced,
                                );
                            }
                            "full-brush" => {
                                editor.state.tab = 3;
                                editor
                                    .state
                                    .advanced_ui
                                    .full_brush_smoke(&mut editor.recipe.advanced);
                            }
                            "foreground" => {
                                editor.state.tab = 3;
                                editor
                                    .state
                                    .advanced_ui
                                    .foreground_smoke(&mut editor.recipe.advanced);
                            }
                            "mask" => {
                                editor.state.tab = 3;
                                editor.state.advanced_ui.open(4);
                            }
                            "advanced" => editor.state.tab = 3,
                            "history" => editor.state.tab = 1,
                            "vertical" => editor.state.preview_vertical_tools(),
                            "corrections" => {
                                editor.state.tab = 3;
                                editor.state.advanced_ui.open(5);
                            }
                            "mixer" => {
                                editor.state.tab = 3;
                                editor.state.advanced_ui.open(1);
                            }
                            "split-toning" => {
                                editor.state.tab = 3;
                                editor.state.advanced_ui.open(7);
                            }
                            "grading" => {
                                editor.state.tab = 3;
                                editor.state.advanced_ui.open(2);
                            }
                            "auto" => {
                                editor.auto_tone();
                                editor.straighten(auto::Axis::Both);
                                println!(
                                    "Auto exposure {} angle {}",
                                    editor.recipe.exposure, editor.recipe.angle
                                );
                            }
                            _ => {}
                        }
                    }
                    let native = save_test
                        || std::env::var("GRAINSTRIDE_RAW_TEST").as_deref() == Ok("native");
                    if native && self.review_frames == 0 {
                        editor.recipe.exposure = 0.45;
                        if save_test {
                            editor.clipping = [true; 2];
                        }
                        if std::env::var_os("GRAINSTRIDE_TEST_DETAIL").is_some() {
                            let r = &mut editor.recipe;
                            r.distortion = 18.;
                            r.vignette = 23.;
                            r.horizontal = 7.;
                            r.vertical = 4.;
                            r.ca_red = 8.;
                            r.ca_blue = -6.;
                            r.sharpening = 63.;
                            r.luminance = 35.;
                            r.chroma = 50.;
                            r.masking = 18.;
                        }
                        editor.state.toggle_native();
                    }
                    self.review_frames += 1;
                    if test == "brush-trial" && self.review_frames > 8 {
                        let trial = self.brush_trial.get_or_insert_with(Default::default);
                        trial.draw(editor, ctx);
                        return;
                    }
                    let tools = std::env::var("GRAINSTRIDE_RAW_TEST").as_deref() == Ok("tools");
                    if self.review_frames > 8 && ((!native && !tools) || editor.detail.is_some()) {
                        if let Some(img) = ctx.input(|i| {
                            i.events.iter().find_map(|e| {
                                if let egui::Event::Screenshot { image, .. } = e {
                                    Some(image.clone())
                                } else {
                                    None
                                }
                            })
                        }) {
                            let pixels: Vec<_> =
                                img.pixels.iter().flat_map(|p| p.to_array()).collect();
                            image::save_buffer(
                                "target/editor.png",
                                &pixels,
                                img.width() as u32,
                                img.height() as u32,
                                image::ColorType::Rgba8,
                            )
                            .unwrap();
                            bench::sample("editor", 0.);
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                                Default::default(),
                            ));
                        }
                    }
                }
                assert!(
                    self.nav.last_selection.elapsed().as_secs() < 60,
                    "{}",
                    editor.status
                );
                ctx.request_repaint_after(std::time::Duration::from_millis(20));
            }
            return;
        }
        if self.files.visible() {
            self.controls(ctx);
            self.panels(ctx);
            if self.files.ui(ctx) {
                self.refresh_edits();
                self.navigate(self.nav.folder.clone());
            }
            return;
        }
        if self.relink.visible() {
            self.controls(ctx);
            self.panels(ctx);
            self.relink.ui(ctx);
            return;
        }
        if let Some(mut gallery) = self.gallery.take() {
            self.controls(ctx);
            self.panels(ctx);
            if gallery.ui(ctx) {
                self.gallery = Some(gallery);
            } else if let Some(picks) = gallery.filter.take() {
                self.org.filter.clear_criteria();
                self.org.filter.gallery = Some(picks);
                self.org.dirty = true;
                self.desk.multi.clear();
                ctx.request_repaint();
            }
            return;
        }
        if self.merge.visible {
            self.controls(ctx);
            self.panels(ctx);
            self.merge.ui(ctx);
            return;
        }
        if self.places.visible {
            self.controls(ctx);
            self.panels(ctx);
            self.places.ui(ctx);
            if !self.places.visible
                && let Some(paths) = self.places.take_selection()
            {
                let selected: std::collections::BTreeSet<_> = paths.into_iter().collect();
                if let Some(i) = self.paths.iter().position(|p| selected.contains(p)) {
                    self.choose(i, egui::Modifiers::NONE);
                    self.desk.multi = selected;
                    self.nav.reveal = true;
                }
            }
            return;
        }
        if self.migration.visible {
            self.controls(ctx);
            self.panels(ctx);
            if self.migration.ui(ctx) {
                self.edits_changed();
            }
            return;
        }
        if self.metadata.visible() {
            self.controls(ctx);
            self.panels(ctx);
            self.metadata.ui(ctx);
            return;
        }
        if self.ingest.visible() {
            self.controls(ctx);
            self.panels(ctx);
            self.import_frame(ctx);
            self.detach_import(ctx);
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        if self.desk.export_dialog.visible() {
            self.controls(ctx);
            self.panels(ctx);
            self.output_ui(ctx);
            if !self.desk.export_dialog.visible() {
                ctx.request_repaint();
            }
            return;
        }
        self.receive_pages();
        self.update_facts(ctx);
        self.update_catalog(ctx);
        // Filtering can select another photo and reset its pan and zoom.
        // Restore only once, after the new selection is known.
        if self.nav.scan.is_none()
            && let Some(z) = self.studio.pending_zoom.take()
            && self.nav.focus
            && !self.desk.compare.active()
            && !self.paths.is_empty()
        {
            self.review.reset();
            self.review.zoom = (z > 0.).then_some(z);
        }
        if self.survey_ui(ctx) || self.paste_ui(ctx) {
            return;
        }
        if !self.settings && !self.desk.rename.open {
            self.shortcuts(ctx);
            if !self.settings && !self.desk.rename.open {
                self.organize_keys(ctx);
            }
        }
        if self.editor.is_some() {
            ctx.request_repaint();
            return;
        }
        self.nav.tiles.poll(ctx);
        self.controls(ctx);
        self.view_size(ctx);
        let n = self.paths.len();
        if self.nav.scan.is_some() && (self.bench.is_some() || self.smoke) {
            ctx.request_repaint();
            return;
        }
        if let Some(run) = &mut self.bench
            && run.started.is_none()
        {
            assert!(!self.paths.is_empty(), "No benchmark files");
            if let Some(scan) = run.scan.take()
                && run.selections > 0
            {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                self.paths.hash(&mut h);
                println!("FILES,{n},{:x}", h.finish());
                bench::sample("scan", scan.elapsed().as_secs_f64() * 1000.);
            }
            run.frames += 1;
            if run.frames < 5 {
                ctx.request_repaint();
                return;
            }
            bench::sample("empty", 0.);
            if run.selections > 0 {
                run.begin_web(ctx);
            }
            if let Some(trace) = &mut run.trace {
                trace.reset_visit();
            }
            run.started = Some(Instant::now());
            run.frames = 0;
        }
        self.work(ctx);
        // Force a selection change in flight for the automated window test.
        if self.smoke && self.shown == 0 && self.nav.switched < 3 && n > 1 {
            self.nav.switched += 1;
            self.select(self.nav.switched % 2);
            assert!(self.photo.is_none() && self.frame.is_none() && self.texture.is_none());
            ctx.request_repaint();
        }
        // Start the next read while laying out the current photo. A selection
        // change inside the panels cancels any superseded work as usual.
        if (self.photo.is_some() || self.busy.is_some())
            && self.budget > 0
            && (!self.throttle || self.nav.focus || self.store.edge <= 1024)
            && n > 1
            && !self.develop
            && !self.desk.compare.native()
            && !self.review.needs_full()
            && !self.store.raw_hq
            && !self.pending
            && self.nav.scan.is_none()
        {
            self.ahead.warm(
                ctx,
                &self.store,
                &self.paths,
                self.selected,
                self.pressure,
                self.throttle && !self.nav.focus,
                self.busy.is_some() || self.nav.tiles.heavy(),
            );
        }
        self.panels(ctx);
        if std::mem::take(&mut self.desk.panel_key) {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id)
                }
            });
        }
        self.view_size(ctx);
        if !self.fullscreen && !self.nav.focus {
            self.review.reset();
        }
        if (self.review.needs_full() || self.desk.compare.native()) && self.photo.is_some() {
            self.ahead.cancel();
            self.inspect.edits = self.store.edits.clone();
            self.inspect
                .update(ctx, &self.paths[self.selected], self.generation);
        } else {
            self.inspect.release();
            self.review.clear_tiles();
        }
        if self.bench.is_some() && self.busy.is_none() && !self.pending {
            self.measure(ctx);
        }
        if self.smoke && self.busy.is_none() && !self.pending {
            if self.photo.is_none() {
                panic!("Smoke test failed: {}", self.info)
            }
            self.shown += 1;
            if self.shown > 10000 {
                panic!("Thumbnail timeout");
            }
            // Keep the full RAW warm-up as the default stress case. Also
            // measure Review directly from the grid with no prior development.
            let grid_survey = std::env::var("GRAINSTRIDE_DESK_TEST").as_deref() == Ok("survey")
                && std::env::var_os("GRAINSTRIDE_SURVEY_FROM_GRID").is_some();
            if self.shown == 2 && !grid_survey {
                self.ev = 0.75;
                self.refresh(ctx);
            }
            if self.shown == 3 && !grid_survey {
                self.nav.focus = true;
                self.view_size(ctx);
            }
            if self.shown == 4 && !grid_survey {
                assert_eq!(self.store.edge, 2560);
                assert_eq!(self.ev, 0.75);
                self.nav.focus = false;
                self.develop = true;
                self.select(self.selected);
            }
            // A compact viewport can show fewer than five tiles. The smoke
            // harness needs all five fixtures even when the grid correctly
            // defers off-screen work. Use its existing single decoder.
            if self.shown >= 7
                && self.nav.tiles.len() < n.min(5)
                && !self.nav.tiles.busy()
                && std::env::var_os("GRAINSTRIDE_SMALL_TEST").is_some()
                && let Some(path) = self
                    .paths
                    .iter()
                    .take(5)
                    .find(|path| self.nav.tiles.get(path).is_none())
            {
                println!(
                    "COMPACT,loading deferred tile after {}",
                    self.nav.tiles.len()
                );
                self.nav
                    .tiles
                    .request(ctx, path.clone(), self.store.disk.clone());
            }
            if self.shown >= 7 && self.nav.tiles.len() >= n.min(5) && !self.nav.tiles.busy() {
                if let Ok(mode) = std::env::var("GRAINSTRIDE_DIALOG_TEST") {
                    let paths = self.paths.iter().take(5).cloned().collect::<Vec<_>>();
                    match mode.as_str() {
                        "performance" => self.performance_settings(),
                        "appearance" => self.appearance_settings(),
                        "merge" => self.merge.open(paths, ctx),
                        "places" => self.places.open(paths, ctx),
                        "migration" => self.migration.open(paths, ctx),
                        "import" => self.ingest.open(false),
                        "shoot" => self.ingest.test_sheet(paths),
                        "metadata" => self.metadata.open(
                            paths.into_iter().map(|p| (p, Default::default())).collect(),
                            true,
                            self.desk.adobe_xmp_naming,
                            self.desk.xmp_develop,
                        ),
                        _ => panic!("Unknown dialog"),
                    }
                    ctx.request_repaint();
                    return;
                }
                if std::env::var_os("GRAINSTRIDE_RAW_TEST").is_some() {
                    if done_strip {
                        if self.review_frames >= 4 {
                            assert!(self.desk.scroll > 0.);
                            assert_eq!(
                                ctx.data(
                                    |d| d.get_temp::<usize>(egui::Id::new("smoke-visible-row"))
                                ),
                                Some(self.selected)
                            );
                            assert_eq!(self.selected, self.paths.len() - 1);
                            println!("DONE_GRID,{}", self.desk.scroll);
                            self.check_batch_cache();
                            return;
                        }
                        self.done_strip_start();
                    }
                    self.develop = false;
                    self.view_size(ctx);
                    self.raw_editor(ctx);
                    assert!(
                        self.editor.is_some(),
                        "Develop failed: {}",
                        self.desk.message
                    );
                    ctx.request_repaint();
                    return;
                }
                if let Ok(mode) = std::env::var("GRAINSTRIDE_DESK_TEST")
                    && !self.desk_smoke(ctx, &mode)
                {
                    ctx.request_repaint_after(std::time::Duration::from_millis(16));
                    return;
                }
                if std::env::var_os("GRAINSTRIDE_REVIEW_TEST").is_some() {
                    if !self.fullscreen {
                        self.nav.focus = true;
                        self.fullscreen = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                        self.review.toggle_zoom();
                    }
                    assert!(self.inspect.error.is_none(), "{:?}", self.inspect.error);
                    self.review_frames += 1;

                    if self.review.tile_count() == 0 || self.review_frames < 130 {
                        ctx.request_repaint_after(std::time::Duration::from_millis(16));
                        return;
                    }
                    println!(
                        "Native review {:?} tiles {}",
                        self.inspect.img.as_ref().unwrap().dimensions(),
                        self.review.tile_count()
                    );
                }
                if self.fullscreen {
                    bench::sample("fullscreen", 0.);
                }
                if std::env::var_os("GRAINSTRIDE_CAPTURE").is_some() {
                    if let Some(img) = ctx.input(|i| {
                        i.events.iter().find_map(|e| {
                            if let egui::Event::Screenshot { image, .. } = e {
                                Some(image.clone())
                            } else {
                                None
                            }
                        })
                    }) {
                        let pixels: Vec<u8> =
                            img.pixels.iter().flat_map(|p| p.to_array()).collect();
                        image::save_buffer(
                            "target/browser.png",
                            &pixels,
                            img.width() as u32,
                            img.height() as u32,
                            image::ColorType::Rgba8,
                        )
                        .unwrap();
                    } else {
                        ctx.send_viewport_cmd(
                            egui::ViewportCommand::Screenshot(Default::default()),
                        );
                        ctx.request_repaint();
                        return;
                    }
                }
                // A smoke step may switch sources after the frame's initial
                // readiness check and start a new decode.
                let Some(photo) = self.photo.as_ref() else {
                    ctx.request_repaint();
                    return;
                };
                println!(
                    "{} thumbnails, metadata {}",
                    self.nav.tiles.len(),
                    photo.metadata
                );
                println!("Rendered preview and RAW. CPU processing: {}", self.cpu);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint();
        }
    }
}
fn baseline() -> bool {
    std::env::var_os("GRAINSTRIDE_BENCH").is_some()
        && std::env::var_os("GRAINSTRIDE_BASELINE").is_some()
}
fn compact_dx12(adapter: &wgpu::Adapter) -> bool {
    adapter.get_info().backend == wgpu::Backend::Dx12 && !baseline()
}
#[cfg(any(windows, target_os = "linux"))]
fn preview_pressure(previous: bool, working_mb: f64) -> bool {
    working_mb > 320. || (previous && working_mb >= 270.)
}
#[cfg(any(windows, target_os = "linux"))]
fn drain_preview_gpu(working_mb: f64, parallel_export: bool) -> bool {
    !parallel_export || working_mb >= 700.
}
#[cfg(any(windows, target_os = "linux"))]
fn preview_throttle(previous: bool, working_mb: f64) -> bool {
    working_mb >= 380. || (previous && working_mb >= 355.)
}
impl Browser {
    fn preview_budget(&self) -> usize {
        if self.pressure {
            self.budget
                .min(if self.store.edge <= 1024 { 12 } else { 20 })
        } else {
            self.budget
        }
    }
}
#[cfg(windows)]
fn adapter_rank(kind: wgpu::DeviceType, backend: wgpu::Backend, vulkan: bool) -> (u8, bool) {
    use wgpu::DeviceType::*;
    // Keep hardware and discrete-GPU preference. For the same device class,
    // prefer the selected backend when it supports the current surface.
    let rank = match kind {
        DiscreteGpu => 0,
        IntegratedGpu => 1,
        VirtualGpu => 2,
        Other => 3,
        Cpu => 4,
    };
    let preferred = if vulkan {
        wgpu::Backend::Vulkan
    } else {
        wgpu::Backend::Dx12
    };
    (rank, backend != preferred)
}
fn main() -> eframe::Result {
    #[cfg(windows)]
    if std::env::var_os("GRAINSTRIDE_BENCH").is_none() && std::env::args_os().len() == 1 {
        std::panic::set_hook(Box::new(|err| {
            if let Some(path) =
                catalog::location().and_then(|p| p.parent().map(|p| p.join("last-crash.log")))
            {
                let _ = std::fs::write(path, err.to_string());
            }
        }));
    }
    let args = std::env::args_os().skip(1);
    let (mut smoke, mut cpu, mut probe) = (false, false, false);
    let mut dir = portable::samples().map(PathBuf::from).unwrap_or_default();
    for arg in args {
        if arg == "--autoplay" {
            // AutoPlay may append a volume path or a device identifier.
            // Import enumerates sources itself. Never treat these as switches.
            break;
        } else if arg == "--empty" {
            dir.clear();
        } else if arg == "--smoke" {
            smoke = true
        } else if arg == "--cpu" {
            cpu = true
        } else if arg == "--probe" {
            probe = true
        } else {
            dir = PathBuf::from(arg);
        }
    }
    if probe {
        let files = decode::files(&dir).expect("Could not read sample directory");
        assert!(!files.is_empty(), "No test images");
        let mut failures = 0;
        for p in files {
            for preview in [true, false] {
                match render(&p, !preview, false, &Default::default()) {
                    Ok(i) => {
                        if preview && i.detail.contains("FALLBACK") {
                            failures += 1;
                        }
                        println!("{} {} {}", name(&p), i.detail, i.metadata)
                    }
                    Err(e) => {
                        eprintln!("{} {e}", name(&p));
                        failures += 1;
                    }
                }
            }
        }
        assert_eq!(failures, 0);
        return Ok(());
    }
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(guidance::TITLE)
            .with_icon({
                let icon = image::load_from_memory(include_bytes!("../assets/fastbridge.png"))
                    .expect("bundled icon")
                    .into_rgba8();
                egui::IconData {
                    width: icon.width(),
                    height: icon.height(),
                    rgba: icon.into_raw(),
                }
            })
            .with_inner_size(
                if (smoke || std::env::var_os("GRAINSTRIDE_DATA_HOME").is_some())
                    && std::env::var_os("GRAINSTRIDE_SMALL_TEST").is_some()
                {
                    match std::env::var("GRAINSTRIDE_SMALL_TEST").as_deref() {
                        Ok("compact") if smoke => studio::MIN_WORKSPACE,
                        Ok("125" | "150") if smoke => [1536., 960.],
                        Ok("200") if smoke => [2048., 1360.],
                        Ok("laptop") => [1024., 680.],
                        _ => [960., 600.],
                    }
                } else {
                    [1440., 870.]
                },
            )
            .with_min_inner_size(studio::MIN_WORKSPACE),
        ..Default::default()
    };
    if cfg!(windows) && std::env::var_os("GRAINSTRIDE_VSYNC").is_none() {
        options.wgpu_options.present_mode = wgpu::PresentMode::AutoNoVsync;
        options.wgpu_options.desired_maximum_frame_latency = Some(1);
    }
    #[cfg(windows)]
    let mut fallback = None;
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        #[cfg(windows)]
        if std::env::var_os("WGPU_BACKEND").is_none()
            && std::env::var_os("WGPU_POWER_PREF").is_none()
        {
            let vulkan = desk::prefer_vulkan();
            // Loading both drivers at startup can keep substantial allocations
            // resident even when only one backend is used. Retain the full
            // adapter selection for a single retry before Browser exists.
            fallback = Some(setup.instance_descriptor.backends);
            setup.instance_descriptor.backends = if vulkan {
                wgpu::Backends::VULKAN
            } else {
                wgpu::Backends::DX12
            };
            let exercise_retry = std::env::var_os("GRAINSTRIDE_BENCH").is_some()
                && std::env::var_os("FASTBRIDGE_TEST_ADAPTER_FAILURE").is_some();
            setup.native_adapter_selector = Some(std::sync::Arc::new(move |adapters, surface| {
                if exercise_retry {
                    return Err("Simulated unavailable graphics backend".to_owned());
                }
                adapters
                    .iter()
                    .filter(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
                    .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
                    .min_by_key(|a| {
                        let i = a.get_info();
                        adapter_rank(i.device_type, i.backend, vulkan)
                    })
                    .cloned()
                    .ok_or_else(|| "No graphics adapter supports this window".to_owned())
            }));
        }
        let default_descriptor = setup.device_descriptor.clone();
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let mut desc = default_descriptor(adapter);
            if compact_dx12(adapter) {
                desc.memory_hints = wgpu::MemoryHints::Manual {
                    suballocated_device_memory_block_size: (8 << 20)..(16 << 20),
                };
                // DX12 uses this limit for a shader-visible descriptor heap. The
                // viewer binds a handful of resources, not a million-entry scene.
                desc.required_limits.max_non_sampler_bindings = 4096;
            }
            desc
        });
    }
    let created = std::rc::Rc::new(std::cell::Cell::new(false));
    let launch = |options| {
        let created = created.clone();
        let dir = dir.clone();
        eframe::run_native(
            "FastBridge Photo Viewer",
            options,
            Box::new(move |cc| {
                created.set(true);
                Ok(Box::new(Browser::new(cc, dir, smoke, cpu)))
            }),
        )
    };
    #[cfg(windows)]
    if let Some(backends) = fallback {
        let result = launch(options.clone());
        if created.get() || !matches!(&result, Err(eframe::Error::Wgpu(_))) {
            return result;
        }
        eprintln!("Preferred graphics backend unavailable. Trying available adapters.");
        if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup
        {
            setup.instance_descriptor.backends = backends;
            setup.native_adapter_selector = None;
        }
    }
    launch(options)
}

// Preserve viewport close events for downstream guards while removing all user
// input on the final close frame. The Working Set also rejects mutations in that
// frame because egui may already have computed a widget response.
fn suppress_close_frame_input(ctx: &egui::Context) {
    ctx.input_mut(|input| {
        let mut clean = egui::InputState::default();
        clean.raw = input.raw.clone();
        clean.raw.events.clear();
        clean.raw.hovered_files.clear();
        clean.raw.dropped_files.clear();
        clean.screen_rect = input.screen_rect;
        clean.pixels_per_point = input.pixels_per_point;
        clean.max_texture_side = input.max_texture_side;
        clean.time = input.time;
        clean.unstable_dt = input.unstable_dt;
        clean.predicted_dt = input.predicted_dt;
        clean.stable_dt = input.stable_dt;
        clean.focused = input.focused;
        *input = clean;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn final_close_frame_discards_user_actions_but_preserves_close_for_guards() {
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().events.push(egui::ViewportEvent::Close);
        raw.events.push(egui::Event::Key { key: egui::Key::W, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
        let output = ctx.run(raw, |ctx| {
            assert!(ctx.input(|i| i.viewport().close_requested() && i.key_pressed(egui::Key::W)));
            suppress_close_frame_input(ctx);
            assert!(ctx.input(|i| i.viewport().close_requested()));
            assert!(!ctx.input(|i| i.key_pressed(egui::Key::W)));
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        });
        assert!(output.viewport_output[&egui::ViewportId::ROOT].commands.iter().any(|c| matches!(c, egui::ViewportCommand::CancelClose)));
    }

    #[cfg(windows)]
    #[test]
    fn memory_pressure_uses_hysteresis_and_adapter_keeps_hardware_priority() {
        use wgpu::{
            Backend::{Dx12, Vulkan},
            DeviceType::{Cpu, DiscreteGpu, IntegratedGpu},
        };
        assert!(
            adapter_rank(IntegratedGpu, Dx12, false) < adapter_rank(IntegratedGpu, Vulkan, false)
        );
        assert!(
            adapter_rank(DiscreteGpu, Vulkan, false) < adapter_rank(IntegratedGpu, Dx12, false)
        );
        assert!(adapter_rank(IntegratedGpu, Vulkan, false) < adapter_rank(Cpu, Dx12, false));
        assert!(
            adapter_rank(IntegratedGpu, Vulkan, true) < adapter_rank(IntegratedGpu, Dx12, true)
        );
        assert!(adapter_rank(DiscreteGpu, Dx12, true) < adapter_rank(IntegratedGpu, Vulkan, true));
        assert!(!preview_pressure(false, 310.));
        assert!(preview_pressure(false, 321.));
        assert!(preview_pressure(true, 310.));
        assert!(!preview_pressure(true, 269.));
    }
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn trim_old_previews_before_stalling_the_gpu_and_prefetcher() {
        assert!(drain_preview_gpu(390., false));
        assert!(!drain_preview_gpu(600., true));
        assert!(drain_preview_gpu(700., true));
        let mut trim = false;
        let mut stop = false;
        for (mb, expected) in [
            (300., (false, false)),
            (321., (true, false)),
            (355., (true, false)),
            (360., (true, false)),
            (380., (true, true)),
            (358., (true, true)),
            (324., (true, false)),
            (269., (false, false)),
        ] {
            trim = preview_pressure(trim, mb);
            stop = preview_throttle(stop, mb);
            assert_eq!((trim, stop), expected);
        }
    }
    #[test]
    fn exposure_identity_and_clipping() {
        let img = RgbaImage::from_fn(256, 1, |x, _| image::Rgba([x as u8; 4]));
        let neutral = gpu::cpu(&img, 0.);
        let bright = gpu::cpu(&img, 1.);
        let dark = gpu::cpu(&img, -1.);
        for x in 0..256 {
            assert_eq!(neutral[(x, 0)][0], x as u8);
            assert!(dark[(x, 0)][0] <= x as u8 && bright[(x, 0)][0] >= x as u8);
        }
        assert_eq!(bright[(255, 0)][0], 255);
        assert_eq!(bright[(0, 0)][0], 0);
    }
    #[test]
    fn recognizes_camera_extensions() {
        for p in [
            "a.ArW", "a.NeF", "a.ORF", "a.CR2", "a.cr3", "a.DNG", "a.3FR", "a.rAf", "a.RW2",
            "a.pef", "a.IIQ", "a.srw", "a.ORI", "a.MRW", "a.RWL", "a.X3F", "a.sti",
        ] {
            assert!(decode::supported(Path::new(p)));
            assert!(decode::raw(Path::new(p)))
        }
        assert!(!decode::raw(Path::new("x.dng.xmp")));
    }
    #[test]
    fn truncated_raw_is_an_error() {
        let file =
            std::env::temp_dir().join(format!("grainstride-{}-truncated.dng", std::process::id()));
        std::fs::File::create_new(&file).unwrap();
        std::fs::write(&file, b"II*\0invalid").unwrap();
        let failed = decode::load(&file, false).is_err();
        std::fs::remove_file(file).unwrap();
        assert!(failed);
    }
}
