//! Bounded background exports. Never modify originals or XMP.
use super::*;
mod background;
#[path = "export_sources.rs"]
mod export_sources;
#[cfg(test)]
mod pipeline_trial;
#[path = "sheet.rs"]
mod sheet;
#[path = "watermark.rs"]
mod watermark;
pub(crate) fn gallery_mark(text: &str, w: u32, h: u32) -> Result<image::RgbaImage> {
    watermark::lettering(text, w, h, false)
}
pub(crate) mod stage;
mod studio;
pub(crate) mod views;
#[path = "workflows.rs"]
mod workflows;
pub(crate) fn delivery_sheet(
    prefs: &Defaults,
    path: &Path,
    files: &[PathBuf],
    cancel: &speed::Cancel,
    progress: impl FnMut(usize) -> Result<()>,
) -> Result<()> {
    prefs
        .sheet
        .make_with_progress(path, files, None, cancel, progress)
}
pub(crate) fn delivery_sheet_with_edits(
    prefs: &Defaults,
    path: &Path,
    files: &[PathBuf],
    cancel: &speed::Cancel,
    edits: impl FnMut(usize) -> Result<Recipe>,
    progress: impl FnMut(usize) -> Result<()>,
) -> Result<()> {
    prefs
        .sheet
        .make_with_edits(path, files, edits, cancel, progress, || Ok(()))
}
use crate::develop::{Linear, Recipe};
use image::ImageEncoder;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufWriter, Write},
    time::Duration,
};

type Result<T> = std::result::Result<T, String>;
fn err(e: impl ToString) -> String {
    e.to_string()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Format {
    #[default]
    Jpeg,
    Webp,
    Png,
    Tiff,
}
impl Format {
    fn title(self) -> &'static str {
        match self {
            Self::Jpeg => "JPEG",
            Self::Webp => "WebP",
            Self::Png => "PNG",
            Self::Tiff => "TIFF",
        }
    }
    fn depth(self) -> &'static str {
        if self == Self::Tiff {
            "16 Bits/Channel"
        } else {
            "8 Bits/Channel"
        }
    }
    fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Png => "png",
            Self::Tiff => "tif",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Defaults {
    sheet: sheet::Sheet,
    watermark: watermark::Watermark,
    copyright: bool,
    override_credits: [String; 2],
    space: colour::Space,
    sharpen: Sharpen,
    ppi: u16,
    keep: Keep,
    fields: [bool; 3],
    format: Format,
    quality: u8,
    auto_white: bool,
    resize: bool,
    edge: u32,
    prefix: String,
    suffix: String,
    numbering: Numbering,
    start: u32,
    uppercase: bool,
    strength: Strength,
}
impl Default for Defaults {
    fn default() -> Self {
        Self {
            sheet: Default::default(),
            watermark: Default::default(),
            copyright: true,
            override_credits: Default::default(),
            space: Default::default(),
            sharpen: Default::default(),
            ppi: 300,
            keep: Default::default(),
            fields: [true; 3],
            format: Format::Jpeg,
            quality: 90,
            auto_white: false,
            resize: false,
            edge: 2048,
            prefix: String::new(),
            suffix: "-edited".into(),
            numbering: Numbering::Document,
            start: 1,
            uppercase: false,
            strength: Strength::Standard,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
enum Numbering {
    Document,
    Append,
    Serial,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
enum Strength {
    Low,
    Standard,
    High,
}

fn choice<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: &str,
    value: &mut T,
    choices: &[(T, &str)],
    width: f32,
) {
    let title = choices
        .iter()
        .find(|(v, _)| v == value)
        .map_or("", |(_, label)| *label);
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(title)
        .show_ui(ui, |ui| {
            for &(v, label) in choices {
                ui.selectable_value(value, v, label);
            }
        });
}

fn section(ui: &mut egui::Ui, title: &str, content: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(4.);
    egui::Frame::new()
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .inner_margin(egui::Margin::symmetric(12, 9))
        .corner_radius(3.)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.strong(title);
            ui.add_space(2.);
            content(ui);
        });
}
impl Defaults {
    pub fn summary(&self) -> String {
        let mut summary = format!(
            "{} · {} · {}",
            self.format.title(),
            self.space.name(),
            self.format.depth()
        );
        if self.resize {
            summary.push_str(&format!(" · {} px long edge", self.long_edge()));
        }
        if matches!(self.format, Format::Tiff | Format::Jpeg) {
            summary.push_str(&format!(" · {} ppi", self.ppi));
        }
        summary
    }
    /// Describe the next export, using the same crop and resize rounding as render_part.
    pub(crate) fn develop_summary(&self, source: [u32; 2], recipe: &Recipe) -> String {
        let mut text = format!("{} · {}", self.space.name(), if self.format == Format::Tiff { "16 bit" } else { "8 bit" });
        if source[0] > 0 && source[1] > 0 {
            let (w, h) = if recipe.turns % 2 == 1 {
                (source[1] as f32, source[0] as f32)
            } else {
                (source[0] as f32, source[1] as f32)
            };
            let [l, t, right, bottom] = recipe.crop;
            let (w, h) = (w * (1. - l - right), h * (1. - t - bottom));
            let scale = (self.long_edge() as f32 / w.max(h)).min(1.);
            let w = (w * scale).round().max(1.) as u32;
            let h = (h * scale).round().max(1.) as u32;
            text.push_str(&format!(" · {w} × {h} ({:.1} MP)", f64::from(w) * f64::from(h) / 1_000_000.));
        } else {
            text.push_str(" · dimensions unavailable");
        }
        if matches!(self.format, Format::Tiff | Format::Jpeg) {
            text.push_str(&format!(" · {} ppi", self.ppi.clamp(1, 2400)));
        }
        text
    }
    fn extension(&self) -> String {
        let ext = self.format.extension();
        if self.uppercase {
            ext.to_ascii_uppercase()
        } else {
            ext.to_owned()
        }
    }
    fn sequence_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("File name");
            choice(
                ui,
                "numbering",
                &mut self.numbering,
                &[
                    (Numbering::Document, "Document Name"),
                    (Numbering::Append, "Document Name + Serial"),
                    (Numbering::Serial, "Serial Number (0001)"),
                ],
                180.,
            );
            if self.numbering != Numbering::Document {
                ui.label("Begin numbering");
                ui.add(egui::DragValue::new(&mut self.start).range(0..=99999999));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Prefix");
            ui.add(
                egui::TextEdit::singleline(&mut self.prefix)
                    .desired_width(100.)
                    .char_limit(64),
            );
            ui.label("Suffix");
            ui.add(
                egui::TextEdit::singleline(&mut self.suffix)
                    .desired_width(100.)
                    .char_limit(64),
            );
            let ext = self.format.extension();
            choice(
                ui,
                "extension",
                &mut self.uppercase,
                &[
                    (false, &format!(".{ext}")),
                    (true, &format!(".{}", ext.to_ascii_uppercase())),
                ],
                64.,
            );
        });
    }
    fn sharpening(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Sharpen For");
            choice(
                ui,
                "sharpen-for",
                &mut self.sharpen,
                &[
                    (Sharpen::Off, "Off"),
                    (Sharpen::Screen, "Screen"),
                    (Sharpen::Print, "Print"),
                ],
                105.,
            );
            ui.add_enabled_ui(self.sharpen != Sharpen::Off, |ui| {
                ui.label("Amount");
                choice(
                    ui,
                    "strength",
                    &mut self.strength,
                    &[
                        (Strength::Low, "Low"),
                        (Strength::Standard, "Standard"),
                        (Strength::High, "High"),
                    ],
                    102.,
                );
            });
        });
    }
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.format_controls(ui);
        self.white_control(ui);
        self.resize_controls(ui);
        self.sequence_controls(ui);
        self.profile_controls(ui);
        self.sharpening(ui);
        self.metadata_controls(ui);
        ui.collapsing("Watermark", |ui| self.watermark.ui(ui));
    }
    fn white_control(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.auto_white,"Auto white balance per photo")
            .on_hover_text("Override temperature and tint for each exported image. Saved edits stay unchanged. If no usable color is found, keep the existing balance.");
    }
    fn format_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Format");
            for (f, n) in [
                (Format::Jpeg, "JPEG"),
                (Format::Webp, "WebP"),
                (Format::Png, "PNG"),
                (Format::Tiff, "TIFF 16-bit"),
            ] {
                ui.selectable_value(&mut self.format, f, n);
            }
        });
        if self.format == Format::Jpeg {
            ui.add(egui::Slider::new(&mut self.quality, 1..=100).text("JPEG quality"));
        } else {
            ui.small(if self.format == Format::Tiff {
                "Lossless • 16 bits per channel"
            } else {
                "Lossless • 8 bits per channel"
            });
        }
    }
    fn resize_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.resize, "Limit long edge");
            ui.add_enabled(
                self.resize,
                egui::DragValue::new(&mut self.edge)
                    .range(32..=32000)
                    .speed(10.)
                    .suffix(" px"),
            );
            if self.resize {
                ui.small("No enlargement");
            }
        });
    }
    fn profile_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Profile");
            for s in [colour::Space::Srgb, colour::Space::P3, colour::Space::Adobe] {
                ui.selectable_value(&mut self.space, s, s.name());
            }
        });
        ui.small("sRGB working space • Output profile embedded");
        ui.horizontal_wrapped(|ui| {
            if matches!(self.format, Format::Tiff | Format::Jpeg) {
                ui.add(
                    egui::DragValue::new(&mut self.ppi)
                        .range(1..=2400)
                        .suffix(" ppi"),
                );
            }
        });
    }
    fn metadata_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label("EXIF");
            for (m, label) in [
                (Keep::None, "None"),
                (Keep::Copyright, "Copyright"),
                (Keep::Selected, "Custom"),
            ] {
                ui.selectable_value(&mut self.keep, m, label);
            }
        });
        if self.keep == Keep::Selected {
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.copyright, "Copyright");
                for (f, n) in self.fields.iter_mut().zip(["Artist", "Make", "Model"]) {
                    ui.checkbox(f, n);
                }
            });
        }
        ui.small("Available ASCII credits and camera fields • GPS and place tags always excluded");
    }
    fn target(&self, src: &Path, folder: &Path, custom: &str, index: usize) -> Result<PathBuf> {
        let serial = u64::from(self.start)
            .checked_add(index as u64)
            .ok_or("Serial number overflow")?;
        let stem = if self.numbering == Numbering::Serial {
            ""
        } else if custom.is_empty() {
            src.file_stem()
                .and_then(|s| s.to_str())
                .ok_or("Choose a valid filename")?
        } else {
            custom.trim()
        };
        let token = match self.numbering {
            Numbering::Document => stem.to_string(),
            Numbering::Append => format!("{stem}-{serial:04}"),
            Numbering::Serial => format!("{serial:04}"),
        };
        let base = format!("{}{}{}", self.prefix, token, self.suffix);
        let reserved = base
            .split('.')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        if (self.numbering != Numbering::Serial && stem.is_empty())
            || base.starts_with('.')
            || base.ends_with(['.', ' '])
            || base
                .chars()
                .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
            || matches!(reserved.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ((reserved.starts_with("COM") || reserved.starts_with("LPT"))
                && reserved.len() == 4
                && reserved.as_bytes()[3].is_ascii_digit())
        {
            return Err(
                "Choose a plain filename and suffix without path separators or reserved characters"
                    .into(),
            );
        }
        Ok(folder.join(format!("{base}.{}", self.extension())))
    }
    fn long_edge(&self) -> u32 {
        if self.resize {
            self.edge.clamp(32, 32000)
        } else {
            u32::MAX
        }
    }
}

#[test]
fn develop_summary_matches_export_dimensions_and_metadata() {
    let mut prefs = Defaults::default();
    prefs.space = colour::Space::P3;
    prefs.format = Format::Tiff;
    let mut recipe = Recipe::default();
    assert_eq!(prefs.develop_summary([6048, 4032], &recipe),
        "Display P3 · 16 bit · 6048 × 4032 (24.4 MP) · 300 ppi");
    prefs.resize = true;
    prefs.edge = 32;
    prefs.format = Format::Png;
    recipe.turns = 1;
    recipe.crop = [0.1, 0.2, 0.05, 0.1];
    let source = Linear::new(73, 51);
    let rendered = develop::render(&source, recipe.clone(), prefs.long_edge());
    let summary = prefs.develop_summary([73, 51], &recipe);
    assert!(summary.contains(&format!("{} × {}", rendered.width(), rendered.height())));
    assert!(summary.starts_with("Display P3 · 8 bit"));
    assert!(!summary.contains("ppi"));
    assert!(prefs.develop_summary([0, 0], &recipe).contains("dimensions unavailable"));
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Sharpen {
    #[default]
    Off,
    Screen,
    Print,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Keep {
    #[default]
    None,
    Copyright,
    Selected,
}
#[derive(Default)]
pub(crate) struct Fields(pub [String; 4]);
impl Fields {
    fn read(src: &Path, prefs: &Defaults) -> Result<Self> {
        let mut out = Self::default();
        if prefs.keep == Keep::None {
            return Ok(out);
        }
        let mut source = std::io::BufReader::new(fs::File::open(src).map_err(err)?);
        if let Ok(exif) = exif::Reader::new().read_from_container(&mut source) {
            for (i, t) in [
                exif::Tag::Copyright,
                exif::Tag::Artist,
                exif::Tag::Make,
                exif::Tag::Model,
            ]
            .into_iter()
            .enumerate()
            {
                if i == 0 && prefs.keep == Keep::Selected && !prefs.copyright {
                    continue;
                }
                if i > 0 && (prefs.keep == Keep::Copyright || !prefs.fields[i - 1]) {
                    continue;
                }
                if let Some(f) = exif.get_field(t, exif::In::PRIMARY)
                    && let exif::Value::Ascii(parts) = &f.value
                    && let Some(s) = parts.first()
                    && s.len() <= 1024
                    && s.is_ascii()
                {
                    out.0[i] = String::from_utf8_lossy(s).trim().to_owned();
                }
            }
        }
        let (artist, copyright) = crate::metadata::credits(src)?;
        out.apply_credits(prefs, [copyright, artist])?;
        Ok(out)
    }
    fn apply_credits(&mut self, prefs: &Defaults, local: [Option<String>; 2]) -> Result<()> {
        for (i, s) in local.into_iter().enumerate() {
            if (i == 0 && prefs.keep == Keep::Selected && !prefs.copyright)
                || (i == 1 && (prefs.keep != Keep::Selected || !prefs.fields[0]))
            {
                continue;
            }
            let s = if prefs.override_credits[i].trim().is_empty() {
                s
            } else {
                Some(prefs.override_credits[i].clone())
            };
            if let Some(s) = s {
                let value = s.replace('©', "(c)");
                if !value.is_ascii() || value.contains('\0') || value.len() > 1024 {
                    return Err("Selected EXIF credits require ASCII text up to 1024 bytes".into());
                }
                self.0[i] = value;
            }
        }
        Ok(())
    }
    fn exif(&self) -> Result<Vec<u8>> {
        let fields: Vec<_> = [
            exif::Tag::Copyright,
            exif::Tag::Artist,
            exif::Tag::Make,
            exif::Tag::Model,
        ]
        .into_iter()
        .zip(&self.0)
        .filter(|(_, s)| !s.is_empty())
        .map(|(tag, s)| exif::Field {
            tag,
            ifd_num: exif::In::PRIMARY,
            value: exif::Value::Ascii(vec![s.as_bytes().to_vec()]),
        })
        .collect();
        if fields.is_empty() {
            return Ok(vec![]);
        }
        let mut writer = exif::experimental::Writer::new();
        for f in &fields {
            writer.push_field(f);
        }
        let mut bytes = std::io::Cursor::new(Vec::new());
        writer.write(&mut bytes, true).map_err(err)?;
        Ok(bytes.into_inner())
    }
}
fn encode<E: ImageEncoder>(
    mut encoder: E,
    rgb: &image::RgbImage,
    space: colour::Space,
    fields: &Fields,
) -> Result<()> {
    encoder.set_icc_profile(space.bytes()?).map_err(err)?;
    let exif = fields.exif()?;
    if !exif.is_empty() {
        encoder.set_exif_metadata(exif).map_err(err)?;
    }
    encoder
        .write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(err)
}
fn save(
    path: &Path,
    mut img: Linear,
    prefs: &Defaults,
    fields: &Fields,
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    if prefs.sharpen != Sharpen::Off {
        let print = prefs.sharpen == Sharpen::Print;
        detail::apply(
            &mut img,
            Recipe {
                sharpening: (if print { 48. } else { 28. })
                    * match prefs.strength {
                        Strength::Low => 0.6,
                        Strength::Standard => 1.,
                        Strength::High => 1.5,
                    },
                radius: if print { 1.3 } else { 0.7 },
                masking: 12.,
                ..Default::default()
            },
            1.,
        );
    }
    prefs.watermark.apply(&mut img)?;
    prefs.space.convert(&mut img)?;
    let ppi = prefs.ppi.clamp(1, 2400);
    if prefs.format == Format::Tiff {
        return develop::export_tagged_checked(path, &img, prefs.space, ppi, fields, check);
    }
    stage::write(path, check, |file| {
        use image::codecs::{jpeg::JpegEncoder, png::PngEncoder, webp::WebPEncoder};
        let rgb = image::DynamicImage::ImageRgb16(img).into_rgb8();
        let mut out = BufWriter::new(file);
        match prefs.format {
            Format::Jpeg => {
                let mut jpeg = JpegEncoder::new_with_quality(&mut out, prefs.quality.clamp(1, 100));
                jpeg.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(ppi));
                encode(jpeg, &rgb, prefs.space, fields)
            }
            Format::Webp => encode(
                WebPEncoder::new_lossless(&mut out),
                &rgb,
                prefs.space,
                fields,
            ),
            Format::Png => encode(PngEncoder::new(&mut out), &rgb, prefs.space, fields),
            Format::Tiff => unreachable!(),
        }?;
        out.flush().map_err(err)
    })
}

#[derive(Default, Clone)]
struct Progress {
    unfinished: Vec<bool>,
    total: usize,
    done: usize,
    errors: usize,
    failed: Vec<usize>,
    active: String,
    issues: Vec<String>,
    last: Option<PathBuf>,
}
impl Progress {
    fn summary(&self, cancelled: bool) -> String {
        let prefix = if cancelled { "Stopped • " } else { "" };
        if !cancelled
            && self.total == 1
            && let Some(path) = &self.last
        {
            return format!("Exported {}", path.display());
        }
        format!(
            "{prefix}Exported {} of {} • {} failed",
            self.done, self.total, self.errors
        )
    }
}
struct Running {
    parallel: bool,
    pause: Arc<std::sync::atomic::AtomicBool>,
    batch: Arc<Batch>,
    cancel: speed::Cancel,
    progress: Arc<std::sync::Mutex<Progress>>,
    thread: std::thread::JoinHandle<()>,
}
impl Drop for Running {
    fn drop(&mut self) {
        speed::stop(&self.cancel);
    }
}
struct Batch {
    // Resolved off the UI thread during Workflow review; absent means serial.
    schedule_folder: Option<PathBuf>,
    placement: Option<studio::PlacementGuard>,
    // All saved-edit branches share one immutable review snapshot, including retries.
    copies: Option<Arc<BTreeMap<usize, Arc<Recipe>>>>,
    sync: Option<(develop::batch::GlobalFields, Arc<Recipe>)>,
    adjust: studio::Adjust,
    // A contact sheet commits as one file. Retry it as one operation too.
    pdf: Option<PathBuf>,
    files: Arc<[PathBuf]>,
    // None means every photo, including the first, reads its own saved edits.
    recipe: Option<Recipe>,
    same: bool,
    source: Option<Arc<Linear>>,
    folder: PathBuf,
    custom: String,
    prefs: Defaults,
}
// Decode cost dominates RAW exports. Use independent decoders and reserve CPU
// time for browsing. Never scale the number of large buffers with queue size.
fn lanes(cores: usize, count: usize) -> usize {
    (cores / 4).clamp(1, 3).min(count)
}
// This process-wide count follows actual image renders, including jobs from
// detached windows. Drop restores normal presentation on cancellation or panic.
static ACTIVE_IMAGES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
struct ActiveImage;
impl ActiveImage {
    fn enter() -> Self {
        ACTIVE_IMAGES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self
    }
}
impl Drop for ActiveImage {
    fn drop(&mut self) {
        ACTIVE_IMAGES.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}
pub(crate) fn parallel_active() -> bool {
    ACTIVE_IMAGES.load(std::sync::atomic::Ordering::Relaxed) >= 2
}

static SERIAL_EXPORTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(crate) fn serial_exports(enabled: bool) {
    SERIAL_EXPORTS.store(enabled, std::sync::atomic::Ordering::Relaxed);
}
fn dispatch<T: Sync>(tasks: &[T], token: &speed::Cancel, work: impl Fn(&T) + Sync) {
    let workers = if SERIAL_EXPORTS.load(std::sync::atomic::Ordering::Relaxed) {
        1
    } else {
        lanes(
            std::thread::available_parallelism().map_or(1, usize::from),
            tasks.len(),
        )
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let worker = || {
        while !speed::cancelled(token) {
            let slot = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(task) = tasks.get(slot) else { break };
            work(task);
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..workers {
            scope.spawn(worker);
        }
        worker();
    });
}
// A non-parallel item is a barrier. Flush the preceding run before it
// starts and wait for it to finish before admitting another photo. Repeated
// destination names also form a barrier so the first selected file wins.
const WINDOW: usize = 12;
fn ready(token: &speed::Cancel, pause: &std::sync::atomic::AtomicBool) -> bool {
    while pause.load(std::sync::atomic::Ordering::Relaxed) && !speed::cancelled(token) {
        std::thread::sleep(Duration::from_millis(40));
    }
    !speed::cancelled(token)
}
fn groups<T>(
    tasks: impl IntoIterator<Item = T>,
    token: &speed::Cancel,
    pause: &std::sync::atomic::AtomicBool,
    key: impl Fn(&T) -> Option<String>,
    mut run: impl FnMut(&[T]),
) {
    let mut group = Vec::with_capacity(WINDOW);
    let mut names = std::collections::HashSet::with_capacity(WINDOW);
    let mut tasks = tasks.into_iter();
    while ready(token, pause) {
        let Some(task) = tasks.next() else {
            break;
        };
        let destination = key(&task);
        if !group.is_empty() && destination.as_ref().is_none_or(|name| names.contains(name)) {
            run(&group);
            group.clear();
            names.clear();
        }
        if !ready(token, pause) {
            return;
        }
        if let Some(name) = destination {
            names.insert(name);
            group.push(task);
            if group.len() == WINDOW {
                run(&group);
                group.clear();
                names.clear();
            }
        } else {
            run(std::slice::from_ref(&task));
        }
    }
    if !group.is_empty() && ready(token, pause) {
        run(&group);
    }
}
fn schedule<T: Sync>(
    tasks: impl IntoIterator<Item = T>,
    token: &speed::Cancel,
    pause: &std::sync::atomic::AtomicBool,
    key: impl Fn(&T) -> Option<String>,
    work: impl Fn(&T) + Sync,
) {
    let process = |task: &T| {
        if ready(token, pause) {
            work(task);
        }
    };
    groups(tasks, token, pause, key, |group| {
        if let [single] = group {
            process(single);
        } else {
            dispatch(group, token, process);
        }
    });
}
// File length is only a conservative scheduling hint. Keep unusually large
// files, unknown formats and high-memory editing operations on their own.
fn modest(path: &Path, recipe: &Recipe) -> bool {
    (decode::raw(path) || matches!(decode::extension(path).as_str(), "jpeg" | "jpg"))
        && fs::metadata(path).is_ok_and(|m| m.len() <= 30 * 1024 * 1024)
        && advanced::color_only(&recipe.advanced)
    // Detail filters operate in place with bounded row buffers.
}
#[cfg(test)]
pub(crate) fn enqueue_sample_export(ctx: &egui::Context, source: PathBuf, folder: PathBuf) {
    let mut batch = Batch::benchmark_fixture(folder, source, Recipe::default());
    batch.prefs.suffix = "-proof".into();
    background::pool(ctx)
        .unwrap()
        .submit(batch, Vec::new())
        .unwrap();
}

// Distinct reviewed directories are a conservative independence test. A missing
// canonical path or a PDF stays in FIFO order. Staged no-replace writes remain
// authoritative if the filesystem changes after review.
fn independent_batches(a: &Batch, b: &Batch) -> bool {
    match (&a.schedule_folder, &b.schedule_folder) {
        (Some(a), Some(b)) => !a.starts_with(b) && !b.starts_with(a),
        _ => false,
    }
}

impl Batch {
    fn task_count(&self) -> usize {
        if self.pdf.is_some() {
            1
        } else {
            self.files.len()
        }
    }

    fn benchmark_fixture(folder: PathBuf, path: PathBuf, recipe: Recipe) -> Self {
        Self {
            schedule_folder: None,
            placement: None,
            copies: None,
            sync: None,
            adjust: Default::default(),
            pdf: None,
            folder,
            files: vec![path].into(),
            recipe: Some(recipe),
            same: true,
            source: None,
            custom: String::new(),
            prefs: Defaults::default(),
        }
    }
    fn recipe_for(&self, i: usize) -> Result<Recipe> {
        let target = match self
            .recipe
            .as_ref()
            .filter(|_| i == 0 || self.same)
            .or_else(|| {
                self.copies
                    .as_ref()
                    .and_then(|c| c.get(&i).map(Arc::as_ref))
            }) {
            Some(r) => r.clone(),
            None => develop::saved_recipe(&self.files[i])?,
        };
        let merged = match &self.sync {
            Some((fields, source)) => fields.merge(source, &target),
            None => target,
        };
        Ok(self.adjust.apply(merged))
    }
    fn parallel_key(&self, i: usize, recipe: &Recipe) -> Option<String> {
        if self.pdf.is_some()
            || self.prefs.watermark.picture
            || self.prefs.format != Format::Jpeg
            // Output sharpening uses bounded row buffers. Limit concurrent
            // sharpening to web-size derivatives to avoid large CPU bursts.
            || (self.prefs.sharpen != Sharpen::Off && self.prefs.long_edge() > 2560)
            || !modest(&self.files[i], recipe)
        {
            return None;
        }
        let path = self
            .prefs
            .target(&self.files[i], &self.folder, &self.custom, i)
            .ok()?;
        Some(name(&path).to_lowercase())
    }
    #[cfg(test)]
    fn benchmark_group(group: &[Self], token: &speed::Cancel) {
        let pause = std::sync::atomic::AtomicBool::new(false);
        schedule(
            group,
            token,
            &pause,
            |b| b.parallel_key(0, b.recipe.as_ref().unwrap()),
            |b| {
                let dest = b.one(0, token).unwrap();
                assert!(dest.starts_with(&b.folder));
            },
        );
    }
    #[cfg(test)]
    fn one(&self, i: usize, token: &speed::Cancel) -> Result<PathBuf> {
        self.render_one(i, token, &self.recipe_for(i), |_| Ok(()))
    }
    fn render_one(
        &self,
        i: usize,
        token: &speed::Cancel,
        edits: &Result<Recipe>,
        before_photo: impl FnMut(usize) -> Result<()>,
    ) -> Result<PathBuf> {
        let check = || {
            if speed::cancelled(token) {
                return Err("Stopped".into());
            }
            if let Some(guard) = &self.placement {
                guard.check(self, i)?;
            }
            Ok(())
        };
        if let Some(pdf) = &self.pdf {
            self.prefs.sheet.make_with_edits(
                pdf,
                &self.files,
                |index| {
                    if let Some(guard) = &self.placement {
                        guard.check_file(self, index)?;
                    }
                    if index == 0 {
                        edits.clone()
                    } else {
                        self.recipe_for(index)
                    }
                },
                token,
                before_photo,
                check,
            )?;
            return Ok(pdf.clone());
        }
        check()?;
        let path = &self.files[i];
        let dest = self.prefs.target(path, &self.folder, &self.custom, i)?;
        let _claim = background::Claim::acquire(&dest)?;
        if dest.try_exists().map_err(err)? {
            return Err(format!("{} already exists", name(&dest)));
        }
        let recipe = edits.as_ref().map_err(Clone::clone)?.clone();
        if speed::cancelled(token) {
            return Err("Stopped".into());
        }
        let started = std::time::Instant::now();
        let mut decode_time = Duration::ZERO;
        // Release each batch source before allocating the encoder's RGB8 buffer.
        let process = |source: &develop::Linear| {
            let mut recipe = recipe.clone();
            if self.prefs.auto_white
                && let Some((temp, tint)) = crate::auto::photo_balance(source)
            {
                recipe.temperature = temp;
                recipe.tint = tint;
            }
            develop::render(source, recipe, self.prefs.long_edge())
        };
        let img = if i == 0
            && let Some(source) = self.source.as_deref()
        {
            process(source)
        } else {
            let decoded = decode::linear_settings(path, token, (&recipe).into())?;
            decode_time = started.elapsed();
            if speed::cancelled(token) {
                return Err("Stopped".into());
            }
            process(&decoded)
        };
        if speed::cancelled(token) {
            return Err("Stopped".into());
        }
        let rendered = started.elapsed();
        save(
            &dest,
            img,
            &self.prefs,
            &Fields::read(path, &self.prefs)?,
            check,
        )?;
        if std::env::var_os("GRAINSTRIDE_EXPORT_TIMING").is_some() {
            eprintln!(
                "Export decode {decode_time:?}, render {:?}, save {:?}",
                rendered - decode_time,
                started.elapsed() - rendered
            );
        }
        Ok(dest)
    }
    fn start(self, ctx: egui::Context) -> Result<Running> {
        let tasks = (0..self.task_count()).collect();
        Arc::new(self).run(ctx, tasks)
    }
    fn run(self: Arc<Self>, ctx: egui::Context, tasks: Vec<usize>) -> Result<Running> {
        self.run_with_schedule(ctx, tasks, true)
    }
    fn run_with_schedule(
        self: Arc<Self>,
        ctx: egui::Context,
        tasks: Vec<usize>,
        parallel: bool,
    ) -> Result<Running> {
        let batch = self.clone();
        let mut unfinished = vec![false; self.task_count()];
        for i in &tasks {
            unfinished[*i] = true;
        }
        let progress = Arc::new(std::sync::Mutex::new(Progress {
            unfinished,
            total: tasks.len(),
            ..Default::default()
        }));
        let pause = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let paused = pause.clone();
        let shared = progress.clone();
        let cancel = speed::Cancel::default();
        let token = cancel.clone();
        let thread = std::thread::Builder::new()
            .name("photo-export".into())
            .spawn(move || {
                let process = |(index, edits): &(usize, Result<Recipe>)| {
                    let i = *index;
                    let p = self.pdf.as_ref().unwrap_or(&self.files[i]);
                    shared.lock().unwrap().active = name(p);
                    ctx.request_repaint();
                    let _active = self.pdf.is_none().then(ActiveImage::enter);
                    let result = self.render_one(i, &token, edits, |index| {
                        if !ready(&token, &paused) {
                            return Err("Stopped".into());
                        }
                        shared.lock().unwrap().active =
                            format!("PDF   {} / {}   {}", index + 1, self.files.len(), name(p));
                        ctx.request_repaint();
                        Ok(())
                    });
                    let mut progress = shared.lock().unwrap();
                    match result {
                        Ok(dest) => {
                            progress.unfinished[i] = false;
                            progress.done += 1;
                            progress.last = Some(dest);
                        }
                        Err(_) if speed::cancelled(&token) => (),
                        Err(e) => {
                            progress.errors += 1;
                            progress.failed.push(i);
                            if progress.issues.len() < 8 {
                                progress.issues.push(format!("{} • {e}", name(p)));
                            }
                        }
                    }
                };
                // Resolve saved settings once so the memory check and rendering
                // use the same recipe even if the catalog changes mid-run.
                let prepared = tasks.into_iter().map(|i| (i, self.recipe_for(i)));
                schedule(
                    prepared,
                    &token,
                    &paused,
                    |(i, edits)| {
                        if !parallel {
                            return None;
                        }
                        edits.as_ref().ok().and_then(|r| self.parallel_key(*i, r))
                    },
                    process,
                );
                ctx.request_repaint();
            })
            .map_err(err)?;
        Ok(Running {
            parallel,
            pause,
            batch,
            cancel,
            progress,
            thread,
        })
    }
}
#[test]
fn workflow_independence_is_conservative() {
    let mut a = Batch::benchmark_fixture(PathBuf::from("unused"), PathBuf::from("a.jpg"), Recipe::default());
    let mut b = Batch::benchmark_fixture(PathBuf::from("unused"), PathBuf::from("b.jpg"), Recipe::default());
    assert!(!independent_batches(&a, &b));
    a.schedule_folder = Some(PathBuf::from("root/one"));
    b.schedule_folder = Some(PathBuf::from("root/two"));
    assert!(independent_batches(&a, &b));
    b.schedule_folder = Some(PathBuf::from("root/one/subfolder"));
    assert!(!independent_batches(&a, &b));
    b.schedule_folder = a.schedule_folder.clone();
    assert!(!independent_batches(&a, &b));
}

#[test]
fn workflow_stopping_one_job_keeps_the_other_and_its_retry() {
    fn fake() -> Running {
        let cancel = speed::Cancel::default();
        let token = cancel.clone();
        let thread = std::thread::spawn(move || {
            while !speed::cancelled(&token) { std::thread::yield_now(); }
        });
        Running {
            parallel: false,
            batch: Arc::new(Batch::benchmark_fixture(PathBuf::from("unused"), PathBuf::from("a.jpg"), Recipe::default())),
            cancel,
            pause: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            progress: Arc::new(std::sync::Mutex::new(Progress { total: 1, unfinished: vec![true], ..Default::default() })),
            thread,
        }
    }
    let mut first = fake();
    Arc::get_mut(&mut first.batch).unwrap().schedule_folder = Some(PathBuf::from("root/one"));
    let mut second = Batch::benchmark_fixture(PathBuf::from("unused"), PathBuf::from("b.jpg"), Recipe::default());
    second.schedule_folder = Some(PathBuf::from("root/two"));
    let mut dialog = Dialog { running: Some(first), workflow_parallel: true, ..Default::default() };
    dialog.queue.push_back(second);
    dialog.poll(&egui::Context::default(), &mut String::new());
    assert!(dialog.secondary.is_some(), "independent queued job should start");
    speed::stop(&dialog.secondary.as_ref().unwrap().cancel);
    let deadline = Instant::now() + Duration::from_secs(3);
    while dialog.secondary.is_some() {
        assert!(Instant::now() < deadline);
        dialog.poll(&egui::Context::default(), &mut String::new());
        std::thread::yield_now();
    }
    assert!(dialog.running.is_some());
    assert!(!speed::cancelled(&dialog.running.as_ref().unwrap().cancel));
    assert_eq!(dialog.retry.as_ref().unwrap().1, vec![0]);
    speed::stop(&dialog.running.as_ref().unwrap().cancel);
}

#[test]
fn mixed_runs_keep_selection_order_retry_indices_and_name_priority() {
    let token = speed::Cancel::default();
    let pause = std::sync::atomic::AtomicBool::new(false);
    let mut runs = Vec::new();
    let tasks = [0, 3, 7, 9, 10, 14, 16, 19, 25, 30];
    groups(
        tasks,
        &token,
        &pause,
        |&i| match i {
            7 | 19 => None,
            9 | 14 => Some("same.jpg".to_owned()),
            _ => Some(i.to_string()),
        },
        |items| runs.push(items.to_vec()),
    );
    assert_eq!(
        runs,
        vec![
            vec![0, 3],
            vec![7],
            vec![9, 10],
            vec![14, 16],
            vec![19],
            vec![25, 30]
        ]
    );
    assert_eq!(runs.concat(), tasks);
    let mut sizes = Vec::new();
    groups(
        0..30,
        &token,
        &pause,
        |i| Some(i.to_string()),
        |items| sizes.push(items.len()),
    );
    assert_eq!(sizes, [12, 12, 6]);
}
#[test]
fn pause_blocks_next_file_and_cancel_interrupts_pause() {
    use std::sync::atomic::{AtomicBool, Ordering};
    for stop in [false, true] {
        let token = speed::Cancel::default();
        let pause = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let (cancel, gate) = (token.clone(), pause.clone());
        let job = std::thread::spawn(move || {
            schedule(
                [4, 7, 11],
                &cancel,
                &gate,
                |_| None,
                |&index| {
                    if index == 4 {
                        gate.store(true, Ordering::Relaxed);
                    }
                    tx.send(index).unwrap();
                },
            );
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), 4);
        assert!(matches!(
            rx.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        if stop {
            speed::stop(&token);
        } else {
            pause.store(false, Ordering::Relaxed);
        }
        job.join().unwrap();
        let rest: Vec<_> = rx.into_iter().collect();
        if stop {
            assert!(rest.is_empty());
        } else {
            assert_eq!(rest, [7, 11]);
        }
    }
}
#[test]
fn cancelled_run_never_starts_its_next_barrier() {
    let token = speed::Cancel::default();
    let pause = std::sync::atomic::AtomicBool::new(false);
    let mut seen = Vec::new();
    groups(
        0..8,
        &token,
        &pause,
        |&i| (i != 3).then(|| i.to_string()),
        |group| {
            seen.extend_from_slice(group);
            speed::stop(&token);
        },
    );
    assert_eq!(seen, [0, 1, 2]);
}
#[test]
fn real_mixed_retry_retains_original_serial_numbers() {
    let root = std::env::temp_dir().join(format!(
        "grainstride-mixed-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&root).unwrap();
    let files: Vec<_> = ["a.jpg", "b.jpg", "skip.jpg", "single.png", "c.jpg", "d.jpg"]
        .into_iter()
        .map(|n| root.join(n))
        .collect();
    for file in &files {
        image::RgbImage::from_pixel(32, 32, image::Rgb([120, 30, 90]))
            .save(file)
            .unwrap();
    }
    let mut batch = Batch::benchmark_fixture(root.clone(), files[0].clone(), Recipe::default());
    batch.files = files.into();
    batch.prefs.numbering = Numbering::Append;
    batch.prefs.start = 41;
    let tasks = vec![0, 1, 3, 4, 5];
    let expected: Vec<_> = (0..6)
        .map(|i| batch.prefs.target(&batch.files[i], &root, "", i).unwrap())
        .collect();
    let existing = &expected[1];
    fs::write(existing, b"untouched").unwrap();
    let running = Arc::new(batch)
        .run(egui::Context::default(), tasks)
        .unwrap();
    let until = Instant::now() + Duration::from_secs(8);
    while !running.thread.is_finished() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    let p = running.progress.lock().unwrap();
    assert_eq!((p.done, p.errors), (4, 1));
    assert_eq!(p.unfinished, [false, true, false, false, false, false]);
    assert_eq!(fs::read(existing).unwrap(), b"untouched");
    assert!(!expected[2].exists());
    for i in [0, 3, 4, 5] {
        assert!(expected[i].is_file());
    }
    fs::remove_dir_all(&root).unwrap();
}
#[test]
fn bounded_dispatch() {
    assert_eq!(lanes(32, 1000), 3);
    assert_eq!(lanes(1, 12), 1);
    assert_eq!(lanes(16, 2), 2);
    let token = speed::Cancel::default();
    let counts = [const { std::sync::atomic::AtomicUsize::new(0) }; 12];
    let count = |v: &std::sync::atomic::AtomicUsize| {
        v.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    };
    dispatch(&counts, &token, count);
    speed::stop(&token);
    dispatch(&counts, &token, count);
    assert!(counts.into_iter().all(|v| v.into_inner() == 1));
}

#[test]
fn native_grid_parallel_matches_tile() {
    let src = Linear::from_fn(2001, 2000, |x, y| {
        image::Rgb([x as u16 * 27, y as u16 * 31, (x + y) as u16 * 13])
    });
    let recipe = Recipe {
        exposure: 1.,
        ..Default::default()
    };
    let full = develop::render(&src, recipe.clone(), u32::MAX);
    let tile = develop::render_part(&src, recipe, u32::MAX, Some([500, 997, 16, 9]));
    for (x, y, pixel) in tile.enumerate_pixels() {
        assert_eq!(*pixel, full[(500 + x, 997 + y)]);
    }
}

/// Run explicitly on a folder of RAW fixtures. Never write into that folder.
#[test]
fn lightroom_comparison_render() {
    let Some(photo) = std::env::var_os("FASTBRIDGE_COMPARE_PHOTO").map(PathBuf::from) else { return; };
    let out = PathBuf::from(std::env::var_os("FASTBRIDGE_COMPARE_OUTPUT").expect("output folder"));
    let recipe = crate::develop::migration::fixture_recipe(&photo).unwrap();
    let mut batch = Batch::benchmark_fixture(out, photo, recipe);
    batch.prefs.format = Format::Jpeg;
    batch.prefs.quality = 100;
    let file = batch.one(0, &Default::default()).unwrap();
    println!("FASTBRIDGE_COMPARISON {}", file.display());
    if let Some(reference) = std::env::var_os("FASTBRIDGE_COMPARE_REFERENCE") {
        use image::ImageDecoder;
        let paths = [file, PathBuf::from(reference)];
        let mut images = Vec::new();
        for path in &paths {
            let mut decoder = image::ImageReader::open(path).unwrap().into_decoder().unwrap();
            let icc = decoder.icc_profile().unwrap();
            let orientation = decoder.orientation().unwrap();
            let mut image = image::DynamicImage::from_decoder(decoder).unwrap();
            image.apply_orientation(orientation);
            println!("COMPARE_INPUT {} dimensions={:?} icc_bytes={} icc_srgb_text={}", path.display(), (image.width(), image.height()), icc.as_ref().map_or(0, Vec::len), icc.as_ref().is_some_and(|b| b.windows(4).any(|s| s.eq_ignore_ascii_case(b"srgb"))));
            images.push(image.into_rgb8());
        }
        if images[0].dimensions() == images[1].dimensions() {
            let (mut sum_abs, mut sum_sq) = (0_f64, 0_f64);
            for (&a, &b) in images[0].as_raw().iter().zip(images[1].as_raw()) {
                let d = a as f64 - b as f64;
                sum_abs += d.abs(); sum_sq += d * d;
            }
            let n = images[0].as_raw().len() as f64;
            println!("COMPARE_RGB mae_8bit={:.4} rmse_8bit={:.4}", sum_abs/n, (sum_sq/n).sqrt());
        } else { println!("COMPARE_RGB skipped: dimensions differ; no alignment assumed"); }
    }
}
#[test]
fn raw_compatibility_exports() {
    let Some(root) = std::env::var_os("FASTBRIDGE_EXPORT_SAMPLES") else {
        return;
    };
    let out = PathBuf::from("target").join(format!("raw-exports-{}", std::process::id()));
    fs::create_dir(&out).unwrap();
    let mut count = 0;
    for path in crate::decode::files(Path::new(&root)).unwrap() {
        if !crate::decode::raw(&path) {
            continue;
        }
        let mut batch = Batch::benchmark_fixture(
            out.clone(),
            path.clone(),
            Recipe {
                exposure: 0.5,
                ..Default::default()
            },
        );
        for fmt in [Format::Jpeg, Format::Tiff] {
            batch.prefs.format = fmt;
            let file = batch.one(0, &Default::default()).unwrap();
            let image = image::open(&file).unwrap().into_rgb8();
            assert!(
                image
                    .as_raw()
                    .iter()
                    .step_by(101)
                    .any(|&v| v != image.as_raw()[0])
            );
            println!(
                "{:?} {} {:?}",
                path.file_name().unwrap(),
                fmt.title(),
                image.dimensions()
            );
        }
        count += 1;
    }
    assert!(count > 0);
}

/// Optional local measurement using the same full-resolution RAW copies as Bridge.
#[test]
fn profile_sample_export() {
    let Some(root) = std::env::var_os("GRAINSTRIDE_PROFILE_EXPORT").map(PathBuf::from) else {
        return;
    };
    let folder = root.join(format!("profile-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let path = PathBuf::from("samples").join("Nikon D40X.NEF");
    let token = speed::Cancel::default();
    Batch::benchmark_fixture(
        folder,
        path,
        Recipe {
            exposure: 1.,
            ..Default::default()
        },
    )
    .one(0, &token)
    .unwrap();
}

#[test]
fn sharpened_jpeg_scheduling_keeps_large_jobs_serial() {
    let root = std::env::temp_dir().join(format!("fastbridge-sharpen-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let photo = root.join("source.jpg");
    image::RgbImage::new(72, 48).save(&photo).unwrap();
    let mut batch = Batch::benchmark_fixture(root.clone(), photo.clone(), Recipe::default());
    let eligible = |b: &Batch| b.parallel_key(0, &Recipe::default()).is_some();
    for mode in [Sharpen::Screen, Sharpen::Print] {
        batch.prefs.sharpen = mode;
        batch.prefs.resize = true;
        batch.prefs.edge = 2560;
        assert!(eligible(&batch));
        batch.prefs.edge += 1;
        assert!(!eligible(&batch));
        batch.prefs.resize = false;
        assert!(!eligible(&batch));
    }
    fs::remove_file(photo).unwrap();
    fs::remove_dir(root).unwrap();
}

fn web_fixture(inputs: &Path, root: PathBuf) -> Batch {
    let files = [
        "Canon EOS 350D.CR2",
        "Nikon D40X.NEF",
        "Olympus E-P3.ORF",
        "Pentax K-7.DNG",
        "Sony ILCE-7SM2.ARW",
    ]
    .map(|file| inputs.join(file));
    let mut batch = Batch::benchmark_fixture(root, files[0].clone(), Recipe::default());
    batch.files = files.to_vec().into();
    batch.prefs.resize = true;
    batch.prefs.edge = 2048;
    batch.prefs.sharpen = Sharpen::Screen;
    batch.prefs.numbering = Numbering::Append;
    batch
}

// Only the explicit visit benchmark uses this isolated output directory.
pub(crate) struct WebTrial {
    job: Running,
    start: Instant,
}
impl WebTrial {
    pub(crate) fn begin(ctx: &egui::Context, index: usize) -> Option<Box<Self>> {
        let mode = std::env::var("FASTBRIDGE_BENCH_WEB").ok()?;
        let parallel = match mode.as_str() {
            "scheduled" => true,
            "serial" => false,
            _ => panic!("Unknown export trial"),
        };
        let home = PathBuf::from(std::env::var_os("GRAINSTRIDE_DATA_HOME").unwrap());
        let root = if index == 0 {
            home.join("web-output")
        } else {
            home.join(format!("web-output-{index}"))
        };
        fs::create_dir(&root).unwrap();
        let batch = web_fixture(&home.join("web-input"), root);
        let tasks = (0..batch.files.len()).collect();
        let start = Instant::now();
        let job = Arc::new(batch)
            .run_with_schedule(ctx.clone(), tasks, parallel)
            .unwrap();
        Some(Box::new(Self { job, start }))
    }

    pub(crate) fn finished(&self) -> bool {
        assert!(self.start.elapsed() < Duration::from_secs(300));
        self.job.thread.is_finished()
    }

    pub(crate) fn report(&self) {
        let progress = self.job.progress.lock().unwrap();
        assert_eq!(
            progress.done,
            self.job.batch.files.len(),
            "{:?}",
            progress.issues
        );
        crate::bench::sample("web_batch", self.start.elapsed().as_secs_f64() * 1000.);
    }
}

#[test]
fn sharpened_web_batch_reference() {
    let Some(root) = std::env::var_os("FASTBRIDGE_WEB_BATCH").map(PathBuf::from) else {
        return;
    };
    let batch = web_fixture(Path::new("samples"), root);
    let count = batch.files.len();
    let token = speed::Cancel::default();
    let parallel = std::env::var_os("FASTBRIDGE_SERIAL").is_none();
    let start = Instant::now();
    if parallel {
        for i in 0..count {
            assert!(
                batch
                    .parallel_key(i, &batch.recipe_for(i).unwrap())
                    .is_some()
            );
        }
        let running = batch.start(egui::Context::default()).unwrap();
        while !running.thread.is_finished() {
            assert!(start.elapsed() < Duration::from_secs(300));
            std::thread::sleep(Duration::from_millis(2));
        }
        let progress = running.progress.lock().unwrap();
        assert_eq!(progress.done, count, "{:?}", progress.issues);
    } else {
        for i in 0..count {
            batch.one(i, &token).unwrap();
        }
    }
    crate::bench::sample("web_batch", start.elapsed().as_secs_f64() * 1000.);
}

#[test]
fn export_five_families() {
    let Some(root) = std::env::var_os("GRAINSTRIDE_BATCH").map(PathBuf::from) else {
        return;
    };
    let folder = root.join(format!("FastBridge-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let token = speed::Cancel::default();
    let start = std::time::Instant::now();
    for ext in ["ARW", "CR2", "DNG", "NEF", "ORF"] {
        let before = start.elapsed();
        let fixtures = [
            ("Blacks", "blacks", 50.),
            ("Contrast", "contrast", 50.),
            ("Exposure", "exposure", 1.),
            ("Highlights", "highlights", -50.),
            ("Neutral", "exposure", 0.),
            ("Saturation", "saturation", 50.),
            ("Shadows", "shadows", 50.),
            ("Vibrance", "vibrance", 50.),
            ("Whites", "whites", -50.),
        ]
        .map(|(case, key, value)| {
            let path = root.join(format!("{ext}_{case}.{ext}"));
            let recipe = serde_json::from_value(
                serde_json::json!({(key):value,"soft_tone":true,"display_chroma":true,
                    "camera_colour":Recipe::default().camera_colour,"refined_detail":true}),
            )
            .unwrap();
            Batch::benchmark_fixture(folder.clone(), path, recipe)
        });
        Batch::benchmark_group(&fixtures, &token);
        println!("9 {ext} exports {:?}", start.elapsed() - before);
    }
    println!("45 exports {:?} {folder:?}", start.elapsed());
}

#[test]
fn export_colour_087() {
    let Some(root) = std::env::var_os("GRAINSTRIDE_BATCH087").map(PathBuf::from) else {
        return;
    };
    let folder = root.join(format!("GS-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let token = speed::Cancel::default();
    let mut tasks = Vec::new();
    for ext in ["ARW", "CR2", "DNG", "NEF", "ORF"] {
        for i in 1..=6 {
            let path = root.join(format!("{ext}_{i:02}.{ext}"));
            tasks.push(Batch::benchmark_fixture(
                folder.clone(),
                path,
                Recipe::default(),
            ));
        }
    }
    let start = std::time::Instant::now();
    for (index, group) in tasks.chunks(12).enumerate() {
        Batch::benchmark_group(group, &token);
        if index == 0 {
            println!("12 Sony and Canon exports {:?}", start.elapsed());
        }
    }
    println!("30 exports {:?} {folder:?}", start.elapsed());
}

#[test]
fn export_detail_families() {
    let Some(root) = std::env::var_os("GRAINSTRIDE_DETAIL_BATCH").map(PathBuf::from) else {
        return;
    };
    let folder = root.join(format!("FastBridge-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let token = speed::Cancel::default();
    let start = std::time::Instant::now();
    let mut tasks = Vec::new();
    for ext in ["ARW", "CR2", "DNG", "NEF", "ORF"] {
        for case in ["Chroma", "Luma", "Neutral", "Sharpen"] {
            let path = root.join(format!("{ext}_{case}.{ext}"));
            let mut r = Recipe::default();
            match case {
                "Chroma" => r.chroma = 50.,
                "Luma" => r.luminance = 50.,
                "Sharpen" => r.sharpening = 80.,
                _ => {}
            }

            tasks.push(Batch::benchmark_fixture(folder.clone(), path, r));
        }
    }
    Batch::benchmark_group(&tasks, &token);
    println!("20 exports {:?} {folder:?}", start.elapsed());
}

#[derive(Clone, PartialEq)]
struct PlanKey {
    workflow: Vec<Defaults>,
    range: (usize, usize),
    folder: PathBuf,
    custom: String,
    selection: bool,
    settings: Defaults,
}
struct Review {
    key: PlanKey,
    rx: mpsc::Receiver<(Vec<String>, usize)>,
    rows: Option<(Vec<String>, usize)>,
}
impl Review {
    fn new(key: PlanKey, files: Vec<PathBuf>, dialog: &Dialog) -> Result<Self> {
        // Only copy settings and cheap handles. Naming large batches belongs on the worker.
        let pending: Vec<_> = dialog
            .running
            .iter()
            .map(|r| r.batch.as_ref())
            .chain(&dialog.queue)
            .filter(|b| b.pdf.is_none() && b.folder == key.folder)
            .map(|b| (b.files.clone(), b.prefs.clone(), b.custom.clone()))
            .collect();
        let (tx, rx) = mpsc::channel();
        let work = key.clone();
        std::thread::Builder::new()
            .name("export-plan".into())
            .spawn(move || {
                let mut names = std::collections::HashSet::new();
                let mut conflicts = 0;
                let mut rows = Vec::new();
                let jobs = if work.workflow.is_empty() {
                    std::slice::from_ref(&work.settings)
                } else {
                    &work.workflow[..]
                };
                let mut reserved = std::collections::HashSet::new();
                if !pending.is_empty() {
                    let mut candidates = std::collections::HashSet::new();
                    for settings in jobs {
                        for (i, p) in files.iter().enumerate() {
                            if let Ok(dest) = settings.target(p, &work.folder, &work.custom, i) {
                                candidates.insert(name(&dest).to_lowercase());
                            }
                        }
                    }
                    for (photos, settings, custom) in pending {
                        for (i, p) in photos.iter().enumerate() {
                            if let Ok(dest) = settings.target(p, &work.folder, &custom, i)
                                && let Some(candidate) =
                                    candidates.take(&name(&dest).to_lowercase())
                            {
                                reserved.insert(candidate);
                            }
                            if candidates.is_empty() {
                                break;
                            }
                        }
                    }
                }
                for settings in jobs {
                    for (index, file) in files.iter().enumerate() {
                        let dest = settings.target(file, &work.folder, &work.custom, index);
                        let target = match dest {
                            Ok(p) => {
                                let duplicate = !names.insert(name(&p).to_lowercase());
                                let reason = if duplicate {
                                    Some("duplicate")
                                } else if reserved.contains(&name(&p).to_lowercase()) {
                                    Some("running or queued")
                                } else {
                                    match p.try_exists() {
                                        Ok(false) => None,
                                        Ok(true) => Some("exists"),
                                        Err(_) => Some("inaccessible"),
                                    }
                                };
                                if let Some(reason) = reason {
                                    conflicts += 1;
                                    format!("{}  ({reason})", name(&p))
                                } else {
                                    name(&p)
                                }
                            }
                            Err(e) => {
                                conflicts += 1;
                                e
                            }
                        };
                        let policy = match Fields::read(file, settings) {
                            Ok(fields) => {
                                let selected = ["Copyright", "Artist", "Make", "Model"]
                                    .into_iter()
                                    .zip(fields.0)
                                    .filter(|(_, v)| !v.is_empty())
                                    .map(|(k, v)| format!("{k} = {v}"))
                                    .collect::<Vec<_>>();
                                if selected.is_empty() {
                                    "No EXIF".into()
                                } else {
                                    selected.join(" • ")
                                }
                            }
                            Err(e) => {
                                conflicts += 1;
                                format!("Metadata unavailable • {e}")
                            }
                        };
                        rows.push(format!("{} → {target} • {policy}", name(file)));
                    }
                }
                let _ = tx.send((rows, conflicts));
            })
            .map_err(err)?;
        Ok(Self {
            key,
            rx,
            rows: None,
        })
    }
}
type Presets = BTreeMap<String, Defaults>;
#[derive(Default)]
pub struct Dialog {
    background_exports: background::Exports,
    view: views::View,
    studio: Option<Box<studio::Studio>>,
    resumed_sources: bool,
    imported_sources: Option<studio::Receipts>,
    import_review: bool,
    pub(crate) project_unrated: bool,
    pub(crate) client_favourites: bool,
    project_versions: BTreeMap<usize, String>,
    project_copy_checks: BTreeMap<usize, crate::deliver::CopyCheck>,
    local: Option<Arc<Vec<PathBuf>>>,
    scanning: Option<mpsc::Receiver<Result<Vec<PathBuf>>>>,
    workflows: workflows::Workflows,
    allow_background: bool,
    range: (usize, usize),
    sheet_job: Option<sheet::Job>,
    queue: std::collections::VecDeque<Batch>,
    configuring: bool,
    failures: Vec<(Arc<Batch>, Vec<usize>)>,
    history: Vec<String>,
    visible: bool,
    init: bool,
    settings: Defaults,
    folder: PathBuf,
    custom: String,
    selection: bool,
    same: bool,
    presets: Presets,
    label: String,
    notice: String,
    issues: Vec<String>,
    running: Option<Running>,
    workflow_parallel: bool,
    secondary: Option<Running>,
    hidden_job: bool,
    retry: Option<(Arc<Batch>, Vec<usize>)>,
    plan: Option<Review>,
    last: Option<PathBuf>,
}
impl Dialog {
    pub(crate) fn workflow_versions(&self) -> &BTreeMap<usize, String> {
        &self.project_versions
    }

    // Slots follow the Deliver project order, including working edits.
    // Two rows may deliberately use the same path with different versions.
    pub(crate) fn set_project_copies(
        &mut self,
        rows: Vec<Option<(String, Option<crate::deliver::CopyCheck>)>>,
    ) {
        self.project_versions.clear();
        self.project_copy_checks.clear();
        for (index, row) in rows.into_iter().enumerate() {
            if let Some((name, check)) = row {
                self.project_versions.insert(index, name);
                if let Some(check) = check {
                    self.project_copy_checks.insert(index, check);
                }
            }
        }
    }

    pub(crate) fn open_version(&mut self, prefs: &Defaults, file: &Path, name: &str, print: bool) {
        self.open(prefs);
        if print {
            self.settings = Defaults {
                format: Format::Tiff,
                suffix: "-print".into(),
                ..Default::default()
            };
        }
        let title: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || matches!(c, '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.custom = format!(
            "{}-{title}",
            file.file_stem().unwrap_or_default().to_string_lossy()
        );
        self.notice = format!("Named version · {name}");
    }

    pub fn visible(&self) -> bool {
        self.visible
    }
    pub fn busy(&self) -> bool {
        self.running.is_some() || self.secondary.is_some() || self.sheet_job.is_some()
    }
    pub(crate) fn open_selection(&mut self, prefs: &Defaults, multiple: bool) {
        self.open_browser(prefs);
        self.selection = multiple;
    }
    pub fn open_browser(&mut self, prefs: &Defaults) {
        self.open(prefs);
        self.allow_background = true;
    }
    pub fn open(&mut self, prefs: &Defaults) {
        if self.busy() {
            return;
        }
        self.resumed_sources = false;
        self.imported_sources = None;
        self.import_review = false;
        self.client_favourites = false;
        self.project_unrated = false;
        self.project_versions.clear();
        self.project_copy_checks.clear();
        self.local = None;
        self.scanning = None;
        self.workflows = Default::default();
        self.visible = true;
        self.allow_background = false;
        self.configuring = false;
        // Keep recent session results for Workflow's History view, without
        // storing filenames or destinations in a named view.
        self.history.drain(..self.history.len().saturating_sub(128));
        self.failures.clear();
        self.init = true;
        self.retry = None;
        self.plan = None;
        self.hidden_job = false;
        self.last = None;
        self.settings = prefs.clone();
        self.label.clear();
        self.custom.clear();
        self.selection = false;
        self.range = (1, usize::MAX);
        self.same = false;
        self.issues.clear();
        self.notice.clear();
        match desk::db().and_then(|db| desk::get::<Presets>(&db, "output08")) {
            Ok(list) => self.presets = list,
            Err(e) => self.notice = e,
        }
    }
    fn presets(&mut self, ui: &mut egui::Ui) {
        let builtins = [
            ("JPEG", Defaults::default()),
            (
                "Web 2048",
                Defaults {
                    resize: true,
                    quality: 84,
                    suffix: "-web".into(),
                    ..Default::default()
                },
            ),
            (
                "WebP 1600",
                Defaults {
                    format: Format::Webp,
                    resize: true,
                    edge: 1600,
                    suffix: "-web".into(),
                    ..Default::default()
                },
            ),
            (
                "Print TIFF",
                Defaults {
                    format: Format::Tiff,
                    suffix: "-print".into(),
                    ..Default::default()
                },
            ),
        ];
        let selected = self
            .presets
            .iter()
            .find(|(_, p)| **p == self.settings)
            .map(|(k, _)| k.as_str())
            .or_else(|| {
                builtins
                    .iter()
                    .find(|(_, p)| *p == self.settings)
                    .map(|(k, _)| *k)
            })
            .unwrap_or("Custom")
            .to_owned();
        ui.horizontal_wrapped(|ui| {
            ui.label("Workflow / preset").on_hover_text("Save the rename template, metadata policy, watermark and output settings together. Choose a destination separately each time.");
            egui::ComboBox::from_id_salt("save-options-presets")
                .selected_text(selected)
                .width(186.)
                .show_ui(ui, |ui| {
                    for (title, preset) in builtins {
                        if ui
                            .selectable_label(preset == self.settings, title)
                            .clicked()
                        {
                            self.settings = preset;
                            self.label.clear();
                        }
                    }
                    if !self.presets.is_empty() {
                        ui.separator();
                        ui.weak("My presets");
                        for (label, preset) in &self.presets {
                            if ui
                                .selectable_label(*preset == self.settings, label)
                                .clicked()
                            {
                                self.label = label.clone();
                                self.settings = preset.clone();
                            }
                        }
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut self.label)
                    .desired_width(117.)
                    .hint_text("Preset name")
                    .char_limit(40),
            );
            let label = self.label.trim();
            let exists = self.presets.contains_key(label);
            if ui
                .add_enabled(
                    !label.is_empty(),
                    egui::Button::new(if exists {
                        "Update preset"
                    } else {
                        "Save preset"
                    }),
                )
                .clicked()
            {
                let mut list = self.presets.clone();
                list.insert(label.into(), self.settings.clone());
                match desk::db().and_then(|db| desk::put(&db, "output08", &list)) {
                    Ok(()) => {
                        self.presets = list;
                        self.notice = format!("Saved preset {label}");
                    }
                    Err(e) => self.notice = e,
                }
            }
        });
    }
    fn options(&mut self, ui: &mut egui::Ui, file: &Path, others: &[PathBuf]) {
        section(ui, "Destination", |ui| {
            if !others.is_empty() {
                ui.checkbox(
                    &mut self.selection,
                    format!("Export from {} selected photos", others.len() + 1),
                );
                if self.selection {
                    let n = others.len() + 1;
                    self.range.0 = self.range.0.clamp(1, n);
                    self.range.1 = self.range.1.clamp(self.range.0, n);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Range");
                        ui.add(egui::DragValue::new(&mut self.range.0).range(1..=self.range.1));
                        ui.label("through");
                        ui.add(egui::DragValue::new(&mut self.range.1).range(self.range.0..=n));
                        if ui.button("All").clicked() {
                            self.range = (1, n);
                        }
                    });
                    if self.local.is_none() {
                        ui.small(
                            "Active photo first, then the remaining selection in export order.",
                        );
                        ui.checkbox(
                            &mut self.same,
                            "Use the active photo’s adjustments on every copy",
                        );
                        if !self.same {
                            ui.small("Other photos use their own saved settings.");
                        }
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                let parent = file.parent().unwrap_or(Path::new("."));
                let mut same_location = self.folder == parent;
                let was_same = same_location;
                choice(
                    ui,
                    "destination",
                    &mut same_location,
                    &[
                        (true, "First photo’s folder"),
                        (false, "Save in New Location"),
                    ],
                    175.,
                );
                if same_location && !was_same {
                    self.folder = parent.to_owned();
                }
                if (ui.button("Select Folder…").clicked() || (!same_location && was_same))
                    && let Some(path) = rfd::FileDialog::new()
                        .set_directory(&self.folder)
                        .pick_folder()
                {
                    self.folder = path;
                }
            });
            let path = self.folder.display().to_string();
            ui.add(egui::Label::new(&path).selectable(true).wrap());
            self.review(ui, file, others);
        });
        section(ui, "File Naming", |ui| {
            self.settings.sequence_controls(ui);
            if !self.selection && self.settings.numbering != Numbering::Serial {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Base name");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.custom)
                            .char_limit(165)
                            .hint_text("Original filename"),
                    );
                });
            }
            match self.preview(if self.selection && self.range.0 > 1 {
                others.get(self.range.0 - 2).map_or(file, PathBuf::as_path)
            } else {
                file
            }) {
                Ok(p) => {
                    let example = format!("Example   {}", name(&p));
                    ui.add(egui::Label::new(Text::new(&example).color(accent())).truncate())
                        .on_hover_text(example);
                }
                Err(e) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
            }
        });
        let p = &mut self.settings;
        section(ui, "Format", |ui| {
            p.white_control(ui);
            ui.horizontal_wrapped(|ui| {
                choice(
                    ui,
                    "format",
                    &mut p.format,
                    &[
                        (Format::Jpeg, "JPEG"),
                        (Format::Webp, "WebP"),
                        (Format::Png, "PNG"),
                        (Format::Tiff, "TIFF"),
                    ],
                    110.,
                );
                if p.format == Format::Jpeg {
                    ui.label("Quality");
                    ui.add(egui::Slider::new(&mut p.quality, 1..=100));
                    ui.small(match p.quality {
                        0..=39 => "Low",
                        40..=69 => "Medium",
                        70..=89 => "High",
                        _ => "Maximum",
                    });
                } else {
                    ui.small("Lossless");
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Metadata");
                choice(
                    ui,
                    "metadata",
                    &mut p.keep,
                    &[
                        (Keep::None, "None"),
                        (Keep::Copyright, "Copyright"),
                        (Keep::Selected, "Custom EXIF"),
                    ],
                    198.,
                );
                if p.keep == Keep::Selected {
                    ui.checkbox(&mut p.copyright, "Copyright");
                    for (f, n) in p.fields.iter_mut().zip(["Artist", "Make", "Model"]) {
                        ui.checkbox(f, n);
                    }
                }
            });
            if p.keep != Keep::None {
                ui.small("Available ASCII fields only. Location, serial number and capture time are excluded. Leave overrides blank to retain existing credits.");
                if p.keep == Keep::Copyright || p.copyright {
                    ui.add(
                        egui::TextEdit::singleline(&mut p.override_credits[0])
                            .hint_text("Override copyright on copies"),
                    );
                }
                if p.keep == Keep::Selected && p.fields[0] {
                    ui.add(
                        egui::TextEdit::singleline(&mut p.override_credits[1])
                            .hint_text("Override artist on copies"),
                    );
                }
            }
        });
        section(ui, "Color Space", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Space");
                choice(
                    ui,
                    "space",
                    &mut p.space,
                    &[colour::Space::Srgb, colour::Space::P3, colour::Space::Adobe]
                        .map(|s| (s, s.name())),
                    145.,
                );
                ui.label("Depth");
                ui.label(p.format.depth())
                    .on_hover_text("Set by the output format");
                ui.small("Embedded ICC");
            });
        });
        section(ui, "Image Sizing", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut p.resize, "Resize to Fit");
                ui.add_enabled_ui(p.resize, |ui| {
                    ui.label("Long Edge");
                    ui.add(
                        egui::DragValue::new(&mut p.edge)
                            .range(32..=32000)
                            .speed(10.)
                            .suffix(" px"),
                    );
                });
                ui.small(if p.resize {
                    "Never enlarge"
                } else {
                    "Full size after crop"
                });
            });
            if matches!(p.format, Format::Tiff | Format::Jpeg) {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Resolution");
                    ui.add(
                        egui::DragValue::new(&mut p.ppi)
                            .range(1..=2400)
                            .suffix(" pixels/inch"),
                    );
                });
            }
        });
        section(ui, "Output Sharpening", |ui| p.sharpening(ui));
        ui.collapsing("Watermark", |ui| p.watermark.ui(ui));
    }
    fn job_files(&self, file: &Path, others: &[PathBuf]) -> Vec<PathBuf> {
        if !self.selection {
            return vec![file.to_owned()];
        }
        let first = self.range.0.saturating_sub(1).min(others.len());
        let end = self.range.1.clamp(first + 1, others.len() + 1);
        std::iter::once(file.to_owned())
            .chain(others.iter().cloned())
            .skip(first)
            .take(end - first)
            .collect()
    }
    fn preview(&self, file: &Path) -> Result<PathBuf> {
        self.settings.target(
            file,
            &self.folder,
            if self.selection { "" } else { &self.custom },
            0,
        )
    }
    pub fn foreground(&mut self) {
        self.resumed_sources |= self.hidden_job;
        self.hidden_job = false;
        self.visible = true;
    }
    pub fn background(&mut self, ctx: &egui::Context, status: &mut String) {
        if !self.hidden_job {
            return;
        }
        self.poll(ctx, status);
        if self.visible {
            return;
        }
        egui::Area::new("Export queue".into())
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-20., -40.))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let txt = if let Some(job) = self.running.as_ref() {
                            let p = job.progress.lock().unwrap_or_else(|e| e.into_inner());
                            format!("Exporting {} / {}", p.done + p.errors, p.total)
                        } else {
                            "Export results".to_owned()
                        };
                        if ui.button(txt).clicked() {
                            self.visible = true;
                            self.hidden_job = false;
                        }
                        if !self.busy() && ui.button("Dismiss").clicked() {
                            self.hidden_job = false;
                            self.release_inputs();
                        }
                    });
                });
            });
        ctx.request_repaint_after(Duration::from_millis(180));
    }
    pub fn retained(&self) -> bool {
        self.visible || self.hidden_job
    }
    fn review(&mut self, ui: &mut egui::Ui, file: &Path, others: &[PathBuf]) {
        let key = PlanKey {
            workflow: vec![],
            range: self.range,
            folder: self.folder.clone(),
            custom: if self.selection {
                String::new()
            } else {
                self.custom.clone()
            },
            selection: self.selection,
            settings: self.settings.clone(),
        };
        if self.plan.as_ref().is_some_and(|p| p.key != key) {
            self.plan = None;
        }
        if ui
            .button("Dry run • names, conflicts and metadata…")
            .clicked()
        {
            let files = self.job_files(file, others);
            match Review::new(key, files, self) {
                Ok(p) => self.plan = Some(p),
                Err(e) => self.notice = e,
            }
        }
        if let Some(p) = &mut self.plan {
            if p.rows.is_none() {
                p.rows = p.rx.try_recv().ok();
            }
            if let Some((rows, n)) = &p.rows {
                ui.small(format!(
                    "{} planned · {n} conflicts · Rechecked on write",
                    rows.len()
                ));
                egui::ScrollArea::vertical()
                    .id_salt("review-names")
                    .max_height(105.)
                    .show_rows(ui, 18., rows.len(), |ui, range| {
                        for row in &rows[range] {
                            ui.add(egui::Label::new(row).truncate()).on_hover_text(row);
                        }
                    });
            } else {
                ui.spinner();
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        }
    }
    fn poll(&mut self, ctx: &egui::Context, status: &mut String) {
        if self.busy() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let mut finished = false;
        for secondary in [false, true] {
            let slot = if secondary {
                &mut self.secondary
            } else {
                &mut self.running
            };
            if !slot.as_ref().is_some_and(|job| job.thread.is_finished()) {
                continue;
            }
            let job = slot.take().unwrap();
            finished = true;
            let cancelled = speed::cancelled(&job.cancel);
            let final_state = job
                .progress
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(prev) = self.retry.take() {
                self.failures.push(prev);
            }
            let unfinished: Vec<_> = final_state
                .unfinished
                .iter()
                .enumerate()
                .filter_map(|(i, &pending)| pending.then_some(i))
                .collect();
            self.retry = (!unfinished.is_empty()).then(|| (job.batch.clone(), unfinished));
            self.last = final_state.last.clone().or(self.last.take());
            self.plan = None;
            self.workflows.preview = None;
            self.notice = final_state.summary(cancelled);
            self.issues.extend(final_state.issues);
            if !cancelled && final_state.done + final_state.errors < final_state.total {
                self.notice
                    .push_str(" • Export worker stopped unexpectedly");
            }
            status.clone_from(&self.notice);
            self.history
                .push(format!("{} • {}", job.batch.folder.display(), self.notice));
            if self.retry.is_none() {
                self.retry = self.failures.pop();
            }
        }
        if self.running.is_none() {
            self.running = self.secondary.take();
        }
        while let Some(batch) = self.queue.front() {
            let concurrent = self.running.is_some();
            if concurrent
                && (!self.workflow_parallel
                    || self.secondary.is_some()
                    || SERIAL_EXPORTS.load(std::sync::atomic::Ordering::Relaxed)
                    || self.running.as_ref().unwrap().parallel
                    || self.running.as_ref().unwrap().pause.load(std::sync::atomic::Ordering::Relaxed)
                    || !independent_batches(&self.running.as_ref().unwrap().batch, batch))
            {
                break;
            }
            let batch = Arc::new(self.queue.pop_front().unwrap());
            let tasks: Vec<_> = (0..batch.task_count()).collect();
            let parallel = !self.workflow_parallel || (!concurrent &&
                (SERIAL_EXPORTS.load(std::sync::atomic::Ordering::Relaxed)
                || !self.queue.front().is_some_and(|next| independent_batches(&batch, next))));
            match batch.clone().run_with_schedule(ctx.clone(), tasks.clone(), parallel) {
                Ok(job) => {
                    if concurrent {
                        self.secondary = Some(job);
                    } else {
                        self.running = Some(job);
                    }
                }
                Err(e) => {
                    self.history
                        .push(format!("{} • {e}", batch.folder.display()));
                    if let Some(prev) = self.retry.replace((batch, tasks)) {
                        self.failures.push(prev);
                    }
                }
            }
        }
        if finished && self.running.is_none() && self.secondary.is_none() && self.queue.is_empty() {
            self.configuring = false;
            self.workflow_parallel = false;
        }
    }

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        file: &Path,
        others: &[PathBuf],
        recipe: Recipe,
        status: &mut String,
        original: Option<&Arc<Linear>>,
    ) {
        if !self.visible {
            return;
        }
        if self.init {
            self.init = false;
            if self.folder.as_os_str().is_empty() {
                self.folder = file.parent().unwrap_or(Path::new(".")).to_path_buf();
            }
        }
        self.poll(ctx, status);
        let modal = egui::Modal::new("grainstride-output".into()).show(ctx, |ui| {
            crate::camera::reserve_scrollbar(ui);
            ui.set_width((ctx.screen_rect().width() - 60.).clamp(220., 735.));
            ui.horizontal_wrapped(|ui| {
                ui.heading("Save Options");
                ui.small(format!(
                    "Export   ·   {} selected",
                    self.local.as_ref().map_or(1 + others.len(), |v| v.len())
                ));
            });
            ui.separator();
            if let Some(sheet) = &self.sheet_job {
                ui.spinner();
                ui.label("Building contact sheet…");
                if ui.button("Stop PDF").clicked() {
                    speed::stop(&sheet.cancel);
                }
                let result = match sheet.rx.try_recv() {
                    Ok(r) => r,
                    Err(mpsc::TryRecvError::Disconnected) => Err("PDF worker ended".into()),
                    Err(mpsc::TryRecvError::Empty) => {
                        ctx.request_repaint_after(Duration::from_millis(100));
                        return;
                    }
                };
                self.sheet_job = None;
                match result {
                    Ok(p) => {
                        self.notice = format!("Created {}", p.display());
                        self.last = Some(p);
                    }
                    Err(e) => self.notice = e,
                }
                return;
            }
            if let Some(job) = self.running.as_ref() {
                let p = job
                    .progress
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                ui.label(p.active);
                ui.label(format!(
                    "{} queued • {}",
                    self.queue.len(),
                    job.batch.folder.display()
                ));
                ui.horizontal_wrapped(|ui| {
                    let paused = job.pause.load(std::sync::atomic::Ordering::Relaxed);
                    if ui
                        .button(if paused {
                            "Resume"
                        } else {
                            "Pause after active files"
                        })
                        .clicked()
                    {
                        job.pause
                            .store(!paused, std::sync::atomic::Ordering::Relaxed);
                    }
                    if self.project_versions.is_empty()
                        && ui
                            .button(if self.configuring {
                                "Hide options"
                            } else {
                                "Add export job…"
                            })
                            .clicked()
                    {
                        self.configuring = !self.configuring;
                    }
                    if !self.queue.is_empty() && ui.button("Clear waiting jobs").clicked() {
                        self.queue.clear();
                        self.plan = None;
                        self.workflows.preview = None;
                    }
                });
                if self.allow_background && ui.button("Continue browsing").clicked() {
                    self.visible = false;
                    self.hidden_job = true;
                }
                ui.add(
                    egui::ProgressBar::new((p.done + p.errors) as f32 / p.total as f32).text(
                        format!(
                            "{} of {}   •   {} failed",
                            p.done + p.errors,
                            p.total,
                            p.errors
                        ),
                    ),
                );
                if speed::cancelled(&job.cancel) {
                    ui.weak("Stopping after the current operation…");
                } else if ui.button("Stop current job").clicked() {
                    speed::stop(&job.cancel);
                }
                if let Some(other) = &self.secondary {
                    let p = other.progress.lock().unwrap_or_else(|e| e.into_inner());
                    ui.add(
                        egui::ProgressBar::new((p.done + p.errors) as f32 / p.total.max(1) as f32)
                            .text(format!(
                                "{} of {} • {} failed • {}",
                                p.done + p.errors,
                                p.total,
                                p.errors,
                                p.active
                            )),
                    );
                    if ui.button("Stop other job").clicked() {
                        speed::stop(&other.cancel);
                    }
                }
                self.waiting_ui(ui);
                ctx.request_repaint_after(Duration::from_millis(100));
                if !self.configuring {
                    return;
                }
            }
            // The background queue can reopen in Save Options while browsing.
            // Keep retry controls, but never start a fresh direct export that
            // would silently replace the reviewed copies with working edits.
            let project_queue = !self.project_versions.is_empty();
            if !project_queue && !self.sources_ui(ui) {
                return;
            }
            let active_file = file;
            let local = self.local.clone();
            let (file, others) = local
                .as_ref()
                .map_or((file, others), |files| (files[0].as_path(), &files[1..]));
            let wide = ui.available_width() >= 645.;
            let mut save = false;
            let mut close = false;
            let mut workflow = None;
            let mut form = |ui: &mut egui::Ui, dialog: &mut Self| {
                if project_queue {
                    ui.label(
                        "Virtual copy results. Open the project in Workflow for another export.",
                    );
                } else {
                    dialog.presets(ui);
                }
                egui::ScrollArea::vertical()
                    .id_salt("save-options-form")
                    .max_height(
                        (ctx.screen_rect().height()
                            - if dialog.busy() {
                                452.
                            } else if wide {
                                267.
                            } else {
                                337.
                            })
                        .clamp(100., 900.),
                    )
                    .show(ui, |ui| {
                        if !project_queue {
                            workflow = dialog.workflow_ui(ui, file, others);
                            dialog.options(ui, file, others);
                            dialog.sheet_options(
                                ui,
                                file,
                                others,
                                local.is_none().then_some(&recipe),
                            );
                        }
                        if !dialog.history.is_empty() {
                            ui.collapsing("Queue history", |ui| {
                                for row in &dialog.history {
                                    ui.label(row);
                                }
                            });
                        }
                        for e in &dialog.issues {
                            ui.colored_label(ui.visuals().error_fg_color, e);
                        }
                    });
                ui.separator();
                ui.small(dialog.settings.summary());
                ui.small("Existing files are skipped. Saved edits and originals stay unchanged.");
                if !dialog.notice.is_empty() {
                    ui.add(egui::Label::new(&dialog.notice).truncate())
                        .on_hover_text(&dialog.notice);
                }
                ui.horizontal_wrapped(|ui| {
                    if let Some(dest) = &dialog.last
                        && ui.button("Show exported file in folder").clicked()
                        && let Err(e) = crate::context::reveal(dest)
                    {
                        dialog.notice = e.to_string();
                    }
                    if !dialog.busy()
                        && !dialog.failures.is_empty()
                        && ui.button("Next failed job").clicked()
                        && let Some(prev) = dialog.retry.take()
                    {
                        dialog.failures.push(prev);
                        dialog.retry = Some(dialog.failures.remove(0));
                    }
                    if !dialog.busy()
                        && let Some((batch, failed)) = &dialog.retry
                        && ui
                            .button(format!(
                                "Retry {} unfinished • {}",
                                failed.len(),
                                batch.folder.display()
                            ))
                            .clicked()
                    {
                        match batch.clone().run(ctx.clone(), failed.clone()) {
                            Ok(job) => {
                                dialog.running = Some(job);
                                dialog.retry = None;
                                dialog.issues.clear();
                            }
                            Err(e) => dialog.notice = e,
                        }
                    }
                });
            };
            let mut actions = |ui: &mut egui::Ui, dialog: &Self| {
                let title = if dialog.busy() {
                    "Queue".to_owned()
                } else if dialog.selection {
                    format!(
                        "Save {}",
                        dialog
                            .range
                            .1
                            .saturating_sub(dialog.range.0)
                            .saturating_add(1)
                            .min(others.len() + 1)
                    )
                } else {
                    "Save".into()
                };
                save = ui
                    .add_enabled(
                        !project_queue
                            && dialog.preview(file).is_ok()
                            && dialog.sheet_job.is_none()
                            && dialog.queue.len() < 32,
                        egui::Button::new(Text::new(title).strong().color(bg()))
                            .fill(accent())
                            .corner_radius(15.)
                            .min_size(egui::vec2(91., 28.)),
                    )
                    .on_hover_text("Export copies using these settings")
                    .clicked();
                close = ui
                    .add(
                        egui::Button::new(if dialog.last.is_some() {
                            "Close"
                        } else {
                            "Cancel"
                        })
                        .corner_radius(15.)
                        .min_size(egui::vec2(91., 28.)),
                    )
                    .clicked();
            };
            if wide {
                ui.horizontal_top(|ui| {
                    let width = ui.available_width() - 112.;
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        form(ui, self);
                    });
                    ui.add_space(4.);
                    ui.allocate_ui_with_layout(
                        egui::vec2(94., 70.),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            ui.add_space(1.);
                            actions(ui, self);
                        },
                    );
                });
            } else {
                form(ui, self);
                ui.horizontal(|ui| actions(ui, self));
            }
            if close && self.busy() {
                self.configuring = false;
            }
            if close && !self.busy() {
                self.visible = false;
            }
            if save || workflow.is_some() {
                let files: Arc<[PathBuf]> = self.job_files(file, others).into();
                let active = self.local.is_none() && files[0] == active_file;
                let recipe = self.edits(&files[0], active_file, recipe);
                let same = self.local.is_none() && self.same;
                if self.busy() && self.queue.len() + workflow.as_ref().map_or(1, Vec::len) > 32 {
                    self.notice = "Not enough queue space for this workflow. No jobs added.".into();
                    return;
                }
                self.notice.clear();
                self.issues.clear();
                let mut next = Vec::new();
                let chained = workflow.is_some();
                let first_job = if let Some(mut jobs) = workflow {
                    for prefs in jobs.drain(1..) {
                        next.push(Batch {
                            schedule_folder: None,
                            placement: None,
                            copies: None,
                            sync: None,
                            adjust: Default::default(),
                            pdf: None,
                            files: files.clone(),
                            recipe: recipe.clone(),
                            same,
                            source: None,
                            folder: self.folder.clone(),
                            custom: String::new(),
                            prefs,
                        });
                    }
                    jobs.remove(0)
                } else {
                    self.settings.clone()
                };
                let batch = Batch {
                    schedule_folder: None,
                    placement: None,
                    copies: None,
                    sync: None,
                    adjust: Default::default(),
                    pdf: None,
                    files,
                    recipe,
                    same,
                    source: if self.busy() || !active {
                        None
                    } else {
                        original.cloned()
                    },
                    folder: self.folder.clone(),
                    custom: if self.selection || chained {
                        String::new()
                    } else {
                        self.custom.clone()
                    },
                    prefs: first_job,
                };
                self.plan = None;
                self.workflows.preview = None;
                if self.busy() {
                    self.queue.push_back(batch);
                    self.queue.extend(next);
                    self.configuring = false;
                    return;
                }
                if let Some(prev) = self.retry.take() {
                    self.failures.push(prev);
                }
                if let Some(pool) = background::pool(ctx) {
                    match pool.submit(batch, next) {
                        Ok(()) => {
                            self.visible = false;
                            *status = "Export added to Jobs".into();
                        }
                        Err(message) => self.notice = message,
                    }
                    return;
                }
                match batch.start(ctx.clone()) {
                    Ok(running) => {
                        self.running = Some(running);
                        self.queue.extend(next);
                    }
                    Err(e) => self.notice = e,
                }
            }
        });
        if !self.busy() && modal.should_close() {
            self.visible = false;
        }
        if !self.retained() {
            self.release_inputs();
        }
    }
    fn release_inputs(&mut self) {
        self.imported_sources = None;
        self.import_review = false;
        self.client_favourites = false;
        self.project_versions.clear();
        self.project_copy_checks.clear();
        self.retry = None;
        self.failures.clear();
        self.plan = None;
        self.workflows.preview = None;
        self.local = None;
        self.scanning = None;
    }
}

#[test]
fn queued_collision_keeps_later_jobs_and_retry() {
    let root = std::env::temp_dir().join(format!(
        "grainstride-queue-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&root).unwrap();
    let file = root.join("sample.png");
    image::RgbImage::from_pixel(100, 50, image::Rgb([120, 30, 90]))
        .save(&file)
        .unwrap();
    let existing = root.join("sample-edited.jpg");
    fs::write(&existing, b"previous").unwrap();
    let batch = |suffix: &str| {
        let mut b = Batch::benchmark_fixture(root.clone(), file.clone(), Recipe::default());
        b.prefs.suffix = suffix.into();
        b
    };
    let ctx = egui::Context::default();
    let mut dialog = Dialog {
        running: Some(batch("-edited").start(ctx.clone()).unwrap()),
        queue: [batch("-edited"), batch("-web")].into(),
        ..Default::default()
    };
    let deadline = Instant::now() + Duration::from_secs(8);
    while dialog.busy() {
        assert!(Instant::now() < deadline);
        dialog.poll(&ctx, &mut String::new());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(dialog.history.len(), 3);
    assert_eq!(dialog.failures.len(), 1);
    assert_eq!(dialog.retry.unwrap().1, vec![0]);
    assert_eq!(fs::read(&existing).unwrap(), b"previous");
    let web = root.join("sample-web.jpg");
    assert!(web.is_file());
    for p in [web, existing, file] {
        fs::remove_file(p).unwrap();
    }
    fs::remove_dir(root).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_jobs() {
        let files = [PathBuf::from("B"), PathBuf::from("C")];
        let d = Dialog {
            selection: true,
            range: (2, 3),
            ..Default::default()
        };
        assert_eq!(d.job_files(Path::new("A"), &files), files);
    }
    #[test]
    fn export_targets_and_defaults() {
        let src = Path::new("source.NEF");
        let p = Defaults::default();
        assert_eq!(
            p.target(src, Path::new("dest"), "", 0).unwrap(),
            Path::new("dest/source-edited.jpg")
        );
        assert!(p.target(src, Path::new("dest"), "../other", 0).is_err());
        let p = Defaults {
            suffix: "".into(),
            ..p
        };
        assert!(p.target(src, Path::new("dest"), "NUL", 0).is_err());
        let encoded = serde_json::to_string(&p).unwrap();
        assert_eq!(p, serde_json::from_str(&encoded).unwrap());
    }
    #[test]
    fn legacy_presets_and_numbered_templates() {
        let mut p: Defaults = serde_json::from_str(r#"{"format":"Jpeg","suffix":"-web"}"#).unwrap();
        let file = Path::new("IMG.NEF");
        let folder = Path::new("out");
        assert_eq!(
            p.target(file, folder, "", 8).unwrap(),
            folder.join("IMG-web.jpg")
        );
        assert_eq!(p.strength, Strength::Standard);
        p.numbering = Numbering::Append;
        p.start = 42;
        p.uppercase = true;
        p.prefix = "Europe-".into();
        assert_eq!(
            p.target(file, folder, "", 3).unwrap(),
            folder.join("Europe-IMG-0045-web.JPG")
        );
        p.numbering = Numbering::Serial;
        assert_eq!(
            p.target(file, folder, "ignored", 3).unwrap(),
            folder.join("Europe-0045-web.JPG")
        );
        p.prefix = "../".into();
        assert!(p.target(file, folder, "", 3).is_err());
    }
    #[test]
    fn explicit_credit_removal_wins_over_embedded_exif() {
        let mut fields = Fields([
            "copyright".into(),
            "artist".into(),
            String::new(),
            String::new(),
        ]);
        let mut prefs = Defaults {
            keep: Keep::Selected,
            copyright: true,
            ..Default::default()
        };
        prefs.fields[0] = true;
        fields
            .apply_credits(&prefs, [Some(String::new()), None])
            .unwrap();
        assert_eq!(fields.0[1], "artist");
        let packet = exif::Reader::new()
            .read_raw(fields.exif().unwrap())
            .unwrap();
        assert!(
            packet
                .get_field(exif::Tag::Copyright, exif::In::PRIMARY)
                .is_none()
        );
        fields
            .apply_credits(&prefs, [None, Some(String::new())])
            .unwrap();
        assert!(fields.exif().unwrap().is_empty());
        prefs.override_credits[0] = "Studio".into();
        fields
            .apply_credits(&prefs, [Some(String::new()), None])
            .unwrap();
        assert_eq!(fields.0[0], "Studio");
    }
    #[test]
    fn whitelisted_export_metadata() {
        let fields = Fields([
            "(c) Author".into(),
            "Studio".into(),
            "Maker".into(),
            "Model".into(),
        ]);
        let exif = exif::Reader::new()
            .read_raw(fields.exif().unwrap())
            .unwrap();
        assert!(
            exif.get_field(exif::Tag::Copyright, exif::In::PRIMARY)
                .is_some()
        );
        assert!(
            exif.get_field(exif::Tag::GPSLatitude, exif::In::PRIMARY)
                .is_none()
        );
        assert_eq!(exif.fields().count(), 4);
        assert!(Fields::default().exif().unwrap().is_empty());
    }
    #[test]
    fn formats_and_collision() {
        let dir = std::env::temp_dir().join(format!(
            "grainstride-export-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("input.jpg");
        image::RgbImage::from_fn(160, 80, |x, y| image::Rgb([x as u8, y as u8, 129]))
            .save(&file)
            .unwrap();
        let original = fs::read(&file).unwrap();
        let token = speed::Cancel::default();
        for format in [Format::Jpeg, Format::Webp, Format::Png, Format::Tiff] {
            let mut batch = Batch {
                schedule_folder: None,
                placement: None,
                copies: None,
                sync: None,
                adjust: Default::default(),
                pdf: None,
                files: vec![file.clone()].into(),
                recipe: Some(Recipe::default()),
                same: false,
                source: None,
                folder: dir.clone(),
                custom: String::new(),
                prefs: Defaults {
                    format,
                    resize: true,
                    edge: 64,
                    ..Default::default()
                },
            };
            let path = batch.one(0, &token).unwrap();
            let img = image::open(&path).unwrap();
            assert_eq!((img.width(), img.height()), (64, 32));
            assert_eq!(
                img.color(),
                if format == Format::Tiff {
                    image::ColorType::Rgb16
                } else {
                    image::ColorType::Rgb8
                }
            );
            #[cfg(windows)]
            {
                use image::ImageDecoder;
                // The image adapter applies the tiny test image's pixel budget to TIFF tags.
                // Read the tag directly, independently of the size of the image plane.
                let profile = if format == Format::Tiff {
                    let mut decoder =
                        tiff::decoder::Decoder::new(fs::File::open(&path).unwrap()).unwrap();
                    decoder.get_tag_u8_vec(tiff::tags::Tag::IccProfile).unwrap()
                } else {
                    let mut dec = image::ImageReader::open(&path)
                        .unwrap()
                        .into_decoder()
                        .unwrap();
                    dec.icc_profile()
                        .unwrap()
                        .unwrap_or_else(|| panic!("Missing ICC profile in {format:?}"))
                };
                let expected = colour::Space::Srgb.bytes().unwrap();
                assert!(profile == expected, "Profile mismatch in {format:?}");
            }
            assert!(batch.one(0, &token).is_err());
            batch.prefs.suffix.clear();
            if format == Format::Jpeg {
                assert!(batch.one(0, &token).is_err());
            }
        }
        let other = dir.join("other.jpg");
        fs::copy(&file, &other).unwrap();
        let batch = Batch {
            schedule_folder: None,
            placement: None,
            copies: None,
            sync: None,
            adjust: Default::default(),
            pdf: None,
            files: vec![file.clone(), dir.join("missing.jpg"), other.clone()].into(),
            recipe: Some(Recipe {
                exposure: 0.15,
                ..Default::default()
            }),
            same: true,
            source: Some(Arc::new(decode::linear(&file, &token).unwrap())),
            folder: dir.clone(),
            custom: String::new(),
            prefs: Defaults {
                suffix: "-batch".into(),
                ..Default::default()
            },
        };
        let stopped = speed::Cancel::default();
        speed::stop(&stopped);
        assert!(batch.one(0, &stopped).is_err());
        assert!(!dir.join("input-batch.jpg").exists());
        let job = batch.start(egui::Context::default()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !job.thread.is_finished() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        let progress = job.progress.lock().unwrap();
        assert_eq!((progress.done, progress.errors), (2, 1));
        assert_eq!(progress.failed, vec![1]);
        let indices = progress.failed.clone();
        drop(progress);
        fs::copy(&file, dir.join("missing.jpg")).unwrap();
        let retry = job
            .batch
            .clone()
            .run(egui::Context::default(), indices)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !retry.thread.is_finished() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(retry.progress.lock().unwrap().done, 1);
        let key = PlanKey {
            workflow: vec![],
            range: (1, 3),
            folder: dir.clone(),
            custom: String::new(),
            selection: true,
            settings: job.batch.prefs.clone(),
        };
        let check = Review::new(key, job.batch.files.to_vec(), &Dialog::default()).unwrap();
        let (rows, conflicts) = check.rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!((rows.len(), conflicts), (3, 3));
        assert!(dir.join("other-batch.jpg").exists());
        assert_eq!(original, fs::read(&file).unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }
}
