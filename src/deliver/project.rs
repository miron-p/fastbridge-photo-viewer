use super::*;
use std::{
    fs,
    io::{Read, Write},
    time::UNIX_EPOCH,
};

pub(super) type Result<T> = std::result::Result<T, String>;
pub(super) fn err(e: impl ToString) -> String {
    e.to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Revision {
    bytes: u64,
    modified: u128,
    recipe: u64,
    version: Option<String>,
    edge: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Publication {
    pub revision: Revision,
    pub output: PathBuf,
    pub hash: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Item {
    pub id: u64,
    pub path: PathBuf,
    pub version: Option<String>,
    // The name is a display hint for identified copies. Older projects can
    // still confirm a named recipe by its original name and edit digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_hash: Option<u64>,
    // Keep Workflow's verified source through private project saves until
    // the first successful site publication. Never include it in client HTML.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow_source: Option<crate::metadata::PhotoId>,
    pub caption: String,
    pub published: Vec<Publication>,
}
#[derive(Clone, Debug)]
pub(crate) struct CopyCheck {
    pub digest: u64,
    pub id: Option<String>,
}

pub(crate) fn resolve_copy(
    file: &Path,
    version: &str,
    check: Option<&CopyCheck>,
    legacy: impl FnOnce(&Path) -> Result<std::collections::BTreeMap<String, develop::Recipe>>,
) -> Result<develop::Recipe> {
    match check {
        Some(CopyCheck {
            id: Some(id),
            digest,
        }) => {
            let (current, recipe) = develop::versions::delivery_by_id(file, id)?;
            if copy_hash(&recipe)? != *digest {
                return Err(format!(
                    "Copy “{current}” changed. Review it in Project → Copy before output."
                ));
            }
            Ok(recipe)
        }
        other => verified_copy(version, other.map(|c| c.digest), legacy(file)?),
    }
}

pub(crate) fn verified_copy(
    name: &str,
    expected: Option<u64>,
    mut copies: std::collections::BTreeMap<String, develop::Recipe>,
) -> Result<develop::Recipe> {
    let recipe = copies.remove(name).ok_or_else(|| {
        format!("Copy “{name}” missing or renamed. Choose it again in Project → Copy.")
    })?;
    let Some(expected) = expected else {
        return Err(format!(
            "Confirm legacy copy “{name}” in Project → Copy before output."
        ));
    };
    if copy_hash(&recipe)? != expected {
        return Err(format!(
            "Copy “{name}” changed. Review it in Project → Copy before output."
        ));
    }
    Ok(recipe)
}
pub(super) type Choice = Option<(String, u64, String)>;

impl Item {
    pub fn display_label(&self) -> String {
        match &self.version {
            Some(v) => format!("{v} · {}", name(&self.path)),
            None => name(&self.path),
        }
    }

    pub fn matches_choice(&self, choice: &Choice) -> bool {
        match choice {
            None => self.version.is_none(),
            Some((name, _, id)) => self
                .copy_id
                .as_ref()
                .map_or_else(|| self.version.as_ref() == Some(name), |old| old == id),
        }
    }

    pub fn file(&self, dir: &Path) -> PathBuf {
        dir.join(format!("Photo-{:05}.jpg", self.id))
    }
    pub fn publication(&self, dir: &Path) -> Option<&Publication> {
        let file = self.file(dir);
        self.published.iter().find(|p| p.output == file)
    }
    pub fn record(&mut self, p: Publication) {
        self.published.retain(|prev| prev.output != p.output);
        self.published.push(p);
    }
    fn copy_check(&self) -> Option<CopyCheck> {
        Some(CopyCheck {
            digest: self.copy_hash?,
            id: self.copy_id.clone(),
        })
    }

    pub fn current(&self, edge: u32) -> Result<(Revision, develop::Recipe)> {
        let meta = fs::metadata(&self.path).map_err(err)?;
        let recipe = match &self.version {
            Some(v) => resolve_copy(
                &self.path,
                v,
                self.copy_check().as_ref(),
                develop::versions::delivery_versions,
            )?,
            None => develop::saved_recipe(&self.path)?,
        };
        Ok((
            Revision {
                bytes: meta.len(),
                modified: meta
                    .modified()
                    .map_err(err)?
                    .duration_since(UNIX_EPOCH)
                    .map_err(err)?
                    .as_nanos(),
                recipe: copy_hash(&recipe)?,
                version: self.version.clone(),
                edge,
            },
            recipe,
        ))
    }
}
pub(super) fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
    })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Project {
    format: u32,
    next: u64,
    pub items: Vec<Item>,
    pub edge: u32,
    #[serde(default)]
    pub web: web::Proof,
}
impl Default for Project {
    fn default() -> Self {
        Self {
            format: 1,
            next: 1,
            items: vec![],
            edge: 2400,
            web: Default::default(),
        }
    }
}
const LIMIT: u64 = 16 << 20;
pub(super) struct WorkflowRows<'a> {
    pub items: Vec<&'a Item>,
    edge: u32,
}
impl WorkflowRows<'_> {
    pub fn workflow_source(&self) -> Result<develop::Recipe> {
        let first = self
            .items
            .first()
            .ok_or("Add photos before starting Workflow.")?;
        first.current(self.edge).map(|(_, recipe)| recipe)
    }
    pub fn workflow_copies(&self) -> Vec<Option<(String, Option<CopyCheck>)>> {
        self.items
            .iter()
            .map(|item| Some((item.version.clone()?, item.copy_check())))
            .collect()
    }
}
impl Project {
    // Workflow supplies validated, ordered slots. Avoid a quadratic search for
    // each version and never inherit a previous project's proof numbers.
    pub(super) fn from_site_rows(rows: Vec<super::workflow::SiteRow>) -> Self {
        let items: Vec<_> = rows
            .into_iter()
            .enumerate()
            .map(|(index, (path, copy, identity))| {
                let (version, copy_hash, copy_id) = match copy {
                    Some((name, check)) => (Some(name), Some(check.digest), check.id),
                    None => (None, None, None),
                };
                Item {
                    id: index as u64 + 1,
                    workflow_source: Some(identity),
                    path,
                    version,
                    copy_id,
                    copy_hash,
                    caption: String::new(),
                    published: vec![],
                }
            })
            .collect();
        Self {
            next: items.len() as u64 + 1,
            items,
            ..Default::default()
        }
    }

    // Filter once, before choosing the active edit or building the per-slot copy checks.
    pub fn workflow_rows(&self, favourites: bool) -> WorkflowRows<'_> {
        WorkflowRows {
            items: self
                .items
                .iter()
                .filter(|item| !favourites || self.web.picked(item.id).is_some())
                .collect(),
            edge: self.edge,
        }
    }

    // A copy sent from Develop is a single explicit input. Never insert an
    // implicit working row or bind a reused display name to an issued number.
    pub(super) fn receive_copy(
        &mut self,
        path: PathBuf,
        label: String,
        digest: u64,
        id: String,
    ) -> Result<(usize, bool)> {
        if let Some((index, row)) = self
            .items
            .iter_mut()
            .enumerate()
            .find(|(_, row)| row.path == path && row.copy_id.as_deref() == Some(id.as_str()))
        {
            if row.version.as_ref() == Some(&label) && row.copy_hash == Some(digest) {
                return Ok((index, false));
            }
            row.version = Some(label);
            row.copy_hash = Some(digest);
            return Ok((index, true));
        }
        if self.next >= u32::MAX as u64 {
            return Err("No proof numbers left in this project.".into());
        }
        let index = self.items.len();
        self.items.push(Item {
            id: self.next,
            path,
            version: Some(label),
            workflow_source: None,
            copy_id: Some(id),
            copy_hash: Some(digest),
            caption: String::new(),
            published: vec![],
        });
        self.next += 1;
        Ok((index, true))
    }

    pub fn choose(&mut self, index: usize, choice: Choice, alongside: bool) -> Result<usize> {
        let source = self.items.get(index).ok_or("Select a photo first.")?;
        if self.items.iter().any(|other| {
            (alongside || other.id != source.id)
                && other.path == source.path
                && other.matches_choice(&choice)
        }) {
            return Err("That edit is already in this project.".into());
        }
        let target = if alongside {
            if self.next >= u32::MAX as u64 {
                return Err("No proof numbers left in this project.".into());
            }
            let item = Item {
                id: self.next,
                path: source.path.clone(),
                workflow_source: source.workflow_source,
                caption: String::new(),
                published: vec![],
                version: None,
                copy_hash: None,
                copy_id: None,
            };
            self.next += 1;
            self.items.insert(index + 1, item);
            index + 1
        } else {
            if (!source.published.is_empty() || self.web.issued(source.id))
                && !source.matches_choice(&choice)
            {
                return Err(
                    "This proof number has already been used. Add the edit alongside it instead."
                        .into(),
                );
            }
            index
        };
        let row = &mut self.items[target];
        (row.version, row.copy_hash, row.copy_id) = match choice {
            Some((name, hash, id)) => (Some(name), Some(hash), Some(id)),
            None => (None, None, None),
        };
        Ok(target)
    }
    pub fn include(&mut self, paths: Vec<PathBuf>, replace: bool) {
        // Preserve client IDs and notes even if the new selection is reordered.
        let mut old: HashMap<PathBuf, Vec<Item>> = HashMap::new();
        if replace {
            for item in std::mem::take(&mut self.items) {
                old.entry(item.path.clone()).or_default().push(item);
            }
        }
        let mut known: HashSet<_> = self.items.iter().map(|i| i.path.clone()).collect();
        for path in paths {
            if known.insert(path.clone()) {
                if let Some(group) = old.remove(&path) {
                    self.items.extend(group);
                } else {
                    let id = self.next;
                    self.next += 1;
                    self.items.push(Item {
                        id,
                        path,
                        version: None,
                        workflow_source: None,
                        copy_hash: None,
                        copy_id: None,
                        caption: String::new(),
                        published: vec![],
                    });
                }
            }
        }
    }
    // Working Set paths identify working edits, never named copies.
    pub fn include_working_set(&mut self, paths: Vec<PathBuf>, replace: bool) {
        let mut old = HashMap::new();
        if replace {
            for item in std::mem::take(&mut self.items) {
                if item.version.is_none() {
                    old.entry(item.path.clone()).or_insert(item);
                }
            }
        }
        let mut known: HashSet<_> = self
            .items
            .iter()
            .filter(|i| i.version.is_none())
            .map(|i| i.path.clone())
            .collect();
        for path in paths {
            if known.insert(path.clone()) {
                if let Some(item) = old.remove(&path) {
                    self.items.push(item);
                } else {
                    let id = self.next;
                    self.next += 1;
                    self.items.push(Item {
                        id,
                        path,
                        version: None,
                        workflow_source: None,
                        copy_hash: None,
                        copy_id: None,
                        caption: String::new(),
                        published: vec![],
                    });
                }
            }
        }
    }
    pub fn include_picks(
        &mut self,
        picks: &[crate::working_set::Pick],
        replace: bool,
    ) -> Result<()> {
        // Prepare in a clone so a stale copy cannot partially alter a project.
        let mut next = self.clone();
        let mut index: HashMap<(PathBuf, Option<String>), usize> = HashMap::new();
        for (i, row) in next.items.iter().enumerate() {
            // Legacy named rows have no stable identity and cannot match a pick.
            if row.version.is_none() || row.copy_id.is_some() {
                index
                    .entry((row.path.clone(), row.copy_id.clone()))
                    .or_insert(i);
            }
        }
        let mut order = Vec::with_capacity(picks.len());
        for pick in picks {
            let (label, digest, id) = if let Some(copy) = &pick.version {
                let (label, recipe) = develop::versions::delivery_by_id(&pick.path, &copy.id)?;
                if copy_hash(&recipe)? != copy.digest {
                    return Err(format!("Copy “{label}” changed. Review it before output."));
                }
                (Some(label), Some(copy.digest), Some(copy.id.clone()))
            } else {
                (None, None, None)
            };
            let key = (pick.path.clone(), id.clone());
            let i = if let Some(&i) = index.get(&key) {
                if id.is_some() {
                    next.items[i].version = label;
                    next.items[i].copy_hash = digest;
                }
                i
            } else {
                if next.next >= u32::MAX as u64 {
                    return Err("No proof numbers left in this project.".into());
                }
                let i = next.items.len();
                next.items.push(Item {
                    id: next.next,
                    path: pick.path.clone(),
                    version: label,
                    workflow_source: None,
                    copy_hash: digest,
                    copy_id: id,
                    caption: String::new(),
                    published: vec![],
                });
                next.next += 1;
                index.insert(key, i);
                i
            };
            order.push(i);
        }
        if replace {
            let mut rows: Vec<_> = std::mem::take(&mut next.items)
                .into_iter()
                .map(Some)
                .collect();
            for i in order {
                if let Some(row) = rows[i].take() {
                    next.items.push(row);
                }
            }
        }
        *self = next;
        Ok(())
    }
    pub fn save(&self, path: &Path, previous: Option<u64>) -> Result<u64> {
        let dir = path.parent().ok_or("Choose a project folder")?;
        let mut disk = self.clone();
        for item in &mut disk.items {
            if let Ok(rel) = item.path.strip_prefix(dir) {
                item.path = rel.to_owned()
            }
        }
        let bytes = serde_json::to_vec_pretty(&disk).map_err(err)?;
        if bytes.len() as u64 > LIMIT {
            return Err("Project exceeds 16 MiB".into());
        }
        stage(path, &bytes, previous)?;
        Ok(hash(&bytes))
    }
    pub fn load(path: &Path) -> Result<(Self, u64)> {
        let bytes = read(path, LIMIT)?;
        let mut p: Self = serde_json::from_slice(&bytes).map_err(err)?;
        p.web.validate()?;
        if p.format != 1
            || !matches!(p.edge, 1600 | 2400 | 3840)
            || p.next == 0
            || p.next > u32::MAX as u64
        {
            return Err("Unsupported project".into());
        }
        let mut ids = HashSet::new();
        let mut paths = HashSet::new();
        for item in &mut p.items {
            if !item.path.is_absolute() {
                if item.path.as_os_str().is_empty()
                    || item
                        .path
                        .components()
                        .any(|c| !matches!(c, std::path::Component::Normal(_)))
                {
                    return Err("Invalid relative source".into());
                }
                item.path = path
                    .parent()
                    .ok_or("Invalid project path")?
                    .join(&item.path);
            }
            if item.copy_id.as_ref().is_some_and(|id| {
                id.len() != 32
                    || !id
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    || item.version.is_none()
                    || item.copy_hash.is_none()
            }) {
                return Err("Invalid named copy identity".into());
            }
            if item.id == 0
                || item.id >= p.next
                || !ids.insert(item.id)
                || !paths.insert((
                    item.path.clone(),
                    item.copy_id.clone(),
                    if item.copy_id.is_none() {
                        item.version.clone()
                    } else {
                        None
                    },
                ))
            {
                return Err("Duplicate source or invalid proof number".into());
            }
        }
        Ok((p, hash(&bytes)))
    }
}
fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .map_err(err)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(err)?;
    if bytes.len() as u64 > limit {
        return Err("File exceeds size limit".into());
    }
    Ok(bytes)
}
pub(super) fn fingerprint(path: &Path) -> Result<u64> {
    if crate::library::is_link(path) {
        return Err("Refusing to replace a link".into());
    }
    read(path, 64 << 20).map(|b| hash(&b))
}
pub(super) fn stage(path: &Path, bytes: &[u8], prior: Option<u64>) -> Result<()> {
    stage_checked(path, bytes, prior, || Ok(())).map(|_| ())
}

pub(super) fn stage_checked(
    path: &Path,
    bytes: &[u8],
    prior: Option<u64>,
    check: impl Fn() -> Result<()>,
) -> Result<(u64, u64)> {
    let replace = prior.map(|_| crate::rename::identity(path)).transpose()?;
    crate::output::stage::write_checked(
        path,
        replace,
        || {
            check()?;
            if let Some(expected) = prior
                && fingerprint(path)? != expected
            {
                return Err("Destination changed. Reload or choose a new location.".into());
            }
            Ok(())
        },
        |file| file.write_all(bytes).map_err(err),
    )
}
