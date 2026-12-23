use super::*;
use std::process::{Command, Stdio};
#[derive(Default)]
pub(super) struct Camera {
    tool: PathBuf,
    pub(super) staging: PathBuf,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    All,
    Single,
    Listen,
}
impl Mode {
    fn args(self) -> [&'static str; 4] {
        let action = match self {
            Mode::All => "--get-all-files",
            Mode::Single => "--capture-image-and-download",
            Mode::Listen => tether::ACTION,
        };
        ["--keep", "--filename", "frame-%06n.%C", action]
    }
}
impl Dialog {
    pub(super) fn camera_ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut mode = None;
        ui.collapsing(if cfg!(windows) { "Other cameras" } else { "USB camera" }, |ui|{
            ui.small("Optional open-source gphoto2 executable. Connect one supported camera and select a local staging folder with room for all photos. Staged files stay on disk.");
            ui.horizontal_wrapped(|ui|{
                #[cfg(target_os="linux")]
                if ui.button("Use local gphoto2").on_hover_text("Check the private Ubuntu build, then /usr/bin. No device is opened.").clicked(){
                    let private=std::env::var_os("HOME").map(|h|PathBuf::from(h).join("grainstride-build/camera/gphoto2"));
                    if let Some(path)=private.into_iter().chain([PathBuf::from("/usr/bin/gphoto2")]).find(|p|p.is_absolute()&&p.is_file()){
                        self.camera.tool=path;
                    }else{self.status="Choose a trusted gphoto2 installation.".into();}
                }
                if ui.button("Choose trusted gphoto2…").clicked() &&
                    let Some(p)=rfd::FileDialog::new().pick_file() {
                    if p.file_name().and_then(|v|v.to_str()).is_some_and(|s|matches!(s,"gphoto2"|"gphoto2.exe")){
                        self.camera.tool=p;
                    }else{self.status="Choose the gphoto2 executable".into()}
                }
                ui.small(self.camera.tool.display().to_string());
            });
            folder(ui,"Staging…",&mut self.camera.staging);
            ui.add_enabled_ui(self.camera.tool.is_absolute() && self.camera.staging.is_absolute(),|ui|{
                ui.horizontal_wrapped(|ui|{
                    if ui.button("Download all to staging").clicked(){mode=Some(Mode::All)}
                    if ui.button("Listen to shutter • 15 min").clicked(){mode=Some(Mode::Listen)}
                    if ui.button("Release shutter and download one").clicked(){mode=Some(Mode::Single)}
                });
            });
            ui.small("Each operation starts a new session. Keep is requested on the camera. Verification covers staged files to destinations only.");
        });
        let Some(mode) = mode else { return false };
        let tool = self.camera.tool.clone();
        let base = self.camera.staging.clone();
        self.run(
            match mode {
                Mode::Single => "Capturing",
                Mode::Listen => "Listening for camera shutter • staged",
                Mode::All => "Downloading camera files",
            },
            move |work| download(tool, base, mode, &work),
        );
        self.tethering = mode == Mode::Listen;
        true
    }
}
fn download(tool: PathBuf, base: PathBuf, mode: Mode, work: &Work) -> Result<Outcome> {
    if !tool.is_absolute()
        || !base.is_absolute()
        || base.ancestors().any(library::is_link)
        || base.ancestors().any(card)
    {
        return Err("Choose a local staging folder outside the camera card.".into());
    }
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(err)?
        .as_nanos();
    let dir = base.join(format!("Camera-{id}"));
    fs::create_dir(&dir).map_err(err)?;
    let mut cmd = Command::new(tool);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    work.active()?;
    let mut child = cmd
        .current_dir(&dir)
        .args(mode.args())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(err)?;
    if mode == Mode::Listen {
        return tether::monitor(child, dir, work);
    }
    loop {
        if let Some(status) = child.try_wait().map_err(err)? {
            if status.success() {
                let settings = Settings {
                    root: dir.clone(),
                    ..Default::default()
                };
                let files = scan(&settings, work)?;
                return Ok(Outcome::Camera(dir, files));
            }
            return Err(format!(
                "Camera unavailable or transfer failed. Check USB mode, camera support and {}",
                dir.display()
            ));
        }
        if work.active().is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "Stopped. Check incomplete files in {}",
                dir.display()
            ));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    #[test]
    fn directory_camera_to_two_destinations() {
        let Some(dir) = std::env::var_os("GRAINSTRIDE_DIRECTORY_CAMERA").map(PathBuf::from) else {
            return;
        };
        let work = Work::default();
        let Outcome::Camera(root, entries) =
            download(dir.join("gphoto2"), dir.join("stage"), Mode::All, &work).unwrap()
        else {
            panic!("no camera download")
        };
        assert_eq!(entries.len(), 3);
        let s = Settings {
            root,
            destination: dir.join("library"),
            backup: dir.join("backup"),
            ..Default::default()
        };
        let report = transfer(&s, entries.clone(), &Work::default()).unwrap();
        assert!(complete(&entries, &report.receipts));
        assert!(!report.eligible);
        let sources = ["100/sample.NEF", "100/sample.jpg", "101/sample.jpg"]
            .map(|p| dir.join("card/DCIM").join(p));
        for path in sources {
            let entry = entries
                .iter()
                .find(|e| equal(&path, &e.src, &work).unwrap())
                .unwrap();
            for dest in [&s.destination, &s.backup] {
                assert!(equal(&path, &dest.join(relative(&s, entry).unwrap()), &work).unwrap());
            }
        }
        let repeat = select_new(&s, entries, &Work::default()).unwrap();
        assert!(repeat.iter().all(|r| !r.selected));
    }
    #[test]
    fn listening_never_triggers_the_shutter() {
        let args = Mode::Listen.args();
        assert_eq!(args[0], "--keep");
        assert_eq!(args[3], "--wait-event-and-download=900s");
        assert!(
            !args.iter().any(|a| a.starts_with("--capture")
                || a.contains("delete")
                || a.contains("no-keep"))
        );
    }
}
