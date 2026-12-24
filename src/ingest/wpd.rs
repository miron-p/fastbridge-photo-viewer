//! Windows Portable Devices. A user action starts every device operation.
//! Only owned IDs cross worker boundaries, never COM interfaces.
use super::*;
use std::collections::HashSet;
use std::io::Write;
use windows::{
    Win32::{Devices::PortableDevices::*, System::Com::*},
    core::{PCWSTR, PWSTR, w},
};

#[derive(Clone)]
pub(super) struct Device {
    id: String,
    name: String,
}
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Object {
    id: String,
    persistent: String,
    filename: String,
    group: usize,
    bytes: u64,
    selected: bool,
}
#[derive(Default)]
pub(super) struct Native {
    pub devices: Vec<Device>,
    pub items: Vec<Object>,
    pub selected: Option<Device>,
    pub omitted: usize,
    pub thumbnails: Thumbnails,
    search: Option<thread::JoinHandle<Result<Vec<Device>>>>,
    message: String,
}
struct Apartment;
impl Apartment {
    fn start() -> Result<Self> {
        // SAFETY: this dedicated worker owns one MTA initialization.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }.map_err(err)?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

// All strings returned from the WPD getters and enumerators are task-allocated.
struct Strings(Vec<PWSTR>);
impl Drop for Strings {
    fn drop(&mut self) {
        for s in &self.0 {
            if !s.is_null() {
                unsafe { CoTaskMemFree(Some(s.0.cast())) }
            }
        }
    }
}
fn text(p: PWSTR) -> Result<String> {
    if p.is_null() {
        return Err("Device returned a missing identifier".into());
    }
    // SAFETY: WPD getters return terminated strings owned by the caller.
    unsafe { p.to_string() }.map_err(err)
}
fn owned(p: PWSTR) -> Result<String> {
    let strings = Strings(vec![p]);
    text(strings.0[0])
}
pub(super) fn names() -> Result<HashMap<String, String>> {
    Ok(devices()?.into_iter().map(|d| (d.id, d.name)).collect())
}
fn devices() -> Result<Vec<Device>> {
    let _apartment = Apartment::start()?;
    // SAFETY: all COM calls stay on this worker. In/out buffer capacities
    // are set before each call and returned counts checked before use.
    unsafe {
        let manager: IPortableDeviceManager =
            CoCreateInstance(&PortableDeviceManager, None, CLSCTX_INPROC_SERVER).map_err(err)?;
        let mut count = 0;
        manager
            .GetDevices(std::ptr::null_mut(), &mut count)
            .map_err(err)?;
        if count > 1024 {
            return Err("Unexpected WPD device count".into());
        }
        let mut ids = Strings(vec![PWSTR::null(); count as usize]);
        if count > 0 {
            manager
                .GetDevices(ids.0.as_mut_ptr(), &mut count)
                .map_err(err)?;
        }
        let mut list = vec![];
        for (i, p) in ids.0.iter().take(count as usize).enumerate() {
            let id = text(*p)?;
            let mut size = 512;
            let mut name = [0u16; 512];
            let label = if manager
                .GetDeviceFriendlyName(PCWSTR(p.0), PWSTR(name.as_mut_ptr()), &mut size)
                .is_ok()
            {
                String::from_utf16_lossy(
                    &name[..name.iter().position(|v| *v == 0).unwrap_or(name.len())],
                )
            } else {
                String::new()
            };
            list.push(Device {
                id,
                name: format!(
                    "{}   {}",
                    i + 1,
                    if label.is_empty() {
                        "Portable device"
                    } else {
                        &label
                    }
                ),
            });
        }
        Ok(list)
    }
}
struct Session {
    properties: IPortableDeviceProperties,
    keys: IPortableDeviceKeyCollection,
    content: IPortableDeviceContent,
    _device: IPortableDevice,
    _apartment: Apartment,
}
impl Session {
    fn open(device: &Device) -> Result<Self> {
        let apartment = Apartment::start()?;
        // SAFETY: the session drops all interfaces before closing the COM
        // apartment. All attribute keys and UTF-16 inputs outlive the calls.
        unsafe {
            let d: IPortableDevice =
                CoCreateInstance(&PortableDeviceFTM, None, CLSCTX_INPROC_SERVER).map_err(err)?;
            let client: IPortableDeviceValues =
                CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER).map_err(err)?;
            client
                .SetStringValue(&WPD_CLIENT_NAME, w!("FastBridge"))
                .map_err(err)?;
            client
                .SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 1)
                .map_err(err)?;
            client
                .SetUnsignedIntegerValue(&WPD_CLIENT_MINOR_VERSION, 0)
                .map_err(err)?;
            client
                .SetUnsignedIntegerValue(&WPD_CLIENT_REVISION, 0)
                .map_err(err)?;
            // GENERIC_READ. Do not retry with a broader access mask.
            client
                .SetUnsignedIntegerValue(&WPD_CLIENT_DESIRED_ACCESS, 0x80000000)
                .map_err(err)?;
            let id = wide(&device.id);
            d.Open(PCWSTR(id.as_ptr()), &client)
                .map_err(|why| format!("Unlock the device and allow photo access • {why}"))?;
            let content = d.Content().map_err(err)?;
            let properties = content.Properties().map_err(err)?;
            let keys: IPortableDeviceKeyCollection =
                CoCreateInstance(&PortableDeviceKeyCollection, None, CLSCTX_INPROC_SERVER)
                    .map_err(err)?;
            for key in [
                WPD_OBJECT_CONTENT_TYPE,
                WPD_OBJECT_ORIGINAL_FILE_NAME,
                WPD_OBJECT_SIZE,
                WPD_OBJECT_PERSISTENT_UNIQUE_ID,
            ] {
                keys.Add(&key).map_err(err)?;
            }
            Ok(Self {
                content,
                keys,
                properties,
                _device: d,
                _apartment: apartment,
            })
        }
    }
    fn describe(&self, id: &str, group: usize) -> Result<Option<Object>> {
        let encoded = wide(id);
        unsafe {
            let fields = self
                .properties
                .GetValues(PCWSTR(encoded.as_ptr()), &self.keys)
                .map_err(err)?;
            let kind = fields.GetGuidValue(&WPD_OBJECT_CONTENT_TYPE).map_err(err)?;
            if kind == WPD_CONTENT_TYPE_FOLDER || kind == WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT {
                return Ok(None);
            }
            let filename = owned(
                fields
                    .GetStringValue(&WPD_OBJECT_ORIGINAL_FILE_NAME)
                    .map_err(err)?,
            )?;
            let persistent = owned(
                fields
                    .GetStringValue(&WPD_OBJECT_PERSISTENT_UNIQUE_ID)
                    .map_err(err)?,
            )?;
            let bytes = fields
                .GetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE)
                .map_err(err)?;
            if !supported_name(&filename) || persistent.is_empty() || bytes == 0 {
                return Err("Unsupported camera object".into());
            }
            Ok(Some(Object {
                id: id.into(),
                persistent,
                filename,
                group,
                bytes,
                selected: true,
            }))
        }
    }
    fn stream(&self, obj: &Object) -> Result<Reader> {
        self.resource(obj, false)
    }
    fn resource(&self, obj: &Object, thumbnail: bool) -> Result<Reader> {
        let id = wide(&obj.id);
        let mut stream = None;
        let mut hint = 0;
        // SAFETY: 0 is STGM_READ. The output pointers are writable and the
        // borrowed UTF-16 ID is live throughout the call.
        unsafe {
            self.content.Transfer().map_err(err)?.GetStream(
                PCWSTR(id.as_ptr()),
                if thumbnail {
                    &WPD_RESOURCE_THUMBNAIL
                } else {
                    &WPD_RESOURCE_DEFAULT
                },
                0,
                &mut hint,
                &mut stream,
            )
        }
        .map_err(err)?;
        stream
            .map(Reader)
            .ok_or("Device did not provide a stream".into())
    }
    fn check(&self, item: &Object) -> Result<()> {
        if self.describe(&item.id, item.group)?.as_ref() != Some(item) {
            return Err("Object changed or device reconnected. Scan again.".into());
        }
        Ok(())
    }
}
fn supported_name(name: &str) -> bool {
    let path = Path::new(name);
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "AUX" | "PRN" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix)
            .is_some_and(|s| s.chars().count() == 1 && s.chars().all(char::is_numeric))
    });
    !reserved
        && !stem.is_empty()
        && shoot::valid(name)
        && name.encode_utf16().count() <= 180
        && path.file_name().is_some_and(|v| v == name)
        && (decode::supported(path) || ["xmp", "acr"].contains(&decode::extension(path).as_str()))
}
fn inventory(device: Device, w: &Work) -> Result<Outcome> {
    let session = Session::open(&device)?;
    let mut todo = vec!["DEVICE".to_string()];
    let mut visited = HashSet::new();
    let mut group = 0;
    let mut items = vec![];
    let mut omitted = 0;
    while let Some(dir) = todo.pop() {
        w.active()?;
        group += 1;
        let encoded = wide(&dir);
        let iter = unsafe {
            session
                .content
                .EnumObjects(0, PCWSTR(encoded.as_ptr()), None)
        }
        .map_err(err)?;
        loop {
            let mut ids = Strings(vec![PWSTR::null(); 32]);
            let mut count = 0;
            unsafe { iter.Next(&mut ids.0, &mut count).ok() }.map_err(err)?;
            if count == 0 {
                break;
            }
            for p in ids.0.iter().take(count as usize) {
                w.active()?;
                let id = text(*p)?;
                if !visited.insert(id.clone()) {
                    continue;
                }
                if visited.len() > 100_000 {
                    return Err("Device scan exceeds 100,000 objects".into());
                }
                match session.describe(&id, group) {
                    Ok(None) => todo.push(id),
                    Ok(Some(item)) => {
                        items.push(item);
                        w.tick();
                    }
                    Err(_) => omitted += 1,
                }
            }
        }
    }
    items.sort_unstable_by(|a, b| a.group.cmp(&b.group).then(a.filename.cmp(&b.filename)));
    Ok(Outcome::DeviceFiles(device, items, omitted))
}
struct Reader(IStream);
impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut n = 0;
        let cap = buf.len().min(u32::MAX as usize) as u32;
        // SAFETY: cap never exceeds the mutable slice. S_FALSE is a valid
        // final short read. IStream reports the actual count separately.
        unsafe { self.0.Read(buf.as_mut_ptr().cast(), cap, Some(&mut n)).ok() }
            .map_err(|e| io::Error::other(e.to_string()))?;
        if n > cap {
            return Err(io::Error::other("Invalid WPD read count"));
        }
        Ok(n as usize)
    }
}
fn pump(mut input: impl Read, mut file: impl Write, bytes: u64, work: &Work) -> Result<()> {
    let mut left = bytes;
    let mut buf = vec![0u8; 256 * 1024];
    while left > 0 {
        work.active()?;
        let limit = left.min(buf.len() as u64) as usize;
        let count = input.read(&mut buf[..limit]).map_err(err)?;
        if count == 0 {
            return Err("Device disconnected or incomplete photo".into());
        }
        file.write_all(&buf[..count]).map_err(err)?;
        left -= count as u64;
    }
    if input.read(&mut buf[..1]).map_err(err)? != 0 {
        return Err("Photo larger than reported".into());
    }
    Ok(())
}

fn staging(base: &Path, bytes: u64) -> Result<PathBuf> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    if !base.is_absolute() || !base.is_dir() || base.ancestors().any(library::is_link) {
        return Err("Use a regular folder on a local fixed drive.".into());
    }
    let root = base.ancestors().last().ok_or("Missing drive")?;
    let encoded = root
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    if unsafe { GetDriveTypeW(encoded.as_ptr()) } != 3 {
        return Err("Stage to a fixed drive, outside any camera or card.".into());
    }
    if storage::free(base)?.1 < bytes {
        return Err(format!("Staging needs {} free", size(bytes)));
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(err)?
        .as_nanos();
    let dir = base.join(format!("Device-{stamp}"));
    fs::create_dir(&dir).map_err(err)?;
    Ok(dir)
}
fn stage_item(session: &Session, item: &Object, root: &Path, w: &Work) -> Result<Id> {
    session.check(item)?;
    let dir = root.join(format!("Folder-{:04}", item.group));
    if root.ancestors().any(library::is_link) {
        return Err("Staging folder changed".into());
    }
    if !dir.try_exists().map_err(err)? {
        fs::create_dir(&dir).map_err(err)?
    }
    if !supported_name(&item.filename) || dir.ancestors().any(library::is_link) {
        return Err("Unsafe staging path".into());
    }
    let target = dir.join(&item.filename);
    let partial = target.with_added_extension("part");
    let mut file = File::create_new(&partial).map_err(err)?;
    pump(session.stream(item)?, &mut file, item.bytes, w)?;
    file.sync_all().map_err(err)?;
    drop(file);
    let id = identity(&partial)?;
    if id.2 != item.bytes
        || !equal_streams(session.stream(item)?, File::open(&partial).map_err(err)?, w)?
    {
        return Err("Second camera read differs from local copy".into());
    }
    session.check(item)?;
    check(&partial, id)?;
    w.active()?;
    crate::rename::mv(&partial, &target)?;
    check(&target, id)?;
    Ok(id)
}
fn stage(session: &Session, items: &[Object], base: PathBuf, w: &Work) -> Result<Outcome> {
    let bytes = items
        .iter()
        .try_fold(0u64, |sum, obj| sum.checked_add(obj.bytes))
        .ok_or("Invalid total size")?;
    let dir = staging(&base, bytes)?;
    w.total.store(items.len(), Ordering::Relaxed);
    let mut verified = HashMap::new();
    for item in items {
        w.active()?;
        w.progress(Path::new(&item.filename));
        let id = stage_item(session, item, &dir, w).map_err(|why| {
            format!(
                "{} • {why} • local copies remain at {}",
                item.filename,
                dir.display()
            )
        })?;
        verified.insert(
            dir.join(format!("Folder-{:04}", item.group))
                .join(&item.filename),
            id,
        );
        w.tick();
    }
    let settings = Settings {
        root: dir.clone(),
        ..Default::default()
    };
    let files = scan(
        &settings,
        &Work {
            stop: w.stop.clone(),
            ..Default::default()
        },
    )?;
    if files.len() != items.len() || files.iter().any(|f| verified.get(&f.src) != Some(&f.id)) {
        return Err(format!("Review interrupted staging at {}", dir.display()));
    }
    Ok(Outcome::Camera(dir, files))
}
static BUSY: std::sync::LazyLock<std::sync::Mutex<HashSet<String>>> =
    std::sync::LazyLock::new(Default::default);
struct DeviceLease(String);
impl DeviceLease {
    fn acquire(device: &Device, work: &Work) -> Result<Self> {
        loop {
            work.active()?;
            if BUSY.lock().unwrap().insert(device.id.clone()) {
                return Ok(Self(device.id.clone()));
            }
            *work.current.lock().unwrap() = format!("Waiting for {}", device.name);
            thread::sleep(Duration::from_millis(200));
        }
    }
}
impl Drop for DeviceLease {
    fn drop(&mut self) {
        BUSY.lock().unwrap().remove(&self.0);
    }
}
fn transfer_camera(
    device: Device,
    items: Vec<Object>,
    mut settings: Settings,
    work: &Work,
) -> Result<Outcome> {
    let mut report = Report {
        requested: items.len(),
        ..Default::default()
    };
    work.total.store(items.len(), Ordering::Relaxed);
    let _lease = DeviceLease::acquire(&device, work)?;
    let session = Session::open(&device)?;
    let mut start = 0;
    while start < items.len() {
        work.active()?;
        // Never split matching JPEG, RAW and sidecars across verification batches.
        let mut end = (start + 8).min(items.len());
        while end < items.len()
            && items[end - 1].group == items[end].group
            && items[end - 1].filename.split('.').next() == items[end].filename.split('.').next()
        {
            end += 1;
        }
        let child = Work {
            stop: work.stop.clone(),
            paused: work.paused.clone(),
            current: work.current.clone(),
            ..Default::default()
        };
        let Outcome::Camera(root, files) =
            stage(&session, &items[start..end], std::env::temp_dir(), &child)?
        else {
            return Err("Camera verification interrupted".into());
        };
        settings.root = root.clone();
        let result = (|| {
            let Outcome::Dates(files) = shoot::enrich(files.clone(), &child)? else {
                return Err("Could not read shoot dates".into());
            };
            settings.template.capture = true;
            transfer(&settings, files, &child)
        })();
        // Remove only unchanged temporary files created for this batch.
        for f in &files {
            if f.src.ancestors().any(library::is_link) || check(&f.src, f.id).is_err() {
                continue;
            }
            if items[start..end].iter().any(|o| {
                root.join(format!("Folder-{:04}", o.group))
                    .join(&o.filename)
                    == f.src
            }) {
                let _ = fs::remove_file(&f.src);
                if let Some(parent) = f.src.parent() {
                    let _ = fs::remove_dir(parent);
                }
            }
        }
        let _ = fs::remove_dir(root);
        let chunk = result?;
        report.checked += chunk.checked;
        report.transfer_root = chunk.transfer_root;
        report.lines.extend(chunk.lines);
        report.receipts.extend(chunk.receipts);
        work.count.store(report.checked, Ordering::Relaxed);
        if chunk.stopped {
            report.stopped = true;
            break;
        }
        start = end;
    }
    Ok(Outcome::Report(report))
}
type Snapshot = Vec<(usize, Option<egui::ColorImage>)>;
#[derive(Default)]
pub(super) struct Thumbnails {
    cache: HashMap<usize, Option<egui::TextureHandle>>,
    pending: Option<thread::JoinHandle<Snapshot>>,
}
fn thumbnails(device: Device, batch: Vec<(usize, Object)>) -> Snapshot {
    let session = Session::open(&device).ok();
    batch
        .into_iter()
        .map(|(i, item)| {
            let photo = (|| {
                let mut data = vec![];
                session
                    .as_ref()?
                    .resource(&item, true)
                    .ok()?
                    .take(1024 * 1024)
                    .read_to_end(&mut data)
                    .ok()?;
                let mut reader = image::ImageReader::with_format(
                    io::Cursor::new(data),
                    image::ImageFormat::Jpeg,
                );
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(2048);
                limits.max_image_height = Some(2048);
                limits.max_alloc = Some(16 * 1024 * 1024);
                reader.limits(limits);
                let img = reader.decode().ok()?.thumbnail(180, 120).to_rgb8();
                Some(egui::ColorImage::from_rgb(
                    [img.width() as usize, img.height() as usize],
                    img.as_raw(),
                ))
            })();
            (i, photo)
        })
        .collect()
}
impl Native {
    #[cfg(test)]
    pub(super) fn sample_inventory(&mut self) {
        let camera = Device {
            id: "test".into(),
            name: "Nikon Z f (sample)".into(),
        };
        self.devices = vec![camera.clone()];
        self.selected = Some(camera);
        for (i, name) in ["DSC_1234.NEF", "DSC_1234.NEF.xmp"].iter().enumerate() {
            self.items.push(Object {
                id: i.to_string(),
                persistent: i.to_string(),
                filename: name.to_string(),
                group: 1,
                bytes: 1024,
                selected: true,
            });
            self.thumbnails.cache.insert(i, None);
        }
    }
    pub(super) fn clear_selection(&mut self) {
        self.selected = None;
        self.items.clear();
        self.thumbnails = Default::default();
    }
    pub(super) fn refresh(&mut self) {
        if self.search.is_none() {
            self.search = Some(thread::spawn(devices));
        }
    }
    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        if self.search.as_ref().is_some_and(|j| j.is_finished()) {
            match self
                .search
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Device search interrupted".into()))
            {
                Ok(list) => {
                    self.devices = list;
                    self.message = if self.devices.is_empty() {
                        "No camera found. Check the cable and camera power, then refresh.".into()
                    } else {
                        String::new()
                    };
                }
                Err(e) => self.message = e,
            }
        }
        if self.search.is_some() {
            ctx.request_repaint_after(Duration::from_millis(180));
        }
    }
    pub(super) fn grid(&mut self, ui: &mut egui::Ui) {
        let Some(device) = self.selected.clone() else {
            return;
        };
        if self.items.is_empty() {
            ui.label("No supported photos found. Check access and select the camera again.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (name, on) in [("Select all", true), ("Select none", false)] {
                if ui.button(name).clicked() {
                    for file in &mut self.items {
                        file.selected = on;
                    }
                }
            }
            ui.label(format!(
                "{} files · {} unavailable",
                self.items.len(),
                self.omitted
            ));
        });
        let t = &mut self.thumbnails;
        if t.pending.as_ref().is_some_and(|j| j.is_finished()) {
            for (i, pixels) in t.pending.take().unwrap().join().unwrap_or_default() {
                t.cache.insert(
                    i,
                    pixels.map(|img| {
                        ui.ctx()
                            .load_texture("camera thumbnail", img, Default::default())
                    }),
                );
            }
        }
        let cols = ((ui.available_width() - 12.) / 158.).floor().max(1.) as usize;
        let mut batch = vec![];
        egui::ScrollArea::vertical()
            .id_salt("camera_grid")
            .max_height(ui.available_height().clamp(145., 690.))
            .show_rows(ui, 154., self.items.len().div_ceil(cols), |ui, range| {
                let visible = range.start * cols..range.end * cols;
                if t.cache.len() > 128 {
                    t.cache.retain(|i, _| visible.contains(i));
                }
                for row in range {
                    ui.horizontal(|ui| {
                        for i in row * cols..((row + 1) * cols).min(self.items.len()) {
                            let item = &mut self.items[i];
                            ui.vertical(|ui| {
                                ui.set_width(150.);
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut item.selected, "");
                                    ui.add(egui::Label::new(&item.filename).truncate())
                                        .on_hover_text(&item.filename);
                                });
                                let (rect, hit) = ui.allocate_exact_size(
                                    egui::vec2(148., 90.),
                                    egui::Sense::click(),
                                );
                                if hit.clicked() {
                                    item.selected = !item.selected
                                }
                                ui.painter().rect_filled(
                                    rect,
                                    3.,
                                    if item.selected {
                                        ui.visuals().selection.bg_fill
                                    } else {
                                        ui.visuals().faint_bg_color
                                    },
                                );
                                let sidecar = ["xmp", "acr"].contains(&decode::extension(Path::new(&item.filename)).as_str());
                                if let Some(Some(texture)) = t.cache.get(&i) {
                                    egui::Image::new(texture)
                                        .fit_to_exact_size(rect.shrink(3.).size())
                                        .maintain_aspect_ratio(true)
                                        .paint_at(ui, rect.shrink(3.));
                                } else {
                                    let caption = if sidecar {
                                        "XMP"
                                    } else if t.cache.contains_key(&i) {
                                        "No preview"
                                    } else {
                                        if batch.len() < 10 && t.pending.is_none() {
                                            batch.push((i, item.clone()));
                                        }
                                        "Loading…"
                                    };
                                    ui.painter().text(
                                        rect.center(),
                                        egui::Align2::CENTER_CENTER,
                                        caption,
                                        egui::FontId::proportional(14.),
                                        ui.visuals().text_color(),
                                    );
                                }
                                ui.small(format!("Folder {} · {}", item.group, size(item.bytes)));
                            });
                        }
                    });
                }
            });
        if !batch.is_empty() {
            t.pending = Some(thread::spawn(move || thumbnails(device, batch)))
        }
        if t.pending.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }
}
impl Dialog {
    pub(super) fn wpd_ui(&mut self, ui: &mut egui::Ui) -> bool {
        ui.strong("Cameras and phones");
        if self.native.search.is_some() {
            ui.spinner();
        }
        if !self.native.message.is_empty() {
            ui.label(&self.native.message);
        }
        let mut scan = None;
        for d in &self.native.devices {
            let selected = self
                .native
                .selected
                .as_ref()
                .is_some_and(|item| item.id == d.id);
            if ui.selectable_label(selected, &d.name).clicked() {
                scan = Some(d.clone());
            }
        }
        if let Some(device) = scan {
            self.run("Finding photos", move |w| inventory(device, &w));
            return true;
        }
        false
    }
    pub(super) fn camera_actions(&mut self, ui: &mut egui::Ui) {
        let (n, bytes) = self
            .native
            .items
            .iter()
            .filter(|o| o.selected)
            .fold((0usize, 0u64), |(n, b), item| {
                (n + 1, b.saturating_add(item.bytes))
            });
        ui.strong(format!(
            "{n} selected · {} · Originals stay on camera",
            size(bytes)
        ));
        let destination_missing = self.settings.destination.as_os_str().is_empty();
        import_actions(ui, |ui| {
            if ui
                .add_enabled(
                    n > 0 && !destination_missing,
                    egui::Button::new(format!("Import {n} files")).min_size(egui::vec2(125.,29.)).fill(ui.visuals().selection.bg_fill),
                )
                .clicked()
            {
                let device = self.native.selected.clone().unwrap();
                let items = self
                    .native
                    .items
                    .iter()
                    .filter(|o| o.selected)
                    .cloned()
                    .collect();
                let settings = self.settings.clone();
                let pending = self.native.thumbnails.pending.take();
                self.run("Copying and verifying", move |work| {
                    if let Some(j) = pending {
                        let _ = j.join();
                    }
                    transfer_camera(device, items, settings, &work)
                });
            }
            if destination_missing {
                ui.label("Choose a destination first");
            } else {
                ui.label("Temporary space on this PC is needed for verification.");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_interrupts_a_wait_for_the_same_camera() {
        let device = Device {
            id: "fake-camera-for-test".into(),
            name: "Test camera".into(),
        };
        let work = Work::default();
        let lease = DeviceLease::acquire(&device, &work).unwrap();
        assert!(BUSY.lock().unwrap().contains(&device.id));
        speed::stop(&work.stop);
        assert!(DeviceLease::acquire(&device, &work).is_err());
        drop(lease);
        assert!(!BUSY.lock().unwrap().contains(&device.id));
    }
    #[test]
    fn reject_unsafe_device_names() {
        for name in [
            "..\\IMG.NEF",
            "../a.jpg",
            "E:\\a.jpg",
            "NUL.jpg",
            "COM2.ORF",
            "LPT¹.dng",
            "a.jpg:stream.jpg",
            "a.xmp.",
            "a.EXE",
            ".jpg",
            "p.jpg\n",
        ] {
            assert!(!supported_name(name), "{name:?}");
        }
        for name in ["DSC0033.ARW", "Straße №2.HEIC", "IMG_0001.DNG.xmp"] {
            assert!(supported_name(name));
        }
    }
    #[test]
    fn synthetic_stream_length_and_cancellation() {
        let w = Work::default();
        let data = vec![42u8; 263_789];
        let mut copy = vec![];
        pump(&data[..], &mut copy, data.len() as u64, &w).unwrap();
        assert!(equal_streams(&data[..], &copy[..], &w).unwrap());
        copy[50] = 0;
        assert!(!equal_streams(&data[..], &copy[..], &w).unwrap());
        for len in [2, 3_000_000] {
            assert!(pump(&data[..], io::sink(), len, &w).is_err());
        }
        speed::stop(&w.stop);
        assert!(pump(&data[..], io::sink(), data.len() as u64, &w).is_err());
    }
}
