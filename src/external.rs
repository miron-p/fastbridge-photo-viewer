//! Explicit external editor launch. Never locate executables relative to a photo.
use std::path::{Path, PathBuf};
pub fn valid(app: &Path) -> bool {
    if !app.is_absolute() {
        return false;
    }
    #[cfg(windows)]
    {
        app.is_file()
            && app
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
    }
    #[cfg(target_os = "macos")]
    {
        app.is_dir()
            && app
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("app"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::os::unix::fs::PermissionsExt;
        app.is_file()
            && app
                .metadata()
                .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
}
pub fn settings(ui: &mut crate::egui::Ui, app: &mut Option<PathBuf>) {
    ui.heading("External editor");
    ui.label("Open original files in an application you choose. FastBridge adjustments are not baked in.");
    ui.horizontal(|ui| {
        if ui.button("Choose application…").clicked() {
            let dialog = rfd::FileDialog::new();
            #[cfg(windows)]
            let dialog = dialog.add_filter("Application", &["exe"]);
            #[cfg(target_os = "macos")]
            let dialog = dialog.add_filter("Application", &["app"]);
            if let Some(p) = dialog.pick_file() {
                *app = Some(p)
            }
        }
        if app.is_some() && ui.button("Clear").clicked() {
            *app = None;
        }
    });
    if let Some(p) = app {
        ui.label(p.display().to_string());
    } else {
        ui.weak("No editor selected");
    }
}
impl crate::Browser {
    pub fn launch_external(&mut self) {
        if let Some(p) = self.desk.external.as_deref().filter(|p| valid(p)) {
            if let Err(e) = open(p, self.selection()) {
                self.desk.message = e;
            }
        } else {
            self.general_settings();
        }
    }
}
fn launch_command(app: &Path, files: Vec<PathBuf>) -> Result<std::process::Command, String> {
    let files = files
        .iter()
        .map(|file| file.canonicalize())
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;
    if files.is_empty() {
        return Err("Select a photo first".into());
    }
    if files.iter().any(|p| !p.is_file()) {
        return Err("Select individual photo files.".into());
    }
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("/usr/bin/open");
        c.arg("-a").arg(app);
        c
    };
    #[cfg(not(target_os = "macos"))]
    let mut cmd = std::process::Command::new(app);
    cmd.args(files);
    Ok(cmd)
}
pub fn open(app: &Path, files: Vec<PathBuf>) -> Result<(), String> {
    let mut child = launch_command(app, files)?
        .spawn()
        .map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
#[test]
fn originals_are_separate_arguments() {
    use std::ffi::OsStr;
    let app = Path::new("Photo editor/Editor.exe");
    let paths = ["samples/Canon EOS 350D.CR2", "samples/Nikon D40X.NEF"].map(PathBuf::from);
    assert!(launch_command(app, vec![]).is_err());
    assert!(launch_command(app, vec![PathBuf::from("samples")]).is_err());
    assert!(launch_command(app, vec![PathBuf::from("samples/no-such-file.nef")]).is_err());
    if paths.iter().all(|p| p.exists()) {
        let cmd = launch_command(app, paths.to_vec()).unwrap();
        let args = cmd.get_args().collect::<Vec<&OsStr>>();
        let expected = paths.map(|p| p.canonicalize().unwrap());
        assert!(args.ends_with(&expected.each_ref().map(|p| p.as_os_str())));
        #[cfg(not(target_os = "macos"))]
        assert_eq!(cmd.get_program(), app);
    }
}
