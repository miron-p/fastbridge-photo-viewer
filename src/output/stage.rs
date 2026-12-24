//! Publish only the file created by this encoder in the reviewed directory.
use super::*;
use std::fs::File;

#[cfg(unix)]
pub(crate) fn handle_id(file: &File) -> Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata().map_err(err)?;
    Ok((m.dev(), m.ino()))
}

#[cfg(windows)]
pub(crate) fn handle_id(file: &File) -> Result<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the encoder still owns the file and i is writable for this call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut i) } == 0 {
        return Err(err(std::io::Error::last_os_error()));
    }
    Ok((
        u64::from(i.dwVolumeSerialNumber),
        u64::from(i.nFileIndexHigh) << 32 | u64::from(i.nFileIndexLow),
    ))
}

pub(crate) fn write(
    path: &Path,
    check: impl Fn() -> Result<()>,
    encode: impl FnOnce(&mut File) -> Result<()>,
) -> Result<()> {
    write_checked(path, None, check, encode).map(|_| ())
}

// Deliver may update a previously reviewed file. All other exports require
// a free name. Return the staged handle's identity for safe rollback.
pub(crate) fn write_checked(
    path: &Path,
    replace: Option<crate::metadata::PhotoId>,
    check: impl Fn() -> Result<()>,
    encode: impl FnOnce(&mut File) -> Result<()>,
) -> Result<(u64, u64)> {
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let folder = || crate::ingest::directory_id(&parent.canonicalize().map_err(err)?).map_err(err);
    let reviewed = folder()?;
    check()?;
    let temp = path.with_extension(format!(
        "{}.{}.{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(err)?
            .as_nanos(),
        SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    // Verified copies read back through the same handle before publication.
    let mut file = File::options().create_new(true).read(true).write(true).open(&temp).map_err(err)?;
    let id = handle_id(&file)?;
    let ours = || {
        folder().ok() == Some(reviewed) && rename::identity(&temp).is_ok_and(|t| (t.0, t.1) == id)
    };
    let result = encode(&mut file).and_then(|_| file.sync_all().map_err(err));
    drop(file);
    #[cfg(windows)]
    let mut published = id;
    let result = result.and_then(|_| {
        check()?;
        if !ours() {
            return Err(
                "Export destination or temporary file changed. Check the drive and try again."
                    .into(),
            );
        }
        if let Some(expected) = replace {
            if rename::identity(path)? != expected {
                return Err("Destination changed. Reload or choose a new location.".into());
            }
            return fs::rename(&temp, path).map_err(err);
        }
        #[cfg(windows)]
        {
            // Windows exFAT can assign a different file index on rename.
            // Keep a handle across the move so rollback never adopts an
            // unrelated replacement by reopening the destination path.
            let staged = File::open(&temp).map_err(err)?;
            if handle_id(&staged)? != id {
                return Err("Temporary export changed before publication.".into());
            }
            rename::mv(&temp, path)?;
            // The move is committed. An unavailable ID disables cleanup.
            published = handle_id(&staged).unwrap_or_default();
            Ok(())
        }
        #[cfg(not(windows))]
        {
            fs::hard_link(&temp, path).map_err(err)
        }
    });
    if (result.is_err() || cfg!(not(windows))) && ours() {
        let _ = fs::remove_file(temp);
    }
    #[cfg(not(windows))]
    let published = id;
    result.map(|_| published)
}

#[test]
fn export_does_not_publish_or_remove_replacement_files() {
    let dir = std::env::temp_dir().join(format!("fb-stage-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let target = dir.join("proof.jpg");
    let staged = || fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    let mut replacement = PathBuf::new();
    let result = write(
        &target,
        || Ok(()),
        |file| {
            file.write_all(b"first").map_err(err)?;
            replacement = staged();
            fs::rename(&replacement, dir.join("old")).unwrap();
            fs::write(&replacement, b"new").unwrap();
            Ok(())
        },
    );
    assert!(result.is_err() && !target.exists());
    assert_eq!(fs::read(&replacement).unwrap(), b"new");
    fs::remove_file(replacement).unwrap();
    fs::remove_file(dir.join("old")).unwrap();
    let stopped = std::cell::Cell::new(false);
    assert!(
        write(
            &target,
            || if stopped.get() {
                Err("Stopped".into())
            } else {
                Ok(())
            },
            |file| {
                file.write_all(b"cancelled").map_err(err)?;
                stopped.set(true);
                Ok(())
            }
        )
        .is_err()
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    assert!(
        write(
            &target,
            || Ok(()),
            |file| {
                file.write_all(b"photo").map_err(err)?;
                fs::write(&target, b"existing").unwrap();
                Ok(())
            }
        )
        .is_err()
    );
    assert_eq!(fs::read(&target).unwrap(), b"existing");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn replacing_folder_after_flush_protects_the_new_drives_matching_file() {
    let dir = std::env::temp_dir().join(format!("fb-volume-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let dest = dir.join("dest");
    let old = dir.join("disconnected");
    fs::create_dir(&dest).unwrap();
    let target = dest.join("proof.pdf");
    let flushed = std::cell::Cell::new(false);
    let result = write(
        &target,
        || {
            if flushed.get() {
                let item = fs::read_dir(&dest)
                    .unwrap()
                    .next()
                    .unwrap()
                    .unwrap()
                    .file_name();
                fs::rename(&dest, &old).unwrap();
                fs::create_dir(&dest).unwrap();
                fs::write(dest.join(item), b"another drive").unwrap();
            }
            Ok(())
        },
        |out| {
            out.write_all(b"first drive").map_err(err)?;
            flushed.set(true);
            Ok(())
        },
    );
    assert!(result.is_err() && !target.exists());
    for (folder, expected) in [(old, "first drive"), (dest, "another drive")] {
        let path = fs::read_dir(folder)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(fs::read(path).unwrap(), expected.as_bytes());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn rollback_receipt_identifies_the_published_file() {
    let dir = std::env::temp_dir().join(format!("fb-receipt-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("thumbnail.jpg");
    let receipt = write_checked(
        &path,
        None,
        || Ok(()),
        |file| file.write_all(b"proof").map_err(err),
    )
    .unwrap();
    let current = rename::identity(&path).unwrap();
    assert_eq!(receipt, (current.0, current.1));
    fs::remove_dir_all(dir).unwrap();
}
