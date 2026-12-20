//! Offline merge of original frames, one decoded input at a time.
mod align;
mod bracket;
#[cfg(test)]
mod fixture;
mod stitch;
use crate::{
    decode,
    develop::{self, Linear, Recipe},
    egui, speed,
};
use image::Rgb;
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Hdr,
    Panorama,
}
#[derive(Clone, Copy, PartialEq)]
enum Projection {
    Flat,
    Cylindrical,
}
#[derive(Clone, Copy, PartialEq)]
struct Settings {
    mode: Mode,
    projection: Projection,
    fov: f32,
    ghost: f32,
    align: bool,
    exposure: f32,
    edge: u32,
    full: bool,
    feather: f32,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Hdr,
            projection: Projection::Flat,
            fov: 60.,
            ghost: 0.5,
            align: true,
            exposure: 0.,
            edge: 2400,
            full: false,
            feather: 0.65,
        }
    }
}
fn check(token: &speed::Cancel) -> Result<(), String> {
    if speed::cancelled(token) {
        Err("Merge cancelled.".into())
    } else {
        Ok(())
    }
}
fn size_guard(w: u32, h: u32, s: Settings) -> Result<(), String> {
    let pixels = u64::from(w) * u64::from(h);
    if pixels > 64_000_000 {
        let edge = (f64::from(w.max(h)) * (64_000_000. / pixels as f64).sqrt()).floor() as u32;
        if s.full || s.edge > edge {
            return Err(format!(
                "Input exceeds 64 MP. Turn off full size and set the input edge to {} px or less.",
                edge.min(10_000)
            ));
        }
    }
    Ok(())
}
fn load(path: &Path, s: Settings, token: &speed::Cancel) -> Result<Linear, String> {
    check(token)?;
    let img = decode::linear_recipe(
        path,
        token,
        Recipe {
            camera_colour: false,
            ..Default::default()
        },
    )?;
    let (w, h) = img.dimensions();
    if w.min(h) < 32 {
        return Err("Frame too small for alignment.".into());
    }
    size_guard(w, h, s)?;
    let img = if !s.full && w.max(h) > s.edge {
        let k = s.edge as f32 / w.max(h) as f32;
        image::imageops::resize(
            &img,
            (w as f32 * k).round().max(1.) as u32,
            (h as f32 * k).round().max(1.) as u32,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };
    if img.width().min(img.height()) < 32 {
        return Err("Frame too narrow for alignment.".into());
    }
    Ok(img)
}
fn weight(p: [u16; 3]) -> f32 {
    let peak = p.into_iter().max().unwrap() as f32 / 65535.;
    if peak > 0.992 {
        return 0.00001;
    }
    (peak * (1. - peak)).max(0.0001)
}
fn ghost_weight(a: [u16; 3], b: [u16; 3], gain: f32, amount: f32) -> f32 {
    if amount <= 0. || a.iter().any(|&v| v > 64000) || a[1] < 500 {
        return 1.;
    }
    let diff = (0..3)
        .map(|k| (a[k] as f32 - b[k] as f32 * gain).abs())
        .fold(0., f32::max);
    let limit = (1.05 - amount) * (a[1] as f32 + 3000.);
    (2. - diff / limit).clamp(0., 1.)
}
fn process(paths: &[PathBuf], s: Settings, token: &speed::Cancel) -> Result<Linear, String> {
    if !(2..=12).contains(&paths.len()) {
        return Err("Choose 2–12 frames.".into());
    }
    let mut img = match s.mode {
        Mode::Hdr => bracket::hdr(paths, s, token)?,
        Mode::Panorama => stitch::panorama(paths, s, token)?,
    };
    let lut = develop::transfer();
    for block in img.as_mut().chunks_mut(65536) {
        check(token)?;
        for v in block {
            *v = lut[*v as usize];
        }
    }
    Ok(img)
}

enum Outcome {
    Preview(egui::ColorImage),
    Saved(PathBuf),
}
#[derive(Default)]
pub struct Dialog {
    pub visible: bool,
    paths: Vec<PathBuf>,
    settings: Settings,
    message: String,
    cancel: speed::Cancel,
    running: Option<mpsc::Receiver<Result<Outcome, String>>>,
    preview: Option<crate::colour::Preview>,
}
impl Dialog {
    pub fn open(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        self.visible = true;
        if self.running.is_none() {
            self.paths = paths;
            self.preview = None;
            self.message.clear();
        }
        ctx.request_repaint();
    }
    fn start(&mut self, ctx: &egui::Context, dest: Option<PathBuf>) {
        if let Some(p) = dest.as_ref()
            && (!matches!(decode::extension(p).as_str(), "tif" | "tiff")
                || p.try_exists().unwrap_or(true))
        {
            self.message = "Choose a new .tif or .tiff name.".into();
            return;
        }
        let (tx, rx) = mpsc::channel();
        let paths = self.paths.clone();
        let mut settings = self.settings;
        self.cancel = Default::default();
        let token = self.cancel.clone();
        let ctx = ctx.clone();
        self.message = "Aligning and blending…".into();
        let job = std::thread::Builder::new()
            .name("photo-merge".into())
            .spawn(move || {
                let result = (|| -> Result<Outcome, String> {
                    if dest.is_none() {
                        settings.full = false;
                        settings.edge = settings.edge.min(880);
                    }
                    let img = process(&paths, settings, &token)?;
                    check(&token)?;
                    if let Some(path) = dest {
                        develop::export_tagged(
                            &path,
                            &img,
                            crate::colour::Space::Srgb,
                            300,
                            &Default::default(),
                        )?;
                        Ok(Outcome::Saved(path))
                    } else {
                        Ok(Outcome::Preview(egui::ColorImage {
                            size: [img.width() as usize, img.height() as usize],
                            pixels: img
                                .pixels()
                                .map(|p| {
                                    let [r, g, b] = p.0.map(|v| (v >> 8) as u8);
                                    egui::Color32::from_rgb(r, g, b)
                                })
                                .collect(),
                        }))
                    }
                })();
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        match job {
            Ok(_) => self.running = Some(rx),
            Err(e) => self.message = e.to_string(),
        }
    }
    pub fn ui(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.running {
            let update = match rx.try_recv() {
                Ok(v) => Some(v),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("Merge worker stopped.".into())),
                _ => None,
            };
            if let Some(done) = update {
                self.running = None;
                match done {
                    Ok(Outcome::Preview(img)) => {
                        self.preview = Some(crate::colour::Preview::new(ctx, "merge", img));
                        self.message =
                            "Draft preview · Alignment is recalculated at export size.".into();
                    }
                    Ok(Outcome::Saved(path)) => self.message = format!("Saved {}", path.display()),
                    Err(e) => self.message = e,
                }
            }
        }
        if !self.visible {
            return;
        }
        let mut visible = true;
        let busy = self.running.is_some();
        egui::Window::new("Photo Merge").default_width(510.).max_width((ctx.screen_rect().width()-32.).max(200.)).max_height((ctx.screen_rect().height()-60.).max(150.)).open(&mut visible).vscroll(true).show(ctx,|ui|{
 ui.small("Uses originals without catalog edits. Writes a new 16-bit sRGB TIFF.");
 let valid=(2..=12).contains(&self.paths.len());
 if !valid{ui.label("Select 2–12 overlapping or bracketed photos.");return;}
 ui.add_enabled_ui(!busy,|ui|{
 let old=self.settings;
 let s=&mut self.settings;
 ui.horizontal(|ui|{
 ui.selectable_value(&mut s.mode,Mode::Hdr,"HDR");
 ui.selectable_value(&mut s.mode,Mode::Panorama,"Panorama");
 });
 match s.mode {
 Mode::Hdr=>{
 ui.label("Use a middle exposure first. Moving subjects favour the first frame.");
 ui.checkbox(&mut s.align,"Align translations");
 ui.add(egui::Slider::new(&mut s.ghost,0.0..=1.0).text("Deghost"));
 ui.add(egui::Slider::new(&mut s.exposure,-3.0..=3.0).text("Exposure EV"));
 }
 Mode::Panorama=>{
 ui.label("Order left to right with at least 20% overlap. Edges are cropped.");
 ui.horizontal(|ui|{
 ui.selectable_value(&mut s.projection,Projection::Flat,"Planar");
 ui.selectable_value(&mut s.projection,Projection::Cylindrical,"Cylindrical");
 });
 if s.projection==Projection::Cylindrical{ui.add(egui::Slider::new(&mut s.fov,20.0..=120.).text("Horizontal field of view °"));}
 ui.add(egui::Slider::new(&mut s.feather,0.02..=1.).text("Seam feather"));
 }
 }
 ui.checkbox(&mut s.full,"Full-size TIFF (no input resizing)");
 if s.full {ui.small("Up to 64 MP per frame, 100 MP panorama. Large brackets may use up to 1 GB of temporary storage.");} else {ui.add(egui::Slider::new(&mut s.edge,1024..=10000).text("Max input edge (px)"));}
 let mut reorder=None;
 egui::ScrollArea::vertical().max_height(130.).show(ui,|ui|{
 for (i,p) in self.paths.iter().enumerate(){ui.horizontal(|ui|{
 if ui.add_enabled(i>0,egui::Button::new("Up")).clicked(){reorder=Some(i);}
 ui.label(p.file_name().unwrap_or_default().to_string_lossy());
 });}
 });
 if let Some(i)=reorder{self.paths.swap(i,i-1);}
 if old!=*s||reorder.is_some(){self.preview=None;self.message.clear();}
 ui.horizontal(|ui|{
 if ui.button("Preview").clicked(){self.start(ctx,None);}
 if ui.button("Merge to new TIFF…").clicked() && let Some(path)=rfd::FileDialog::new().set_file_name("Merge.tif").add_filter("TIFF",&["tif","tiff"]).save_file(){self.start(ctx,Some(path));}
 });
 });
 if busy{ui.horizontal(|ui|{ui.spinner();if ui.button("Cancel").clicked(){speed::stop(&self.cancel);}});}
 if let Some(t)=&mut self.preview{ui.add(egui::Image::new(t.get()).max_size(egui::vec2(ui.available_width(),300.)));}
 ui.label(&self.message);
 });
        self.visible = visible || busy;
        if !self.visible {
            self.preview = None;
        }
    }
}
#[test]
fn rejects_motion_and_preserves_clipped_recovery() {
    assert_eq!(ghost_weight([20000; 3], [50000; 3], 1., 0.9), 0.);
    assert_eq!(ghost_weight([65535; 3], [10000; 3], 5., 1.), 1.);
    assert!(weight([65535; 3]) < weight([25000; 3]));
}
