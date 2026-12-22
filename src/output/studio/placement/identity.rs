use super::*;

// Ordinary reviews follow the photo path just as decoding does. Imported
// receipts deliberately use the stricter no-links policy in check_import.
pub(super) fn stamp(path: &Path) -> Result<Stamp> {
    identity(path)
        .map(Stamp::Edited)
        .map_err(|e| format!("{} · {e}. Repeat the dry run.", name(path)))
}

#[cfg(unix)]
fn identity(path: &Path) -> std::io::Result<crate::metadata::PhotoId> {
    use std::os::unix::fs::MetadataExt;
    let m = path.metadata()?;
    if !m.is_file() {
        return Err(std::io::Error::other("Not a regular photo file"));
    }
    let modified = (m.mtime() as u64)
        .wrapping_mul(1_000_000_000)
        .wrapping_add(m.mtime_nsec() as u64);
    Ok((m.dev(), m.ino(), m.len(), modified))
}

#[cfg(windows)]
fn identity(path: &Path) -> std::io::Result<crate::metadata::PhotoId> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_READ_ATTRIBUTES, GetFileInformationByHandle,
    };
    // Request attributes only, so checking an online-only placeholder does
    // not request its contents. Take every field from the same open handle.
    let file = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file owns the handle through the call and info is writable.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let pair = |hi: u32, lo: u32| (u64::from(hi) << 32) | u64::from(lo);
    let time = info.ftLastWriteTime;
    Ok((
        u64::from(info.dwVolumeSerialNumber),
        pair(info.nFileIndexHigh, info.nFileIndexLow),
        pair(info.nFileSizeHigh, info.nFileSizeLow),
        pair(time.dwHighDateTime, time.dwLowDateTime),
    ))
}

#[test]
fn replacement_with_preserved_length_and_mtime_invalidates_review() {
    let dir = std::env::temp_dir().join(format!("fastbridge-placement-id-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let photo = dir.join("target.jpg");
    let replacement = dir.join("new.jpg");
    fs::write(&photo, b"before").unwrap();
    let old = stamp(&photo).unwrap();
    let modified = photo.metadata().unwrap().modified().unwrap();
    PlacementGuard::check_path(&photo, old).unwrap();
    #[cfg(unix)]
    let alias = dir.join("alias.jpg");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&photo, &alias).unwrap();
        PlacementGuard::check_path(&alias, old).unwrap();
    }
    // Keep both files alive so the filesystem cannot reuse the original ID.
    fs::write(&replacement, b"change").unwrap();
    fs::File::options()
        .write(true)
        .open(&replacement)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    fs::rename(&photo, dir.join("old.jpg")).unwrap();
    fs::rename(&replacement, &photo).unwrap();
    assert_eq!(photo.metadata().unwrap().modified().unwrap(), modified);
    assert_eq!(photo.metadata().unwrap().len(), 6);
    assert!(PlacementGuard::check_path(&photo, old).is_err());
    #[cfg(unix)]
    assert!(PlacementGuard::check_path(&alias, old).is_err());
    fs::remove_dir_all(dir).unwrap();
}
