//! An unplugged volume can leave an ordinary writable directory at its mount point.
//! Only create subdirectories under the same root that was checked for capacity.
use super::*;

pub(super) struct Root {
    path: PathBuf,
    id: (u64, u64),
}

#[cfg(unix)]
pub(crate) fn directory_id(path: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = path.symlink_metadata()?;
    if !m.is_dir() {
        return Err(io::Error::other("Expected a directory"));
    }
    Ok((m.dev(), m.ino()))
}

#[cfg(windows)]
pub(crate) fn directory_id(path: &Path) -> io::Result<(u64, u64)> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::*;
    let handle = File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is live and info is writable until the call returns.
    if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)
        != FILE_ATTRIBUTE_DIRECTORY
    {
        return Err(io::Error::other("Expected a regular directory"));
    }
    Ok((
        info.dwVolumeSerialNumber as u64,
        (info.nFileIndexHigh as u64) << 32 | info.nFileIndexLow as u64,
    ))
}

pub(super) fn capture(dirs: &[PathBuf]) -> Result<Vec<Root>> {
    dirs.iter()
        .map(|path| {
            Ok(Root {
                path: path.clone(),
                id: directory_id(path)
                    .map_err(|e| format!("Cannot verify {} ({e})", path.display()))?,
            })
        })
        .collect()
}

impl Root {
    pub(super) fn check(&self) -> Result<()> {
        if directory_id(&self.path).ok() != Some(self.id) {
            return Err(format!(
                "Import destination changed or disconnected. Check {}",
                self.path.display()
            ));
        }
        Ok(())
    }

    pub(super) fn prepare(&self, parent: &Path) -> Result<()> {
        let rel = parent
            .strip_prefix(&self.path)
            .map_err(|_| "Unexpected copy destination")?;
        self.check()?;
        let mut path = self.path.clone();
        for part in rel.components() {
            let std::path::Component::Normal(name) = part else {
                return Err("Invalid copy destination".into());
            };
            path.push(name);
            if !path.try_exists().map_err(err)? {
                fs::create_dir(&path).map_err(err)?;
            }
            if library::is_link(&path) || !path.is_dir() {
                return Err("Destination contains a link or unavailable folder".into());
            }
        }
        Ok(())
    }
}
