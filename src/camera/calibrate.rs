use super::*;
use crate::decode::as_shot::DngWhite;
use crate::decode::as_shot::Table;
use crate::develop::Linear;
use serde::{Deserialize, Serialize};

fn linear(x: f32) -> f32 {
    let x = x / 255.;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}
// CIELAB with the sRGB D65 reference white.
fn lab(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|x| linear(x as f32));
    let f = |v: f32| {
        if v > 216. / 24389. {
            v.cbrt()
        } else {
            (24389. / 27. * v + 16.) / 116.
        }
    };
    let x = f((0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047);
    let y = f(0.2126729 * r + 0.7151522 * g + 0.072175 * b);
    let z = f((0.0193339 * r + 0.119192 * g + 0.9503041 * b) / 1.08883);
    [116. * y - 16., 500. * (x - y), 200. * (y - z)]
}

// Use the same native 11×11 neighbourhood for both points. Display profiles,
// proof overlays and diagnostic colours must not affect exposure matching.
fn patch(img: &Linear, strict: bool) -> Result<f32, &'static str> {
    let mut y = Vec::with_capacity(121);
    for p in img.pixels() {
        if strict && p.0.iter().any(|&v| v >= 65280 || v <= 255) {
            return Err("Clipped patch. Choose another pin.");
        }
        let [r, g, b] = p.0.map(|v| linear(v as f32 / 257.));
        y.push(0.2126 * r + 0.7152 * g + 0.0722 * b);
    }
    y.sort_unstable_by(f32::total_cmp);
    let n = y.len();
    if n < 25 {
        return Err("Choose a larger image");
    }
    let mid = y[n / 2];
    if strict && (!(0.02..=0.88).contains(&mid) || y[n * 9 / 10] - y[n / 10] > mid * 0.25) {
        return Err("Sample a flatter midtone patch.");
    }
    Ok(mid)
}

fn patch_area(src: &Linear, r: &Recipe, uv: [f32; 2]) -> [u32; 4] {
    let [w, h] = develop::dimensions(src, r.clone());
    let axis = |v: f32, n: u32| {
        ((v * n as f32) as u32)
            .saturating_sub(5)
            .min(n.saturating_sub(11))
    };
    [axis(uv[0], w), axis(uv[1], h), w.min(11), h.min(11)]
}

fn match_ev(src: &Linear, r: &Recipe, area: [u32; 4], target: f32) -> Result<f32, &'static str> {
    let mut trial = r.clone();
    let mut lo = (r.exposure - 2.).max(-5.);
    let mut hi = (r.exposure + 2.).min(5.);
    let mut best = (f32::INFINITY, r.exposure);
    for _ in 0..10 {
        trial.exposure = (lo + hi) * 0.5;
        let sample = patch(&develop::native_tile(src, trial.clone(), area), false)?;
        let error = (sample / target).log2().abs();
        if error < best.0 {
            best = (error, trial.exposure)
        }
        if sample < target {
            lo = trial.exposure
        } else {
            hi = trial.exposure
        }
        if error < 0.005 {
            break;
        }
    }
    if best.0 > 0.1 {
        return Err("No reliable match within two stops.");
    }
    trial.exposure = best.1;
    patch(&develop::native_tile(src, trial, area), true)?;
    Ok(best.1)
}

#[test]
fn patch_match_rejects_bad_samples_and_recovers_tone() {
    for v in [0, 65535] {
        assert!(patch(&Linear::from_pixel(11, 11, image::Rgb([v; 3])), true).is_err());
    }
    let textured = Linear::from_fn(11, 11, |x, _| {
        image::Rgb([if x < 5 { 30000 } else { 49000 }; 3])
    });
    assert!(patch(&textured, true).is_err());
    let img = Linear::from_pixel(11, 11, image::Rgb([11200; 3]));
    let mut r = Recipe {
        contrast: 25.,
        exposure: 0.6,
        ..Default::default()
    };
    let area = patch_area(&img, &r, [0.95, 0.]);
    let goal = patch(&develop::native_tile(&img, r.clone(), area), true).unwrap();
    r.exposure = 0.;
    assert!((match_ev(&img, &r, area, goal).unwrap() - 0.6).abs() < 0.03);
}

fn neutral(src: &Linear) -> Option<(f32, f32)> {
    let mut points = Vec::new();
    for p in src
        .pixels()
        .step_by((src.as_raw().len() / 3).div_ceil(32768).max(1))
    {
        let [r, g, b] = p.0.map(|v| v as f32);
        let min = r.min(g).min(b);
        let max = r.max(g).max(b);
        if min > 900. && max < 60000. && min > max * 0.52 {
            points.push((
                (max - min) / max,
                75. * (b / r).log2(),
                90. * (g / (r * b).sqrt()).log2(),
            ));
        }
    }
    if points.len() < 16 {
        return None;
    }
    points.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let n = points.len().div_ceil(3);
    let (t, g) = points[..n]
        .iter()
        .fold((0., 0.), |(t, g), v| (t + v.1, g + v.2));
    Some((
        (t / n as f32).clamp(-100., 100.),
        (g / n as f32).clamp(-100., 100.),
    ))
}

fn key(e: &develop::Editor) -> String {
    format!(
        "color_pins1:{:?}:{}:{}",
        catalog::key(&e.file),
        e.stamp.0,
        e.stamp.1
    )
}
pub(super) struct Readings {
    recipe: Recipe,
    source: std::sync::Weak<Linear>,
    pins: Vec<[f32; 2]>,
    values: Vec<([u8; 3], [u8; 3])>,
}
impl State {
    pub(super) fn camera_table(&self, file: &std::path::Path) -> Option<&Table> {
        if self.kelvin.is_some()
            || file
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("dng"))
        {
            return None;
        }
        self.as_shot.as_ref()?.table.as_ref()
    }
}
impl develop::Editor {
    // Called after the picker, presets and relative sliders have all run,
    // before comparing recipes for undo. Avoid touching the disk here.
    pub(super) fn sync_chart(&mut self, previous: &Recipe) {
        if self.state.charts.selected.is_none() {
            return;
        }
        let calibrated = self
            .state
            .camera_table(&self.file)
            .and_then(|t| t.kelvin(self.recipe.temperature));
        let reference = self
            .state
            .kelvin
            .or(self.state.as_shot.as_ref().map(|v| v.kelvin));
        self.state.charts.sync(
            previous,
            &mut self.recipe,
            reference,
            self.state.kelvin.is_some(),
            calibrated,
        );
    }
    pub(super) fn restore_pins(&mut self) {
        if !self.state.pins_loaded {
            self.state.pins_loaded = true;
            if let Ok(p) = desk::db().and_then(|db| desk::get::<Vec<[f32; 2]>>(&db, &key(self))) {
                self.roll.pins = p
                    .into_iter()
                    .filter(|p| p.iter().all(|v| (0.0..=1.0).contains(v)))
                    .take(9)
                    .collect();
            }
        }
    }
    pub(super) fn save_pins(&mut self) {
        if let Err(e) = desk::db().and_then(|db| desk::put(&db, &key(self), &self.roll.pins)) {
            self.status = e;
        }
    }
    pub(super) fn pin_panel(&mut self, ui: &mut Ui) {
        let mut remove = None;
        let Some(src) = self.original.as_ref() else {
            return;
        };
        if self.state.pin_cache.as_ref().is_none_or(|v| {
            v.recipe != self.recipe
                || v.pins != self.roll.pins
                || v.source.as_ptr() != std::sync::Arc::as_ptr(src)
        }) {
            let mut values = Vec::new();
            for &uv in &self.roll.pins {
                let r = Recipe::default().merge(
                    self.recipe.clone(),
                    [false, false, true, true, false, false],
                );
                let [w, h] = develop::dimensions(src, r.clone());
                let area = [
                    ((uv[0] * w as f32) as u32).min(w - 1),
                    ((uv[1] * h as f32) as u32).min(h - 1),
                    1,
                    1,
                ];
                let before = develop::render_part(src, r, u32::MAX, Some(area))[(0, 0)]
                    .0
                    .map(|v| (v >> 8) as u8);
                let after = develop::native_tile(src, self.recipe.clone(), area)[(0, 0)]
                    .0
                    .map(|v| (v >> 8) as u8);
                values.push((before, after));
            }
            self.state.pin_cache = Some(Box::new(Readings {
                recipe: self.recipe.clone(),
                source: std::sync::Arc::downgrade(src),
                pins: self.roll.pins.clone(),
                values,
            }));
        }
        if let Some(target) = self.named.target {
            ui.horizontal_wrapped(|ui| {
                ui.small(format!("Luminance target · {:.1}%", target * 100.));
                if ui.small_button("Forget").clicked() {
                    self.named.target = None;
                }
            });
        }
        let mut sample = None;
        if let Some(cache) = &self.state.pin_cache {
            for (i, &(before, after)) in cache.values.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.strong(format!("#{}", i + 1));
                    if ui.small_button("×").on_hover_text("Remove pin").clicked() {
                        remove = Some(i);
                    }
                    ui.small("Before → After");
                });
                ui.horizontal_wrapped(|ui|{
                    if ui.small_button("Set brightness target").on_hover_text("Use an even 11×11 midtone patch. Step to another frame and place a pin on the same surface.").clicked(){sample=Some((i,None));}
                    if let Some(target)=self.named.target && ui.small_button("Match exposure").on_hover_text("Change exposure by up to two stops. Check highlights. Undo with Ctrl+Z.").clicked(){sample=Some((i,Some(target)));}
                });
                let fmt = |[r, g, b]: [u8; 3]| format!("{r} {g} {b}");
                let fmtlab = |v| {
                    let [l, a, b] = lab(v);
                    format!("{l:.1} {a:.1} {b:.1}")
                };
                ui.small(format!("RGB   {} → {}", fmt(before), fmt(after)));
                ui.small(format!("Lab   {} → {}", fmtlab(before), fmtlab(after)))
                    .on_hover_text(
                        "D65 • Before uses the current camera decode with geometry and optics",
                    );
            }
        }
        if let Some((i, target)) = sample {
            let area = patch_area(src, &self.recipe, self.roll.pins[i]);
            let current = patch(&develop::native_tile(src, self.recipe.clone(), area), true);
            match current {
                Err(e) => self.status = e.into(),
                Ok(y) => {
                    if let Some(goal) = target {
                        match match_ev(src, &self.recipe, area, goal) {
                            Ok(ev) => {
                                self.status = format!(
                                    "Matched {:+.2} EV · check highlight clipping",
                                    ev - self.recipe.exposure
                                );
                                self.recipe.exposure = ev;
                                self.clipping[1] = true;
                            }
                            Err(e) => self.status = e.into(),
                        }
                    } else {
                        self.named.target = Some(y);
                        self.status = "Brightness target saved for this editing session".into();
                    }
                }
            }
        }
        if let Some(i) = remove {
            self.roll.pins.remove(i);
            self.save_pins();
        }
    }
    pub(super) fn calibrate(&mut self, ui: &mut Ui) {
        let matrix = self.state.charts.white(&self.file);
        let table = self.state.camera_table(&self.file);
        let r = &mut self.recipe;
        let measured = matrix.map_or_else(
            || self.state.as_shot.as_ref().map_or(5500., |v| v.kelvin),
            |m| m.anchor.0,
        );
        let mut anchor = self.state.kelvin.unwrap_or(measured);
        let effective = matrix
            .filter(|_| self.state.kelvin.is_none())
            .and_then(|m| m.profile.target(r.temperature, r.tint));
        let calibrated = table.and_then(|t| t.kelvin(r.temperature));
        let mut k = effective.map_or_else(
            || calibrated.unwrap_or_else(|| kelvin(anchor, r.temperature)),
            |v| v.0,
        );
        let mut cast = effective.map_or(0., |v| v.1);
        if effective.is_some() {
            ui.small("DNG matrix · estimated Kelvin and tint");
        } else if matrix.is_some() {
            ui.small("Relative scale · manual reference or outside the DNG matrix range");
        } else if calibrated.is_some() {
            ui.small("Camera WB table · Kelvin preserves manual tint");
        } else if table.is_some() {
            ui.small("Approximate reading · outside camera table");
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Kelvin ≈");
            let mut changed = ui
                .add(
                    egui::DragValue::new(&mut k)
                        .speed(10.)
                        .range(if effective.is_some() {
                            2500.0..=10000.0
                        } else {
                            2000.0..=25000.0
                        })
                        .suffix(" K"),
                )
                .changed();
            if effective.is_some() {
                ui.label("Tint ≈");
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut cast)
                            .speed(0.25)
                            .range(-80.0..=80.0),
                    )
                    .changed();
            }
            if changed {
                if let Some(matrix) = matrix.filter(|_| effective.is_some()) {
                    if let Some((a, b)) = matrix.profile.adjustment(k, cast) {
                        r.temperature = a;
                        r.tint = b;
                    } else {
                        self.status =
                            "DNG target outside the available gain range. Current balance kept."
                                .into();
                    }
                } else if let Some(table)=table {
                    if let Some((a,_))=table.adjustment(k){
                        r.temperature=a;
                    }else{
                        self.status="Outside camera table or gain range. Use a manual reference for the relative scale.".into();
                    }
                } else {
                    r.temperature = relative(anchor, k);
                }
            }
            if ui.button("Auto WB").clicked() {
                if let Some((t, g)) = self.original.as_deref().and_then(neutral) {
                    r.temperature = t;
                    r.tint = g;
                } else {
                    self.status = "No reliable neutral pixels. Use the picker.".into();
                }
            }
        });
        ui.collapsing("Calibrate white balance",|ui|{
            if let Some(matrix)=matrix {
                ui.small(format!("As shot ≈ {:.0} K / tint {:+.1} · DNG matrix",matrix.anchor.0,matrix.anchor.1));
                ui.small("The two sliders remain relative to As Shot. A manual reference switches back to the relative scale.");
            }else if let Some(reading)=&self.state.as_shot{
                ui.small(format!("As shot ≈ {:.0} K · {}",reading.kelvin,reading.method));
                if let Some((low,high))=reading.table.as_ref().and_then(Table::range){
                    ui.small(format!("Camera range {low:.0}–{high:.0} K. A manual reference enables the relative scale."));
                }
            }else{
                ui.small("No usable RAW white point. Assuming 5500 K.");
            }
            ui.small("Set the known as-shot temperature for this session. This recalibrates the scale without changing the current colour.");
            if ui.add(egui::DragValue::new(&mut anchor).speed(10.).range(2000.0..=25000.0).suffix(" K as shot")).changed(){self.state.kelvin=Some(anchor);}
            if self.state.kelvin.is_some() && ui.button("Restore detected reference").clicked(){
                self.state.kelvin=None;
                anchor=measured;
            }
        });
        let light = matrix
            .filter(|_| self.state.kelvin.is_none())
            .and_then(|m| m.profile.target(r.temperature, r.tint))
            .map_or_else(
                || {
                    self.state
                        .camera_table(&self.file)
                        .and_then(|t| t.kelvin(r.temperature))
                        .unwrap_or_else(|| kelvin(anchor, r.temperature))
                },
                |v| v.0,
            );
        self.state.charts.ui(ui, r, light);
    }
}
pub(super) fn relative(base: f32, k: f32) -> f32 {
    ((1e6 / base - 1e6 / k) * 0.36).clamp(-100., 100.)
}
fn kelvin(base: f32, t: f32) -> f32 {
    1e6 / (1e6 / base - t / 0.36).clamp(40., 500.)
}

type Matrix = [i16; 9];
#[derive(Serialize, Deserialize)]
struct Chart {
    name: String,
    lights: Vec<(u16, Matrix)>,
}
impl Chart {
    fn sample(&self, k: f32) -> Matrix {
        let [(a, m), (b, n)] = self.lights.as_slice() else {
            return self.lights.first().map_or([0; 9], |p| p.1);
        };
        let t = ((1. / k - 1. / *a as f32) / (1. / *b as f32 - 1. / *a as f32)).clamp(0., 1.);
        std::array::from_fn(|i| (m[i] as f32 * (1. - t) + n[i] as f32 * t).round() as i16)
    }
}
// Solve a ridge-regularized linear least squares fit to residuals around identity.
fn fit(points: &[[f32; 6]]) -> Result<Matrix, String> {
    if points.len() < 6 {
        return Err("Provide six or more patches per light.".into());
    }
    let mut a = [[0f32; 6]; 3];
    for p in points {
        for i in 0..3 {
            for j in 0..3 {
                a[i][j] += p[i] * p[j];
                a[i][j + 3] += p[i] * (p[j + 3] - p[j]);
            }
        }
    }
    for i in 0..3 {
        if a[i][i] < 0.001 {
            return Err("Use a chart with independent colour patches.".into());
        }
        a[i][i] += 0.01;
        let pivot = a[i][i];
        for v in &mut a[i] {
            *v /= pivot
        }
        let row = a[i];
        for (j, other) in a.iter_mut().enumerate() {
            if i != j {
                let k = other[i];
                for (v, w) in other.iter_mut().zip(row) {
                    *v -= k * w;
                }
            }
        }
    }
    let m = std::array::from_fn(|i| (a[i % 3][3 + i / 3] * 4096.).round() as i16);
    if m.iter().any(|v| !(-8192..=8192).contains(v)) {
        return Err("Unstable calibration. Check patch order and exposure.".into());
    }
    Ok(m)
}
fn parse(s: &str, name: String) -> Result<Chart, String> {
    let mut lights = std::collections::BTreeMap::new();
    for line in s
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
    {
        let mut it = line.split(',').map(str::trim);
        let k = it
            .next()
            .and_then(|v| v.parse::<u16>().ok())
            .filter(|v| (1500..=25000).contains(v))
            .ok_or("Expected Kelvin then six RGB values per row.")?;
        let mut row = [0.; 6];
        for x in &mut row {
            *x = linear(
                it.next()
                    .and_then(|v| v.parse().ok())
                    .filter(|v| (0.0..=255.0).contains(v))
                    .ok_or("RGB must be 0–255.")?,
            );
        }
        if it.next().is_some() {
            return Err("Expected seven columns.".into());
        }
        lights.entry(k).or_insert_with(Vec::new).push(row);
    }
    if !(1..=2).contains(&lights.len()) {
        return Err("Use one or two light temperatures.".into());
    }
    let mut chart = Chart {
        name,
        lights: Vec::new(),
    };
    for (k, v) in lights {
        chart.lights.push((k, fit(&v)?));
    }
    Ok(chart)
}
#[derive(Default)]
pub(super) struct Charts {
    list: Option<Vec<Chart>>,
    message: String,
    white: std::cell::OnceCell<Option<MatrixWhite>>,
    selected: Option<Selection>,
}
struct Selection {
    index: usize,
    matrix: Matrix,
    balance: (f32, f32),
    reference: Option<(Option<f32>, bool)>,
}
pub(super) struct MatrixWhite {
    pub profile: DngWhite,
    pub anchor: (f32, f32),
}
impl Charts {
    fn sync(
        &mut self,
        previous: &Recipe,
        r: &mut Recipe,
        reference: Option<f32>,
        manual: bool,
        calibrated: Option<f32>,
    ) {
        let Some(active) = &mut self.selected else {
            return;
        };
        let wb = (r.temperature, r.tint);
        // A restored history entry, pasted settings or another profile may
        // already contain a different correction. Respect that exact matrix.
        if r.calibration != active.matrix
            || (wb != active.balance && (previous.temperature, previous.tint) != active.balance)
        {
            self.selected = None;
            return;
        }
        if wb == active.balance && active.reference == Some((reference, manual)) {
            return;
        }
        let Some(chart) = self.list.as_ref().and_then(|list| list.get(active.index)) else {
            self.selected = None;
            return;
        };
        let matrix = self.white.get().and_then(Option::as_ref);
        let light = matrix
            .filter(|_| !manual)
            .and_then(|m| m.profile.target(r.temperature, r.tint))
            .map_or_else(
                || {
                    kelvin(
                        if manual {
                            reference.unwrap_or(5500.)
                        } else {
                            matrix.map_or(reference.unwrap_or(5500.), |m| m.anchor.0)
                        },
                        r.temperature,
                    )
                },
                |v| v.0,
            );
        active.balance = wb;
        active.reference = Some((reference, manual));
        active.matrix = chart.sample(calibrated.unwrap_or(light));
        r.calibration = active.matrix;
    }
    pub(super) fn white(&self, path: &std::path::Path) -> Option<&MatrixWhite> {
        self.white
            .get_or_init(|| {
                let profile = DngWhite::read(path)?;
                let anchor = profile.target(0., 0.)?;
                Some(MatrixWhite { profile, anchor })
            })
            .as_ref()
    }
    fn ui(&mut self, ui: &mut Ui, r: &mut Recipe, k: f32) {
        const KEY: &str = "chart_profiles1";
        ui.collapsing("Camera calibration",|ui|{
 let list=self.list.get_or_insert_with(||desk::db().and_then(|db|desk::get(&db,KEY)).unwrap_or_default());
 ui.small("CSV rows • Kelvin, measured R,G,B, target R,G,B. Use sRGB values from the same camera at one or two temperatures.");
 let mut changed=false;
 if list.len()<64 && ui.button("Import chart CSV…").clicked() && let Some(path)=rfd::FileDialog::new().add_filter("Chart",&["csv"]).pick_file(){
 let name=path.file_stem().unwrap_or_default().to_string_lossy().to_string();
 use std::io::Read;
 let mut s=String::new();
 match std::fs::File::open(path).and_then(|f|f.take(262145).read_to_string(&mut s)).map_err(|e|e.to_string()).and_then(|_|if s.len()>262144{Err("Chart exceeds 256 KiB.".into())}else{parse(&s,name)}){
 Ok(c)=>{list.push(c);changed=true;}
 Err(e)=>self.message=e
 }
 }
 if ui.selectable_label(self.selected.is_none() && r.calibration==[0;9],"No chart correction").clicked(){r.calibration=[0;9];self.selected=None;}
 if self.selected.is_some(){ui.small("Linked to white balance for this session.");}
 else if r.calibration!=[0;9]{ui.small("Fixed correction. Select a chart to link it to white balance.");}
 let mut remove=None;
 for (i,c) in list.iter().enumerate(){
 let m=c.sample(k);
 ui.horizontal_wrapped(|ui|{
 if ui.selectable_label(self.selected.as_ref().is_some_and(|s|s.index==i),format!("{} · {:.0} K",c.name,k)).on_hover_text("Adjust the correction with white balance until this photo closes.").clicked(){
     r.calibration=m;
     self.selected=Some(Selection{index:i,matrix:m,balance:(r.temperature,r.tint),reference:None});
 }
 if ui.small_button("Remove").clicked(){remove=Some(i)}
 });
 }
 if let Some(i)=remove{
    list.remove(i);
    if let Some(active)=&mut self.selected{
        if active.index==i{self.selected=None;}else if active.index>i{active.index-=1;}
    }
    changed=true;
 }
 if changed {self.message=desk::db().and_then(|db|desk::put(&db,KEY,list)).err().unwrap_or_default();}
 ui.small(&self.message);
 });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chart_follows_balance_but_respects_restored_recipe() {
        let chart = Chart {
            name: "test".into(),
            lights: vec![(3000, [10; 9]), (6500, [100; 9])],
        };
        let original = Recipe {
            calibration: chart.sample(3000.),
            ..Default::default()
        };
        let mut charts = Charts {
            list: Some(vec![chart]),
            selected: Some(Selection {
                index: 0,
                matrix: original.calibration,
                balance: (0., 0.),
                reference: None,
            }),
            ..Default::default()
        };
        let mut changed = Recipe {
            temperature: relative(3000., 6500.),
            ..original.clone()
        };
        charts.sync(&original, &mut changed, Some(3000.), true, None);
        assert_eq!(changed.calibration, [100; 9]);
        let mut state = State::default();
        state.record(original.clone(), false);
        state.step(&mut changed, false);
        charts.sync(&original, &mut changed, Some(6500.), true, None);
        assert_eq!(changed, original);
        assert!(charts.selected.is_none());
        state.step(&mut changed, true);
        assert_eq!(changed.calibration, [100; 9]);
    }
    #[test]
    fn matrix_preserves_custom_balance_on_reopen() {
        let state = Charts::default();
        let path = std::path::Path::new("samples/Pentax K-7.DNG");
        let m = state.white(path).unwrap();
        assert!(std::ptr::eq(m, state.white(path).unwrap()));
        assert!((m.anchor.0 - 2988.).abs() < 5. && (m.anchor.1 - 30.6).abs() < 0.5);
        let (temp, tint) = m.profile.adjustment(3200., 40.).unwrap();
        let new = Charts::default();
        let (k, t) = new.white(path).unwrap().profile.target(temp, tint).unwrap();
        assert!((k - 3200.).abs() < 3. && (t - 40.).abs() < 0.2);
        assert!(
            Charts::default()
                .white(std::path::Path::new("sample.jpg"))
                .is_none()
        );
    }
    #[test]
    fn neutral_and_lab() {
        let [l, a, b] = lab([255; 3]);
        assert!((l - 100.).abs() < 0.01 && a.abs() < 0.01 && b.abs() < 0.01);
        let s = Linear::from_pixel(32, 32, image::Rgb([6000, 8000, 10000]));
        let (t, _) = neutral(&s).unwrap();
        assert!(t > 0.);
        for k in [3000., 5500., 8000.] {
            assert!((kelvin(5500., relative(5500., k)) - k).abs() < 1.);
        }
    }
    #[test]
    fn chart_two_lights() {
        let mut s = String::new();
        for k in [3000, 6500] {
            for p in [
                "200,0,0",
                "0,200,0",
                "0,0,200",
                "80,60,30",
                "90,90,90",
                "150,70,100",
            ] {
                s += &format!("{k},{p},{p}\n")
            }
        }
        let mut c = parse(&s, "Test".into()).unwrap();
        assert_eq!(c.sample(5000.), [0; 9]);
        c.lights[1].1[0] = 100;
        assert!((1..100).contains(&c.sample(4500.)[0]));
        assert!(parse("Bad", String::new()).is_err());
    }
}
