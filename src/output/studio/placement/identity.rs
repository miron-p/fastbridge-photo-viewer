use super::*;

// Ordinary reviews follow the photo path just as decoding does. Imported
// receipts deliberately use the stricter no-links policy in check_import.
pub(super) fn stamp(path: &Path) -> Result<Stamp> {
    develop::file_id(path)
        .map(Stamp::Edited)
        .map_err(|e| format!("{e}. Repeat the dry run."))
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
