use super::*;
use std::io::Seek;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub(super) struct Sheet {
    rows: u32,
    cols: u32,
    landscape: bool,
    letter: bool,
    captions: bool,
    caption_format: String,
    margin: u32,
}
impl Default for Sheet {
    fn default() -> Self {
        Self {
            rows: 5,
            cols: 4,
            landscape: false,
            letter: false,
            captions: true,
            caption_format: "{filename}".into(),
            margin: 20,
        }
    }
}
pub(super) struct Job {
    pub cancel: speed::Cancel,
    pub rx: mpsc::Receiver<Result<PathBuf>>,
}
impl Sheet {
    pub(super) fn proof() -> Self {
        Self {
            caption_format: "{number}".into(),
            ..Default::default()
        }
    }

    pub(super) fn preview_caption(&self, path: &Path, index: usize) -> Result<String> {
        if self.captions {
            self.caption(path, index)
        } else {
            Ok("No caption".to_owned())
        }
    }
    fn dimensions(&self) -> (u32, u32) {
        let size = if self.letter { (612, 792) } else { (595, 842) };
        if self.landscape {
            (size.1, size.0)
        } else {
            size
        }
    }
    pub(super) fn capacity(&self) -> usize {
        (self.rows.clamp(1, 10) * self.cols.clamp(1, 10)) as usize
    }
    fn caption(&self, path: &Path, index: usize) -> Result<String> {
        let pattern = self.caption_format.trim();
        if pattern.is_empty() || pattern.chars().count() > 128 {
            return Err("Enter a caption pattern of 1 to 128 characters".into());
        }
        let mut out = String::new();
        let mut rest = pattern;
        while let Some((head, tail)) = rest.split_once('{') {
            out.push_str(head);
            if let Some(after) = tail.strip_prefix("filename}") {
                out.push_str(&name(path));
                rest = after;
            } else if let Some(after) = tail.strip_prefix("stem}") {
                out.push_str(&path.file_stem().unwrap_or_default().to_string_lossy());
                rest = after;
            } else if let Some(after) = tail.strip_prefix("number}") {
                out.push_str(&format!("{:03}", index + 1));
                rest = after;
            } else {
                out.push('{');
                rest = tail;
            }
        }
        out.push_str(rest);
        Ok(out)
    }
    fn page(
        &self,
        paths: &[PathBuf],
        offset: usize,
        edits: &mut impl FnMut(usize) -> Result<Recipe>,
        cancel: &speed::Cancel,
        before_photo: &mut impl FnMut(usize) -> Result<()>,
    ) -> Result<Vec<u8>> {
        let (w, h) = self.dimensions();
        let mut page = image::RgbImage::from_pixel(w * 2, h * 2, image::Rgb([255; 3]));
        let margin = self.margin.clamp(4, 54) * 2;
        let cols = self.cols.clamp(1, 10);
        let cw = (w * 2 - 2 * margin) / cols;
        let ch = (h * 2 - 2 * margin) / self.rows.clamp(1, 10);
        let ih = ch - if self.captions { 30 } else { 10 };
        for (i, path) in paths.iter().enumerate() {
            before_photo(offset + i)?;
            if speed::cancelled(cancel) {
                return Err("Stopped".into());
            }
            let recipe = edits(offset + i)?;
            let photo = develop::edited_photo(path, recipe, cw.max(ch), false, cancel)?;
            let img = image::DynamicImage::ImageRgba8((*photo.img).clone())
                .thumbnail(cw - 10, ih)
                .into_rgb8();
            let x = margin + (i as u32 % cols) * cw;
            let y = margin + (i as u32 / cols) * ch;
            image::imageops::overlay(
                &mut page,
                &img,
                (x + (cw - img.width()) / 2).into(),
                (y + (ih - img.height()) / 2).into(),
            );
            if self.captions {
                let stamp =
                    watermark::lettering(&self.caption(path, offset + i)?, cw - 8, 18, true)?;
                let left = x + (cw - stamp.width()) / 2;
                for (dx, dy, p) in stamp.enumerate_pixels() {
                    page[(left + dx, y + ih + 4 + dy)] = image::Rgb([255 - p[3]; 3]);
                }
            }
        }
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 93)
            .encode_image(&page)
            .map_err(err)?;
        Ok(jpg)
    }
    fn make(
        &self,
        path: &Path,
        files: &[PathBuf],
        recipe: Option<Recipe>,
        cancel: &speed::Cancel,
    ) -> Result<()> {
        self.make_with_progress(path, files, recipe, cancel, |_| Ok(()))
    }
    pub(super) fn make_with_progress(
        &self,
        path: &Path,
        files: &[PathBuf],
        mut recipe: Option<Recipe>,
        cancel: &speed::Cancel,
        before_photo: impl FnMut(usize) -> Result<()>,
    ) -> Result<()> {
        self.make_with_edits(
            path,
            files,
            |index| match recipe.take() {
                Some(r) => Ok(r),
                None => develop::saved_recipe(&files[index]),
            },
            cancel,
            before_photo,
        )
    }
    pub(super) fn make_with_edits(
        &self,
        path: &Path,
        files: &[PathBuf],
        mut edits: impl FnMut(usize) -> Result<Recipe>,
        cancel: &speed::Cancel,
        mut before_photo: impl FnMut(usize) -> Result<()>,
    ) -> Result<()> {
        if files.is_empty() {
            return Err("Select photos".into());
        }
        if path.try_exists().map_err(err)? {
            return Err("Choose a new PDF filename".into());
        }
        // A crash must not block a future run with the same process ID.
        let temp = path.with_extension(format!(
            "pdf.{}.{}.tmp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(err)?
                .as_nanos()
        ));
        let mut w = BufWriter::new(fs::File::create_new(&temp).map_err(err)?);
        let result = (|| -> Result<()> {
            let count = files.len().div_ceil(self.capacity());
            let size = self.dimensions();
            let dims = (size.0 * 2, size.1 * 2);
            let mut offsets = vec![];
            w.write_all(b"%PDF-1.4\n").map_err(err)?;
            let mut object = |body: String, data: Option<&[u8]>| -> Result<()> {
                offsets.push(w.stream_position().map_err(err)?);
                writeln!(w, "{} 0 obj\n{body}", offsets.len()).map_err(err)?;
                if let Some(bytes) = data {
                    w.write_all(b"stream\n").map_err(err)?;
                    w.write_all(bytes).map_err(err)?;
                    w.write_all(b"\nendstream\n").map_err(err)?;
                }
                w.write_all(b"endobj\n").map_err(err)
            };
            object("<< /Type /Catalog /Pages 2 0 R >>".into(), None)?;
            let kids = (0..count)
                .map(|i| format!("{} 0 R", 3 + i * 3))
                .collect::<Vec<_>>()
                .join(" ");
            object(
                format!("<< /Type /Pages /Count {count} /Kids [{kids}] >>"),
                None,
            )?;
            for (i, chunk) in files.chunks(self.capacity()).enumerate() {
                let bytes = self.page(
                    chunk,
                    i * self.capacity(),
                    &mut edits,
                    cancel,
                    &mut before_photo,
                )?;
                let id = 3 + i * 3;
                object(
                    format!(
                        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /XObject << /Im {} 0 R >> >> /Contents {} 0 R >>",
                        size.0,
                        size.1,
                        id + 2,
                        id + 1
                    ),
                    None,
                )?;
                let content = format!("q {} 0 0 {} 0 0 cm /Im Do Q", size.0, size.1);
                object(
                    format!("<< /Length {} >>", content.len()),
                    Some(content.as_bytes()),
                )?;
                object(
                    format!(
                        "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>",
                        dims.0,
                        dims.1,
                        bytes.len()
                    ),
                    Some(&bytes),
                )?;
            }
            let xref = w.stream_position().map_err(err)?;
            let n = offsets.len() + 1;
            writeln!(w, "xref\n0 {n}\n0000000000 65535 f ").map_err(err)?;
            for pos in offsets {
                writeln!(w, "{pos:010} 00000 n ").map_err(err)?;
            }
            writeln!(
                w,
                "trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
            )
            .map_err(err)?;
            w.flush().map_err(err)?;
            w.get_ref().sync_all().map_err(err)?;
            if speed::cancelled(cancel) {
                return Err("Stopped".into());
            }
            Ok(())
        })();
        drop(w);
        let result = result.and_then(|_| {
            if speed::cancelled(cancel) {
                return Err("Stopped".into());
            }
            #[cfg(windows)]
            {
                rename::mv(&temp, path)
            }
            #[cfg(not(windows))]
            {
                fs::hard_link(&temp, path).map_err(err)
            }
        });
        if result.is_err() || cfg!(not(windows)) {
            let _ = fs::remove_file(temp);
        }
        result
    }
}
impl Sheet {
    pub(super) fn controls(&mut self, ui: &mut egui::Ui, file: &Path) -> bool {
        let s = self;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut s.letter, false, "A4");
            ui.selectable_value(&mut s.letter, true, "Letter");
            ui.checkbox(&mut s.landscape, "Landscape");
            ui.checkbox(&mut s.captions, "Captions");
        });
        if s.captions {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut s.caption_format)
                        .char_limit(128)
                        .desired_width(194.),
                );
                for (label, pattern) in [
                    ("Name", "{filename}"),
                    ("Number", "{number}"),
                    ("Both", "{number}  {stem}"),
                ] {
                    if ui.small_button(label).clicked() {
                        s.caption_format = pattern.into();
                    }
                }
            });
            ui.small("Use {number}, {filename}, {stem} or your own text.");
            match s.caption(file, 0) {
                Ok(line) => {
                    ui.add(egui::Label::new(line).truncate());
                }
                Err(msg) => {
                    ui.colored_label(ui.visuals().error_fg_color, msg);
                    return false;
                }
            }
        }
        ui.add(egui::Slider::new(&mut s.cols, 1..=10).text("Columns"));
        ui.add(egui::Slider::new(&mut s.rows, 1..=10).text("Rows"));
        ui.add(egui::Slider::new(&mut s.margin, 4..=54).text("Margin (pt)"));
        true
    }
}
impl Dialog {
    pub(super) fn sheet_options(
        &mut self,
        ui: &mut egui::Ui,
        file: &Path,
        others: &[PathBuf],
        recipe: Option<&Recipe>,
    ) {
        if self.busy() {
            return;
        }
        ui.collapsing("Contact sheet PDF",|ui|{
let s=&mut self.settings.sheet;
if !s.controls(ui,file){return;}
let count=others.len()+1;
ui.small(format!("{count} photos • {} pages • 144 ppi. All selected files. Uses saved edits except for the original selection’s active draft. No EXIF or watermark.",count.div_ceil(s.capacity())));
if ui.button("Create PDF…").clicked()&&let Some(path)=rfd::FileDialog::new().set_directory(&self.folder).set_file_name("Contact sheet.pdf").add_filter("PDF",&["pdf"]).save_file(){
let path=path.with_extension("pdf");
let settings=s.clone();let mut files=vec![file.to_owned()];files.extend_from_slice(others);
let (tx,rx)=mpsc::channel();let cancel=speed::Cancel::default();let token=cancel.clone();
let ctx=ui.ctx().clone();self.sheet_job=Some(Job{rx,cancel});
let recipe = recipe.cloned();
std::thread::spawn(move||{let result=settings.make(&path,&files,recipe,&token).map(|_|path);let _=tx.send(result);ctx.request_repaint();});
}
});
    }
}
#[test]
fn page_layout() {
    let mut s = Sheet::default();
    assert_eq!(s.capacity(), 20);
    assert_eq!(s.dimensions(), (595, 842));
    s.landscape = true;
    s.letter = true;
    assert_eq!(s.dimensions(), (792, 612));
}

#[test]
fn single_page_has_valid_offsets_and_never_replaces() {
    let root = std::env::temp_dir().join(format!(
        "grainstride-proof-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&root).unwrap();
    let src = root.join("sample.png");
    let pdf = root.join("sheet.pdf");
    image::RgbImage::from_pixel(100, 50, image::Rgb([120, 30, 90]))
        .save(&src)
        .unwrap();
    let paths = [src.clone()];
    let sheet = Sheet::default();
    let cancel = speed::Cancel::default();
    sheet
        .make(&pdf, &paths, Some(Recipe::default()), &cancel)
        .unwrap();
    let bytes = fs::read(&pdf).unwrap();
    assert!(bytes.starts_with(b"%PDF-1.4"));
    assert!(bytes.ends_with(b"%%EOF\n"));
    let offset = String::from_utf8_lossy(&bytes[bytes.len() - 64..])
        .lines()
        .rev()
        .nth(1)
        .unwrap()
        .parse::<usize>()
        .unwrap();
    assert!(bytes[offset..].starts_with(b"xref\n0 6"));
    assert!(
        sheet
            .make(&pdf, &paths, Some(Recipe::default()), &cancel)
            .is_err()
    );
    assert_eq!(bytes, fs::read(&pdf).unwrap());
    fs::remove_file(pdf).unwrap();
    fs::remove_file(src).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
fn sheet_caption_is_literal_and_continuous_across_pages() {
    let mut sheet = Sheet::default();
    let file = Path::new("Album/photo{number}.NEF");
    assert_eq!(sheet.caption(file, 0).unwrap(), "photo{number}.NEF");
    sheet.caption_format = "Proof {number} {stem}".into();
    assert_eq!(
        sheet.caption(file, sheet.capacity()).unwrap(),
        "Proof 021 photo{number}"
    );
    sheet.caption_format = "{number}".into();
    assert_eq!(sheet.caption(file, 1000).unwrap(), "1001");
    sheet.caption_format.clear();
    assert!(sheet.caption(file, 0).is_err());
}
