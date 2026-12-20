//! Explicit external editor launch. Never locate executables relative to a photo.
use std::path::{Path, PathBuf};
#[cfg(windows)]
fn registered() -> Option<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegGetValueW(
            key: isize,
            sub: *const u16,
            value: *const u16,
            flags: u32,
            ty: *mut u32,
            data: *mut u16,
            len: *mut u32,
        ) -> i32;
    }
    let sub: Vec<_> = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\Photoshop.exe"
        .encode_utf16()
        .chain([0])
        .collect();
    let mut buf = vec![0u16; 32768];
    let mut len = (buf.len() * 2) as u32;
    // HKLM · REG_SZ / REG_EXPAND_SZ. The supplied byte length includes NUL.
    if unsafe {
        RegGetValueW(
            0x80000002u32 as i32 as isize,
            sub.as_ptr(),
            std::ptr::null(),
            6,
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            &mut len,
        )
    } != 0
    {
        return None;
    }
    let path = PathBuf::from(OsString::from_wide(
        &buf[..buf.iter().position(|v| *v == 0)?],
    ));
    (path.is_absolute()
        && path.file_name()?.eq_ignore_ascii_case("Photoshop.exe")
        && path.is_file())
    .then_some(path)
}
#[cfg(any(windows, target_os = "macos"))]
fn find() -> Option<PathBuf> {
    #[cfg(windows)]
    if let Some(path) = registered() {
        return Some(path);
    }
    #[cfg(windows)]
    let base = PathBuf::from(std::env::var_os("ProgramFiles")?).join("Adobe");
    #[cfg(target_os = "macos")]
    let base = PathBuf::from("/Applications");
    std::fs::read_dir(base)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|s| s.to_string_lossy().starts_with("Adobe Photoshop "))
        })
        .filter_map(|p| {
            #[cfg(windows)]
            let exe = p.join("Photoshop.exe");
            #[cfg(target_os = "macos")]
            let exe = p.join(p.file_name()?).with_extension("app");
            exe.exists().then_some(exe)
        })
        .max()
}
pub fn installed() -> Option<&'static Path> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        static APP: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        APP.get_or_init(find).as_deref()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    None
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
    let app = Path::new("Adobe Photoshop 2027/Photoshop.exe");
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
