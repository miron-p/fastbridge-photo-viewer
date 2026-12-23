use super::*;
#[cfg(windows)]
pub(super) fn free(root: &Path) -> Result<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide = root
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let mut bytes = 0;
    // SAFETY: NUL terminated path and writable free space buffer.
    if unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(err(io::Error::last_os_error()));
    }
    let mut hash = 0u64;
    for c in root
        .components()
        .take(1)
        .flat_map(|c| c.as_os_str().encode_wide())
    {
        hash = hash.wrapping_mul(31).wrapping_add(u64::from(c))
    }
    Ok((hash, bytes))
}
#[cfg(unix)]
fn free(root: &Path) -> Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let volume = root.metadata().map_err(err)?.dev();
    let result = std::process::Command::new("/bin/df")
        .arg("-Pk")
        .arg(root)
        .env("LC_ALL", "C")
        .output()
        .map_err(err)?;
    let available = std::str::from_utf8(&result.stdout)
        .ok()
        .and_then(|s| s.lines().nth(1))
        .and_then(|s| s.split_whitespace().nth(3))
        .and_then(|s| s.parse::<u64>().ok())
        .ok_or("Cannot read destination space")?;
    Ok((volume, available.saturating_mul(1024)))
}
pub(super) fn capacity(
    dirs: &[PathBuf],
    settings: &Settings,
    files: &[Entry],
    work: &Work,
) -> Result<()> {
    let mut volumes = HashMap::new();
    for dir in dirs {
        let (volume, bytes) = free(dir)?;
        let remaining = volumes.entry(volume).or_insert(bytes);
        for e in files {
            work.active()?;
            let out = dir.join(relative(settings, e)?);
            if !out.try_exists().map_err(err)? {
                *remaining = remaining.checked_sub(e.id.2).ok_or_else(|| {
                    format!(
                        "Insufficient free space on {} • {} available",
                        dir.display(),
                        size(bytes)
                    )
                })?;
            }
        }
    }
    Ok(())
}
// A shortened final path may be an interrupted copy or a different photo.
// Never mutate it. First prove it is an exact prefix, then build a separate
// verified recovery in a sibling tree and keep both paths visible.
#[derive(PartialEq)]
struct Target {
    path: PathBuf,
    prefix: Option<(PathBuf, Id)>,
    existing: Option<Id>,
}
fn target(dir: &Path, rel: &Path, e: &Entry, work: &Work) -> Result<Target> {
    let mut prefix: Option<(PathBuf, Id)> = None;
    for attempt in 0..=32 {
        work.active()?;
        let path = match attempt {
            0 => dir.join(rel),
            1 => dir.join("FastBridge Recovered").join(rel),
            n => dir.join(format!("FastBridge Recovered ({n})")).join(rel),
        };
        if !path.try_exists().map_err(err)? {
            return Ok(Target {
                path,
                prefix,
                existing: None,
            });
        }
        let id = identity(&path)?;
        if id.2 > e.id.2
            || !equal_streams(
                File::open(&e.src).map_err(err)?.take(id.2),
                File::open(&path).map_err(err)?,
                work,
            )?
        {
            return Err(format!("Different file preserved • {}", path.display()));
        }
        check(&path, id)?;
        if id.2 == e.id.2 {
            return Ok(Target {
                path,
                prefix,
                existing: Some(id),
            });
        }
        // Interrupted recovery attempts can themselves be shorter. Reuse
        // only the longest matching prefix, never overwrite a prior attempt.
        if prefix.as_ref().is_none_or(|(_, prior)| id.2 > prior.2) {
            prefix = Some((path, id));
        }
    }
    Err(format!(
        "Too many interrupted recovery attempts • {}",
        rel.display()
    ))
}
fn inspect(dirs: &[PathBuf], settings: &Settings, e: &Entry, work: &Work) -> Result<Vec<Target>> {
    check(&e.src, e.id)?;
    let rel = relative(settings, e)?;
    let plan = dirs
        .iter()
        .map(|dir| target(dir, &rel, e, work))
        .collect::<Result<Vec<_>>>()?;
    check(&e.src, e.id)?;
    Ok(plan)
}
struct Repair {
    primary: (PathBuf, Id),
    completed: Vec<(bool, PathBuf, Id)>,
}

fn copy_plan(roots: &[drive::Root], e: &Entry, plan: Vec<Target>, work: &Work) -> Result<Repair> {
    if roots.is_empty() || plan.len() != roots.len() {
        return Err("Missing repair destination. Review copies again.".into());
    }
    for root in roots {
        root.check()?;
    }
    let mut completed = vec![];
    let mut verified = vec![];
    for (root, t) in roots.iter().zip(plan) {
        work.active()?;
        let id = if let Some(id) = t.existing {
            id
        } else {
            let id = copy_parts(
                root,
                e,
                &t.path,
                work,
                t.prefix.as_ref().map(|(p, id)| (p.as_path(), *id)),
            )?;
            completed.push((t.prefix.is_some(), t.path.clone(), id));
            id
        };
        verified.push((t.path, id));
    }
    for (root, (p, id)) in roots.iter().zip(&verified) {
        root.check()?;
        check(p, *id)?;
    }
    check(&e.src, e.id)?;
    Ok(Repair {
        primary: verified.swap_remove(0),
        completed,
    })
}
pub(super) struct Review {
    roots: Vec<drive::Root>,
    dirs: Vec<PathBuf>,
    plans: Vec<(Entry, Vec<Target>)>,
    pub writes: usize,
    pub total: u64,
}
impl Review {
    fn capacity(&self) -> Result<()> {
        let mut volumes = HashMap::new();
        for (i, dir) in self.dirs.iter().enumerate() {
            let (volume, bytes) = free(dir)?;
            let remaining = volumes.entry(volume).or_insert(bytes);
            for (e, plan) in &self.plans {
                if plan[i].existing.is_none() {
                    *remaining = remaining.checked_sub(e.id.2).ok_or_else(|| {
                        format!(
                            "Insufficient space for all reviewed repairs on {}",
                            dir.display()
                        )
                    })?;
                }
            }
        }
        Ok(())
    }
    pub fn confirm(self, settings: &Settings, work: &Work) -> Result<Outcome> {
        work.active()?;
        if self.dirs != targets(settings)? {
            return Err("Destination changed. Review copies again.".into());
        }
        for root in &self.roots {
            root.check()?;
        }
        self.capacity()?;
        let mut report = Report {
            transfer_root: Some(self.dirs[0].clone()),
            ..Default::default()
        };
        let mut imports = crate::order::ImportTimes::default();
        let mut repaired = 0;
        let mut resumed = 0;
        work.total.store(self.plans.len(), Ordering::Relaxed);
        for (e, plan) in self.plans {
            if work.active().is_err() {
                break;
            }
            work.progress(&e.src);
            let result = inspect(&self.dirs, settings, &e, work).and_then(|now| {
                if now != plan {
                    return Err("Files changed since review. Check copies again.".into());
                }
                copy_plan(&self.roots, &e, now, work)
            });
            let disconnected = result.is_err()
                && (!settings.root.is_dir() || self.roots.iter().any(|root| root.check().is_err()));
            match result {
                Ok(repair) => {
                    // Only hand off fully verified pairs. Recovery is never a
                    // cleanup receipt, even when it filled a missing primary.
                    if decode::supported(&repair.primary.0) {
                        report.recovered.push(repair.primary);
                    }
                    for (recovery, p, id) in repair.completed {
                        imports.verified(&p, id);
                        if recovery {
                            resumed += 1;
                        } else {
                            repaired += 1;
                        }
                        report.lines.push(format!("Verified • {}", p.display()));
                    }
                }
                Err(reason) => report.lines.push(format!("{} • {reason}", e.src.display())),
            }
            report.checked += 1;
            work.tick();
            if disconnected {
                report.stopped = true;
                report.lines.insert(
                    0,
                    "Drive disconnected or changed. Reconnect and review copies again.".into(),
                );
                break;
            }
        }
        imports.save();
        report.lines.insert(0, format!("{repaired} missing copies filled • {resumed} partials recovered separately • originals retained"));
        if work.active().is_err() {
            report.stopped = true;
            report.lines.insert(
                0,
                "Stopped • review copies again to resume. Existing attempts are preserved.".into(),
            );
        }
        Ok(Outcome::Report(report))
    }
}
pub(super) fn review(settings: &Settings, files: Vec<Entry>, work: &Work) -> Result<Outcome> {
    let dirs = targets(settings)?;
    let mut review = Review {
        roots: drive::capture(&dirs)?,
        dirs,
        plans: vec![],
        writes: 0,
        total: 0,
    };
    let mut report = Report::default();
    let (mut absent, mut complete, mut blocked) = (0, 0, 0);
    work.total.store(files.len(), Ordering::Relaxed);
    for e in files {
        work.active()?;
        work.progress(&e.src);
        match inspect(&review.dirs, settings, &e, work) {
            Ok(plan)
                if plan
                    .iter()
                    .all(|t| t.existing.is_none() && t.prefix.is_none()) =>
            {
                absent += 1
            }
            Ok(plan) if plan.iter().all(|t| t.existing.is_some()) => {
                complete += 1;
                for t in plan.iter().filter(|t| t.prefix.is_some()) {
                    report
                        .lines
                        .push(format!("Already recovered • {}", t.path.display()));
                }
            }
            Ok(plan) => {
                for t in plan.iter().filter(|t| t.existing.is_none()) {
                    let action = if let Some((_, id)) = &t.prefix {
                        format!("Recover from {} prefix", size(id.2))
                    } else {
                        "Fill missing copy".into()
                    };
                    review.writes += 1;
                    review.total = review.total.saturating_add(e.id.2);
                    report.lines.push(format!(
                        "{action} • {} → {}",
                        e.src.display(),
                        t.path.display()
                    ));
                }
                review.plans.push((e, plan));
            }
            Err(reason) => {
                blocked += 1;
                report
                    .lines
                    .push(format!("Preserved • {} • {reason}", e.src.display()));
            }
        }
        report.checked += 1;
        work.tick();
    }
    work.active()?;
    report.lines.insert(
        0,
        format!("{complete} complete • {absent} never copied • {blocked} conflicts or errors"),
    );
    report.repair = Some(Box::new(review));
    Ok(Outcome::Report(report))
}
