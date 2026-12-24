//! Verify each temporary copy before publication. Undo only the current
//! photo family on a recoverable error, keeping completed families intact.
use super::*;
use std::io::{Read, Seek};

fn family(path: &Path) -> String {
    let stem = Path::new(path.file_stem().unwrap_or_default());
    let key =
        if matches!(decode::extension(path).as_str(), "xmp" | "acr") && decode::supported(stem) {
            stem.file_stem().unwrap_or_default()
        } else {
            stem.as_os_str()
        };
    key.to_string_lossy().to_lowercase()
}

fn publish(step: &Step, folder: (u64, u64)) -> Result<crate::metadata::PhotoId> {
    let check = || {
        if linked(&step.from)
            || linked(step.to.parent().ok_or("Missing destination")?)
            || crate::ingest::directory_id(step.to.parent().ok_or("Missing destination")?)
                .map_err(err)?
                != folder
            || rename::identity(&step.from)? != step.id
        {
            return Err("Source or destination changed.".into());
        }
        Ok(())
    };
    let id = crate::output::stage::write_checked(&step.to, None, check, |dest| {
        let mut src = fs::File::open(&step.from).map_err(err)?;
        let count = std::io::copy(&mut src, &mut *dest).map_err(err)?;
        if count != step.id.2 {
            return Err("Source size changed.".into());
        }
        src.rewind().map_err(err)?;
        dest.rewind().map_err(err)?;
        let mut left = vec![0; 128 * 1024];
        let mut right = vec![0; left.len()];
        loop {
            let n = src.read(&mut left).map_err(err)?;
            if n == 0 {
                break;
            }
            dest.read_exact(&mut right[..n]).map_err(err)?;
            if left[..n] != right[..n] {
                return Err("The copy differs from its source.".into());
            }
        }
        if dest.read(&mut right).map_err(err)? != 0 {
            return Err("Unexpected data at end of copy.".into());
        }
        Ok(())
    })?;
    let stamp = rename::identity(&step.to)?;
    if id == (0, 0) || (stamp.0, stamp.1) != id || stamp.2 != step.id.2 {
        return Err("Could not confirm published file identity. Inspect the destination.".into());
    }
    Ok(stamp)
}

pub(super) fn run(steps: &[Step]) -> Result<()> {
    let dir = steps
        .first()
        .and_then(|s| s.to.parent())
        .ok_or("Missing destination")?;
    let folder = crate::ingest::directory_id(dir).map_err(err)?;
    let mut groups = std::collections::BTreeMap::new();
    for step in steps {
        groups
            .entry(family(&step.from))
            .or_insert_with(Vec::new)
            .push(step);
    }
    for (completed, mut group) in groups.into_values().enumerate() {
        // Make companion files available before a watcher sees the photo.
        group.sort_by_key(|s| decode::supported(&s.from));
        let mut copies: Vec<(&Path, crate::metadata::PhotoId)> = Vec::new();
        for step in group {
            match publish(step, folder) {
                Ok(stamp) => copies.push((&step.to, stamp)),
                Err(reason) => {
                    let mut retained = Vec::new();
                    for (path, stamp) in copies.into_iter().rev() {
                        if linked(path)
                            || crate::ingest::directory_id(dir).ok() != Some(folder)
                            || rename::identity(path).ok() != Some(stamp)
                            || fs::remove_file(path).is_err()
                        {
                            retained.push(path.display().to_string());
                        }
                    }
                    let review = if retained.is_empty() {
                        String::new()
                    } else {
                        format!(" Check retained files: {}", retained.join(", "))
                    };
                    return Err(format!(
                        "{completed} complete groups. Copy stopped at {} â€¢ {reason}{review}",
                        step.to.display()
                    ));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn failed_photo_preserves_other_families_and_existing_destination() {
    let root = std::env::temp_dir().join(format!(
        "fb-copy-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let dest = root.join("dest");
    fs::create_dir_all(&dest).unwrap();
    for name in ["a.nef", "a.acr", "b.nef", "b.NEF.XMP", "b.ACR"] {
        fs::write(root.join(name), name).unwrap();
    }
    let photos = [root.join("a.nef"), root.join("b.nef")];
    let steps = plan(&photos, &dest, Action::Copy).unwrap();
    assert_eq!(steps.len(), 5);
    fs::write(dest.join("b.nef"), b"concurrent").unwrap();
    assert!(run(&steps).is_err());
    assert_eq!(fs::read(dest.join("b.nef")).unwrap(), b"concurrent");
    assert_eq!(fs::read(dest.join("a.acr")).unwrap(), b"a.acr");
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 3);
    assert!(
        steps
            .iter()
            .all(|s| rename::identity(&s.from).unwrap() == s.id)
    );
    fs::remove_dir_all(root).unwrap();
}
