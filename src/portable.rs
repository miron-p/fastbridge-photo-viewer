//! Resolve development assets and separate portable user data relative to
//! the executable. Never search a selected photo folder for launch settings.
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};
fn root(exe: &Path) -> Option<&Path> {
    let bin = exe.parent()?;
    let target = bin.parent()?;
    if target.file_name()? != "target"
        || !matches!(
            bin.file_name()?.to_str()?,
            "release" | "linux-release" | "debug"
        )
    {
        return None;
    }
    target.parent()
}
pub(crate) fn data() -> Option<std::ffi::OsString> {
    static HOME: OnceLock<Option<PathBuf>> = OnceLock::new();
    HOME.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        let path = exe.parent()?.join("portable.flag");
        if !path.is_file() {
            return None;
        }
        Some(root(&exe).unwrap_or(exe.parent()?).join("UserData"))
    })
    .as_ref()
    .map(|p| p.as_os_str().to_owned())
}
pub(crate) fn samples() -> Option<&'static Path> {
    static SAMPLES: OnceLock<Option<PathBuf>> = OnceLock::new();
    SAMPLES
        .get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let path = root(&exe)?.join("samples");
            path.is_dir().then_some(path)
        })
        .as_deref()
}
#[test]
fn bundle_paths_are_relative_to_executable() {
    for name in ["release", "linux-release", "debug"] {
        assert_eq!(
            root(&Path::new("bundle/target").join(name).join("grainstride")),
            Some(Path::new("bundle"))
        );
    }
    assert!(root(Path::new("other/photos/editor")).is_none());
}
