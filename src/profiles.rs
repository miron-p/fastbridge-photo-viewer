//! Camera-specific starting points and local Lensfun calibration lookup.
//! Project Lensfun calibration into the manual correction controls.
use crate::{desk, develop::Recipe, egui};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
};
const KEY: &str = "camera_defaults09";
const LENS_KEY: &str = "lensfun_auto1";
mod lensfun;
#[derive(Default)]
struct Camera {
    model: String,
    lens: String,
    maker: String,
    crop: f32,
    serial: String,
    iso: u32,
    focal: f32,
    aperture: f32,
}
fn camera(file: &Path) -> Option<Camera> {
    let exif = camera_exif(file);
    if exif
        .as_ref()
        .is_some_and(|c| !c.lens.is_empty() && !c.model.is_empty() && c.focal > 0.)
    {
        return exif;
    }
    let Some(header) = crate::decode::lens_header(file) else {
        return exif;
    };
    let mut c = exif.unwrap_or_default();
    if c.model.is_empty() {
        c.model = header.model;
    }
    if c.lens.is_empty() {
        c.lens = header.lens;
    }
    if c.maker.is_empty() {
        c.maker = header.maker;
    }
    if c.serial.is_empty() {
        c.serial = header.serial;
    }
    if c.iso == 0 {
        c.iso = header.iso;
    }
    if c.focal <= 0. {
        c.focal = header.focal;
    }
    if c.aperture <= 0. {
        c.aperture = header.aperture;
    }
    if c.crop <= 0. && (0.25..=10.).contains(&header.crop) {
        c.crop = header.crop;
    }
    Some(c)
}
fn camera_exif(file: &Path) -> Option<Camera> {
    let mut data = Vec::new();
    File::open(file)
        .ok()?
        .take(2 * 1024 * 1024)
        .read_to_end(&mut data)
        .ok()?;
    let info = exif::Reader::new()
        .read_from_container(&mut Cursor::new(data))
        .ok()?;
    use exif::{In, Tag};
    let get = |t| info.get_field(t, In::PRIMARY);
    let text = |t| {
        get(t)
            .map(|f| {
                if let exif::Value::Ascii(parts) = &f.value {
                    return parts
                        .iter()
                        .filter_map(|s| std::str::from_utf8(s).ok())
                        .map(str::trim)
                        .find(|s| !s.is_empty())
                        .unwrap_or_default()
                        .chars()
                        .take(160)
                        .collect();
                }
                f.display_value()
                    .to_string()
                    .trim_matches('"')
                    .trim()
                    .chars()
                    .take(160)
                    .collect()
            })
            .unwrap_or_default()
    };
    let focal = if let Some(exif::Value::Rational(r)) = get(Tag::FocalLength).map(|f| &f.value) {
        r.first().map_or(0., |v| v.to_f64() as f32)
    } else {
        0.
    };
    Some(Camera {
        model: text(Tag::Model),
        lens: text(Tag::LensModel),
        maker: text(Tag::LensMake),
        crop: get(Tag::FocalLengthIn35mmFilm)
            .and_then(|v| v.value.get_uint(0))
            .map(|v| v as f32 / focal)
            .filter(|v| (0.25..=10.).contains(v))
            .unwrap_or_default(),
        serial: text(Tag::BodySerialNumber),
        iso: get(Tag::PhotographicSensitivity)
            .and_then(|f| f.value.get_uint(0))
            .unwrap_or_default(),
        focal,
        aperture: if let Some(exif::Value::Rational(r)) = get(Tag::FNumber).map(|f| &f.value) {
            r.first().map_or(0., |v| v.to_f64() as f32)
        } else {
            0.
        },
    })
}
#[derive(Clone, Serialize, Deserialize)]
struct Rule {
    #[serde(default)]
    anchor: bool,
    model: String,
    serial: String,
    low: u32,
    high: u32,
    recipe: Recipe,
}
impl Rule {
    fn matches(&self, c: &Camera) -> bool {
        !c.model.is_empty()
            && self.model.eq_ignore_ascii_case(&c.model)
            && (self.serial.is_empty() || self.serial == c.serial)
            && (self.low..=self.high).contains(&c.iso)
    }
    fn summary(&self) -> String {
        format!(
            "{} · {} · ISO {}–{}",
            if self.anchor {
                format!("Detail anchor • {}", self.model)
            } else {
                self.model.clone()
            },
            if self.serial.is_empty() {
                "any body"
            } else {
                "specific body"
            },
            self.low,
            self.high
        )
    }
}
fn interpolate(rules: &[Rule], cam: &Camera, out: &mut Recipe) -> Option<(u32, u32)> {
    if cam.iso == 0 || cam.model.is_empty() {
        return None;
    }
    for serial in [cam.serial.as_str(), ""] {
        let mut points: Vec<_> = rules
            .iter()
            .filter(|r| {
                r.anchor
                    && r.low > 0
                    && r.serial == serial
                    && r.model.eq_ignore_ascii_case(&cam.model)
            })
            .collect();
        points.sort_by_key(|r| r.low);
        points.dedup_by_key(|r| r.low);
        if points.len() < 2 {
            continue;
        }
        let i = points
            .partition_point(|r| r.low < cam.iso)
            .clamp(1, points.len() - 1);
        let (a, b) = (points[i - 1], points[i]);
        let t = ((cam.iso as f64 / a.low as f64).log2() / (b.low as f64 / a.low as f64).log2())
            .clamp(0., 1.) as f32;
        let (x, y) = (
            a.recipe.clone().validate().ok()?,
            b.recipe.clone().validate().ok()?,
        );
        let mix = |u: f32, v: f32| u + (v - u) * t;
        out.luminance = mix(x.luminance, y.luminance);
        out.chroma = mix(x.chroma, y.chroma);
        out.sharpening = mix(x.sharpening, y.sharpening);
        out.masking = mix(x.masking, y.masking);
        return Some((a.low, b.low));
    }
    None
}
#[test]
fn smooth_iso_anchors() {
    let points = [100, 1600].map(|iso| Rule {
        anchor: true,
        model: "test".into(),
        serial: String::new(),
        low: iso,
        high: iso,
        recipe: Recipe {
            chroma: if iso == 100 { 0. } else { 40. },
            ..Default::default()
        },
    });
    let mut c = Camera {
        model: "Test".into(),
        iso: 400,
        ..Default::default()
    };
    let mut r = Recipe {
        exposure: 1.,
        ..Default::default()
    };
    assert_eq!(interpolate(&points, &c, &mut r), Some((100, 1600)));
    assert_eq!(r.chroma, 20.);
    assert_eq!(r.exposure, 1.);
    c.iso = 6400;
    interpolate(&points, &c, &mut r);
    assert_eq!(r.chroma, 40.);
    c.iso = 0;
    assert!(interpolate(&points, &c, &mut r).is_none());
}
#[cfg(test)]
pub(crate) fn test_camera_model(file: &Path) -> Option<String> { camera(file).map(|c| c.model) }
pub(crate) fn checked_initial(db: &rusqlite::Connection, file: &Path) -> Result<Option<Recipe>, String> {
    let rules = desk::get::<Vec<Rule>>(db, KEY)?;
    let path = desk::get::<Option<std::path::PathBuf>>(db, LENS_KEY)?;
    if rules.is_empty() && path.is_none() { return Ok(None); }
    let cam = match camera(file) {
        Some(cam) => cam,
        None if !crate::decode::raw(file) => {
            let mut probe = File::open(file).map_err(|e| format!("Cannot read photo: {e}"))?;
            let mut byte = [0];
            probe.read_exact(&mut byte).map_err(|e| format!("Cannot read photo: {e}"))?;
            return Ok(None);
        }
        None => return Err("Cannot read camera metadata for configured defaults".into()),
    };
    if crate::decode::raw(file) && cam.model.is_empty() {
        return Err("Cannot identify camera for configured defaults".into());
    }
    for rule in rules.iter().filter(|r| r.model.eq_ignore_ascii_case(&cam.model) && (r.serial.is_empty() || r.serial == cam.serial)) {
        if rule.low > rule.high || (rule.anchor && (rule.low == 0 || rule.low != rule.high)) {
            return Err("Invalid ISO range in camera defaults".into());
        }
    }
    let mut recipe = match rules.iter().rev().find(|r| !r.anchor && r.matches(&cam)) {
        Some(rule) => rule.recipe.clone().validate()?,
        None => Recipe::default(),
    };
    for rule in rules.iter().filter(|r| r.anchor && r.model.eq_ignore_ascii_case(&cam.model) && (r.serial.is_empty() || r.serial == cam.serial)) {
        rule.recipe.clone().validate()?;
    }
    interpolate(&rules, &cam, &mut recipe);
    if let Some(path) = path {
        let index = lensfun::cached(&path, false).map_err(|e| format!("Cannot read configured lens database: {e}"))?;
        if let Some(hit) = index.matched(&cam) {
            let controls = desk::get::<lensfun::Options>(db, lensfun::PREFS)?;
            hit.apply(&cam, &mut recipe, controls);
        }
    }
    Ok(Some(recipe))
}
pub fn initial(db: &rusqlite::Connection, file: &Path) -> Option<Recipe> {
    let rules = desk::get::<Vec<Rule>>(db, KEY).ok()?;
    let path = desk::get::<Option<std::path::PathBuf>>(db, LENS_KEY)
        .ok()
        .flatten();
    if rules.is_empty() && path.is_none() {
        return None;
    }
    let cam = camera(file)?;
    let mut recipe = rules
        .iter()
        .rev()
        .find(|r| !r.anchor && r.matches(&cam))
        .and_then(|rule| rule.recipe.clone().validate().ok())
        .unwrap_or_default();
    interpolate(&rules, &cam, &mut recipe);
    if let Some(path) = path
        && let Ok(index) = lensfun::cached(&path, false)
        && let Some(hit) = index.matched(&cam)
    {
        let controls = desk::get::<lensfun::Options>(db, lensfun::PREFS).unwrap_or_default();
        hit.apply(&cam, &mut recipe, controls);
    }
    Some(recipe)
}
#[derive(Debug)]
struct Profile {
    model: String,
    identity: std::sync::Arc<lensfun::Identity>,
    projection: String,
    focal: f32,
    value: f32,
    tca: Option<[f32; 2]>,
    shading: std::sync::Arc<Vec<(f32, f32, f32)>>,
}
impl Profile {
    fn apply(&self, c: &Camera, r: &mut Recipe, controls: lensfun::Options) {
        if controls.distortion {
            r.distortion = self.value;
        }
        if controls.chromatic
            && let Some([red, blue]) = self.tca
        {
            r.ca_red = red;
            r.ca_blue = blue;
        }
        let score = |(f, a, _): &(f32, f32, f32)| {
            ((f / self.focal).log2()).abs() * 3.
                + if c.aperture > 0. {
                    (a / c.aperture).log2().abs()
                } else {
                    0.
                }
        };
        if controls.vignette
            && let Some((_, _, gain)) = self
                .shading
                .iter()
                .min_by(|a, b| score(a).total_cmp(&score(b)))
        {
            r.vignette = *gain;
        }
    }
}
fn profiles(xml: &str, index: &mut lensfun::Index) -> Result<Vec<Profile>, String> {
    // Some releases declare the schema. Never read a DTD or expand entities.
    let xml = xml.replace(
        r#"<!DOCTYPE lensdatabase SYSTEM "lensfun-database.dtd">"#,
        "",
    );
    let doc = roxmltree::Document::parse_with_options(
        &xml,
        roxmltree::ParsingOptions {
            nodes_limit: 120000,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    if !doc.root_element().has_tag_name("lensdatabase") {
        return Err("Not a Lensfun database".into());
    }
    let mut list = Vec::new();
    for lens in doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("lens"))
    {
        let Some(name) = lens
            .children()
            .find(|n| n.has_tag_name("model") && n.attribute("lang").is_none())
            .and_then(|n| n.text())
        else {
            continue;
        };
        if name.len() > 240 || name.trim().is_empty() {
            continue;
        }
        if lens
            .children()
            .any(|n| n.has_tag_name("type") && n.text() != Some("rectilinear"))
        {
            continue;
        }
        let identity = std::sync::Arc::new(lensfun::Identity::read(lens, name));
        let mut tca = Vec::new();
        let mut shading = Vec::new();
        for node in lens
            .descendants()
            .filter(|n| n.has_tag_name("tca") || n.has_tag_name("vignetting"))
        {
            let num = |key: &str| {
                node.attribute(key)
                    .and_then(|v| v.parse::<f32>().ok())
                    .filter(|v| v.is_finite())
            };
            let Some(f) = num("focal").filter(|v| *v > 0.) else {
                continue;
            };
            match node.attribute("model") {
                Some("linear") if node.has_tag_name("tca") => {
                    if let Some((r, b)) = num("kr").zip(num("kb")) {
                        tca.push((f, [r, b].map(|v| ((v - 1.) / 0.00003).clamp(-100., 100.))));
                    }
                }
                Some("poly3") if node.has_tag_name("tca") => {
                    if let Some((r, b)) = num("vr").zip(num("vb")) {
                        let scale = [
                            r + num("cr").unwrap_or(0.) + num("br").unwrap_or(0.),
                            b + num("cb").unwrap_or(0.) + num("bb").unwrap_or(0.),
                        ];
                        tca.push((f, scale.map(|v| ((v - 1.) / 0.00003).clamp(-100., 100.))));
                    }
                }
                Some("pa") if node.has_tag_name("vignetting") => {
                    if let (Some(a), Some(x), Some(y), Some(z)) =
                        (num("aperture"), num("k1"), num("k2"), num("k3"))
                    {
                        let edge = 1. + x + y + z;
                        if a > 0. && (0.05..=2.).contains(&edge) {
                            shading.push((f, a, (-50. * edge.log2()).clamp(-100., 100.)));
                        }
                    }
                }
                _ => {}
            }
        }
        tca.sort_by(|a, b| a.0.total_cmp(&b.0));
        let shading = std::sync::Arc::new(shading);
        for node in lens.descendants().filter(|n| n.has_tag_name("distortion")) {
            let num = |key: &str| {
                node.attribute(key)
                    .and_then(|v| v.parse::<f32>().ok())
                    .filter(|v| v.is_finite())
            };
            let Some(focal) = num("focal").filter(|v| *v > 0.) else {
                continue;
            };
            // Relative edge versus centre scale, normalized at unit radius.
            let k = match node.attribute("model") {
                Some("poly3") => num("k1"),
                Some("poly5") => num("k1").zip(num("k2")).map(|(a, b)| a + b),
                Some("ptlens") => num("a")
                    .zip(num("b"))
                    .zip(num("c"))
                    .map(|((a, b), c)| a + b + c),
                _ => None,
            };
            let Some(k) = k.filter(|v| v.abs() < 0.5) else {
                continue;
            };
            let mid = tca.partition_point(|(f, _)| *f < focal);
            let ca = tca[mid.saturating_sub(1)..(mid + 1).min(tca.len())]
                .iter()
                .min_by(|a, b| (a.0 - focal).abs().total_cmp(&(b.0 - focal).abs()))
                .map(|t| t.1);
            list.push(Profile {
                model: name.trim().to_owned(),
                identity: identity.clone(),
                projection: node.attribute("model").unwrap_or_default().into(),
                tca: ca,
                shading: shading.clone(),
                focal,
                value: (-500. * k
                    / if node.attribute("model") == Some("poly5") {
                        1.
                    } else {
                        1. - k
                    })
                .clamp(-100., 100.),
            });
            if list.len() > 8192 {
                return Err("More than 8,192 calibrations in one XML".into());
            }
        }
    }
    index.bodies(&doc);
    Ok(list)
}
fn load(path: &Path, index: &mut lensfun::Index) -> Result<Vec<Profile>, String> {
    let mut xml = String::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(4_194_305)
        .read_to_string(&mut xml)
        .map_err(|e| e.to_string())?;
    if xml.len() > 4_194_304 {
        return Err("Select a Lensfun XML file up to 4 MiB.".into());
    }
    profiles(&xml, index)
}
#[derive(Default)]
pub struct Panel {
    camera: Option<Camera>,
    rules: Vec<Rule>,
    specific: bool,
    low: u32,
    high: u32,
    notice: String,
    lenses: lensfun::Browser,
    scroll_pending: bool,
}
impl Panel {
    pub fn ui(&mut self, ui: &mut egui::Ui, file: &Path, r: &mut Recipe, jump: bool) {
        let pending = jump || self.scroll_pending;
        let open = profile_header(ui, pending, |ui| {
            self.contents(ui, file, r)
        });
        self.scroll_pending = pending && !open;
    }
    fn contents(&mut self, ui: &mut egui::Ui, file: &Path, r: &mut Recipe) {
        if self.camera.is_none() {
            self.camera = Some(camera(file).unwrap_or_default());
            self.high = 204800;
            match desk::db().and_then(|db| desk::get(&db, KEY)) {
                Ok(list) => self.rules = list,
                Err(e) => {
                    self.notice = e;
                    self.camera = None;
                    ui.label(&self.notice);
                    return;
                }
            }
        }
        let c = self.camera.as_ref().unwrap();
        if c.model.is_empty() {
            ui.small(
                "No camera model found in the EXIF header. Manual profile selection is available.",
            );
        } else {
            ui.strong(&c.model);
            ui.small(format!("{}    {:.1} mm    ISO {}", c.lens, c.focal, c.iso));
            ui.small("Start new edits with current Light, Color and Detail. Last matching rule wins. No saved edit is overwritten.");
            ui.add_enabled_ui(!c.serial.is_empty(), |ui| {
                ui.checkbox(&mut self.specific, "Match this body serial only");
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("ISO");
                ui.add(egui::DragValue::new(&mut self.low).range(0..=4_000_000));
                ui.label("to");
                ui.add(egui::DragValue::new(&mut self.high).range(0..=4_000_000));
            });
            let mut next = None;
            if ui
                .add_enabled(
                    self.low <= self.high && self.rules.len() < 64,
                    egui::Button::new("Save camera default"),
                )
                .clicked()
            {
                let mut list = self.rules.clone();
                list.push(Rule {
                    anchor: false,
                    model: c.model.clone(),
                    serial: if self.specific {
                        c.serial.clone()
                    } else {
                        String::new()
                    },
                    low: self.low,
                    high: self.high,
                    recipe: Recipe::default()
                        .merge(r.clone(), [true, true, false, false, true, false]),
                });
                next = Some(list);
            }
            ui.collapsing("Smooth ISO detail defaults",|ui|{
ui.small("Save at least two ISO anchors per camera. These override only sharpening, masking and noise reduction on new edits. Body-specific pairs take priority.");
if c.iso==0 {ui.label("No ISO recorded for this file.");return;}
let serial=if self.specific {c.serial.clone()}else{String::new()};
let mut preview=r.clone();
if let Some((lo,hi))=interpolate(&self.rules,c,&mut preview) {
ui.label(format!("ISO {} • anchors {} and {}",c.iso,lo,hi));
if ui.button("Preview interpolated detail").clicked(){*r=preview;}
}
if ui.button(format!("Set detail anchor at ISO {}",c.iso)).clicked(){
let mut list=self.rules.clone();
list.retain(|rule|!(rule.anchor && rule.low==c.iso && rule.serial==serial && rule.model.eq_ignore_ascii_case(&c.model)));
if list.len()<64{
list.push(Rule{anchor:true,model:c.model.clone(),serial,low:c.iso,high:c.iso,recipe:Recipe::default().merge(r.clone(),[false,false,false,false,true,false])});next=Some(list)
}else{self.notice="Camera rule limit reached".into()}
}
});
            for (i, rule) in self.rules.iter().enumerate().rev() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(rule.summary());
                    if ui
                        .add_enabled(
                            !rule.anchor && rule.matches(c),
                            egui::Button::new("Preview"),
                        )
                        .clicked()
                        && let Ok(value) = rule.recipe.clone().validate()
                    {
                        *r =
                            std::mem::take(r).merge(value, [true, true, false, false, true, false]);
                    }
                    if ui.button("Delete rule").clicked() {
                        let mut list = self.rules.clone();
                        list.remove(i);
                        next = Some(list);
                    }
                });
            }
            if let Some(list) = next {
                match desk::db().and_then(|db| desk::put(&db, KEY, &list)) {
                    Ok(()) => {
                        self.rules = list;
                        self.notice = "Camera defaults updated.".into();
                    }
                    Err(e) => self.notice = e,
                }
            }
        }
        ui.separator();
        self.lenses.ui(ui, c, r);
        if !self.notice.is_empty() {
            ui.label(&self.notice);
        }
    }
}
fn profile_header(ui: &mut egui::Ui, jump: bool, body: impl FnOnce(&mut egui::Ui)) -> bool {
    let response = egui::CollapsingHeader::new("Camera defaults and lens profiles")
        .open(jump.then_some(true)).show(ui, body);
    if jump { response.header_response.scroll_to_me(Some(egui::Align::Min)); }
    response.fully_open()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_link_opens_existing_section_and_keeps_it_open() {
        let ctx = egui::Context::default();
        ctx.style_mut(|s| s.animation_time = 0.);
        let mut visible = Vec::new();
        for jump in [false, true, false] {
            let mut shown = false;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    profile_header(ui, jump, |ui| { shown = true; ui.label("Lens controls"); });
                });
            });
            visible.push(shown);
        }
        assert_eq!(visible, [false, true, true]);
    }
    #[test]
    fn animated_profile_jump_scrolls_body_into_short_view() {
        use egui::{Event, Modifiers, PointerButton, Pos2, Rect, vec2};
        let ctx = egui::Context::default();
        let mut at = Pos2::ZERO;
        let mut pending = false;
        let mut body_visible = false;
        let mut clicked = false;
        for frame in 0..24 {
            let mut events = vec![Event::PointerMoved(at)];
            if frame == 1 || frame == 2 {
                events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: frame == 1, modifiers: Modifiers::default() });
            }
            let _ = ctx.run(egui::RawInput { events, time: Some(frame as f64 * 0.05), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 200.))), ..Default::default() }, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::ScrollArea::vertical().max_height(160.).animated(false).show(ui, |ui| {
                        let button = ui.button("Profile link");
                        if frame == 0 { at = button.rect.center(); }
                        clicked |= button.clicked();
                        pending |= button.clicked();
                        ui.add_space(700.);
                        let open = profile_header(ui, pending, |ui| {
                            let body = ui.label("Lens controls");
                            body_visible = ui.clip_rect().intersects(body.rect);
                            ui.add_space(300.);
                        });
                        pending &= !open;
                    });
                });
            });
        }
        assert!(clicked);
        assert!(body_visible);
        assert!(!pending);
    }
    #[test]
    fn combined_lensfun() {
        let list=profiles(r#"<lensdatabase><lens><model>My lens</model><calibration><distortion model="poly5" focal="40" k1="-0.02" k2="0.01"/><tca model="linear" focal="40" kr="1.001" kb="0.999"/><vignetting model="pa" focal="40" aperture="2" k1="-0.5" k2="0" k3="0"/></calibration></lens></lensdatabase>"#, &mut lensfun::Index::default()).unwrap();
        let c = Camera {
            lens: "MY LENS".into(),
            focal: 41.,
            aperture: 2.,
            ..Default::default()
        };
        let mut r = Recipe::default();
        list[0].apply(&c, &mut r, Default::default());
        assert!(r.ca_red > 30. && r.ca_blue < -30. && r.vignette == 50. && r.distortion == 5.);
    }
    #[test]
    fn profiles_and_camera_rules() {
        let list=profiles(r#"<lensdatabase><lens><model>Example</model><calibration><distortion model="poly3" focal="40" k1="-0.02"/></calibration></lens></lensdatabase>"#, &mut lensfun::Index::default()).unwrap();
        assert!((list[0].value - 9.804).abs() < 0.01);
        let r = Rule {
            model: "Mine".into(),
            serial: "AB".into(),
            anchor: false,
            low: 400,
            high: 800,
            recipe: Recipe::default(),
        };
        let mut c = Camera {
            model: "MINE".into(),
            serial: "AB".into(),
            iso: 600,
            ..Default::default()
        };
        assert!(r.matches(&c));
        c.iso = 1600;
        assert!(!r.matches(&c));
        c.iso = 600;
        c.serial.clear();
        assert!(!r.matches(&c));
    }
}
