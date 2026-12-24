//! File identity for open documents and Workflow placement checks.
//! Follow links like the decoder. Imported receipts use stricter path checks.
use super::*;

pub(crate) fn file_id(path: &Path) -> Result<crate::metadata::PhotoId> {
    identity(path).map_err(|e| format!("{} · {e}", name(path)))
}

pub(crate) fn same_photo(a: crate::metadata::PhotoId, b: crate::metadata::PhotoId) -> bool {
    // Network filesystems may return a zero file index for every photo.
    a.1 != 0 && a.0 == b.0 && a.1 == b.1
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
fn replacing_a_draft_with_same_timestamp_rolls_back_the_whole_save() {
    let dir = std::env::temp_dir().join(format!("fastbridge-draft-id-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let first = dir.join("first.jpg");
    let second = dir.join("second.jpg");
    let substitute = dir.join("substitute.jpg");
    std::fs::write(&first, b"photo1").unwrap();
    std::fs::write(&second, b"photo2").unwrap();
    std::fs::write(&substitute, b"photo3").unwrap();
    let id = file_id(&second).unwrap();
    let s = stamp(&second).unwrap();
    let modified = second.metadata().unwrap().modified().unwrap();
    std::fs::File::options()
        .write(true)
        .open(&substitute)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    // Preserve the old directory entry until the check so the ID can't be recycled.
    let moved = dir.join("moved.jpg");
    std::fs::rename(&second, &moved).unwrap();
    std::fs::rename(&substitute, &second).unwrap();
    assert_eq!(file_id(&moved).unwrap(), id);
    assert_eq!(stamp(&second).unwrap(), s);
    assert_ne!(file_id(&second).unwrap(), id);

    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE recipes(path BLOB PRIMARY KEY,v TEXT NOT NULL)")
        .unwrap();
    let original = Recipe::default();
    let changed = Recipe {
        exposure: 1.,
        ..Default::default()
    };
    let tx = db.transaction().unwrap();
    persist_draft(
        &tx,
        &first,
        stamp(&first).unwrap(),
        file_id(&first).unwrap(),
        &original,
        false,
        &changed,
    )
    .unwrap();
    let error = persist_draft(&tx, &second, s, id, &original, false, &changed).unwrap_err();
    assert!(error.contains("changed elsewhere"));
    drop(tx);
    let count: usize = db
        .query_row("SELECT COUNT(*) FROM recipes", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
    std::fs::remove_dir_all(dir).unwrap();
}
