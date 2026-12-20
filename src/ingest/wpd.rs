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
fn devices() -> Result<Outcome> {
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
        Ok(Outcome::Devices(list))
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
                .SetStringValue(&WPD_CLIENT_NAME, w!("Grainstride"))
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
        let id = wide(&obj.id);
        let mut stream = None;
        let mut hint = 0;
        // SAFETY: 0 is STGM_READ. The output pointers are writable and the
        // borrowed UTF-16 ID is live throughout the call.
        unsafe {
            self.content.Transfer().map_err(err)?.GetStream(
                PCWSTR(id.as_ptr()),
                &WPD_RESOURCE_DEFAULT,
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
        && (decode::supported(path) || decode::extension(path) == "xmp")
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
fn stage_item(session: &Session, item: &Object, root: &Path, w: &Work) -> Result<()> {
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
    check(&target, id)
}
fn stage(device: Device, items: Vec<Object>, base: PathBuf, w: &Work) -> Result<Outcome> {
    let bytes = items
        .iter()
        .try_fold(0u64, |sum, obj| sum.checked_add(obj.bytes))
        .ok_or("Invalid total size")?;
    let session = Session::open(&device)?;
    let dir = staging(&base, bytes)?;
    w.total.store(items.len(), Ordering::Relaxed);
    for item in &items {
        w.active()?;
        w.progress(Path::new(&item.filename));
        stage_item(&session, item, &dir, w).map_err(|why| {
            format!(
                "{} • {why} • local copies remain at {}",
                item.filename,
                dir.display()
            )
        })?;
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
    if files.len() != items.len() {
        return Err(format!("Review interrupted staging at {}", dir.display()));
    }
    Ok(Outcome::Camera(dir, files))
}
impl Dialog {
    pub(super) fn wpd_ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut discover = false;
        let mut scan = None;
        let mut transfer = None;
        ui.collapsing("Windows portable devices • cameras and phones",|ui|{
            ui.small("Unlock the device and allow photo access. Scanning lists supported photos and XMP only. Download starts only when you choose Stage.");
            discover=ui.button("Find USB devices").clicked();
            ui.horizontal_wrapped(|ui|{
                for device in &self.native.devices{
                    if ui.button(format!("Scan {}",device.name)).clicked(){scan=Some(device.clone())}
                }
            });
            if let Some(device)=&self.native.selected{
                ui.label(format!("{} • {} supported • {} other or unavailable",device.name,self.native.items.len(),self.native.omitted));
                if self.native.items.is_empty(){return}
                folder(ui,"Local staging…",&mut self.camera.staging);
                ui.horizontal(|ui|{
                    for (title,state) in [("All",true),("None",false)]{
                        if ui.button(title).clicked(){
                            for item in &mut self.native.items{item.selected=state;}
                        }
                    }
                    ui.small("Keep matching sidecars selected.");
                });
                egui::ScrollArea::vertical().id_salt("portable_files").max_height(185.).show_rows(ui,23.,self.native.items.len(),|ui,range|{
                    for i in range{
                        let item=&mut self.native.items[i];
                        ui.horizontal(|ui|{
                            ui.checkbox(&mut item.selected,"");
                            ui.small(format!("Folder {} • {}",item.group,size(item.bytes)));
                            ui.add(egui::Label::new(&item.filename).truncate()).on_hover_text(&item.filename);
                        });
                    }
                });
                let (n,bytes)=self.native.items.iter().filter(|o|o.selected).fold((0usize,0u64),|(n,b),item|(n+1,b.saturating_add(item.bytes)));
                ui.small("Each file is read twice to verify it. Local staging files remain on disk. No camera deletion.");
                if ui.add_enabled(n>0&&self.camera.staging.is_absolute(),egui::Button::new(format!("Stage and verify {n} files • {}",size(bytes)))).clicked(){
                    transfer=Some((device.clone(),self.native.items.iter().filter(|o|o.selected).cloned().collect::<Vec<_>>()));
                }
            }
        });
        if discover {
            self.run("Finding portable devices", |_| devices());
        } else if let Some(device) = scan {
            self.run("Reading camera inventory", move |w| inventory(device, &w));
        } else if let Some((device, items)) = transfer {
            let base = self.camera.staging.clone();
            self.run("Staging and verifying", move |w| {
                stage(device, items, base, &w)
            });
        } else {
            return false;
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
