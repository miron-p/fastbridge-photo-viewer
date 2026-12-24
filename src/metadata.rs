//! IPTC Core subset. Original images are only read. Sidecars require a diff
//! and a separate explicit confirmation, even after saving to the catalog.
mod edit;
mod privacy;
pub(crate) mod time;
use crate::{
    catalog::{self, Mark},
    desk, egui, library, rename,
};
use rusqlite::{Connection, OptionalExtension};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    thread,
};
type Result<T> = std::result::Result<T, String>;
fn err(e: impl ToString) -> String {
    e.to_string()
}
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const PS: &str = "http://ns.adobe.com/photoshop/1.0/";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const IPTC: &str = "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/";
const EXIF: &str = "http://ns.adobe.com/exif/1.0/";
const N: usize = 18;
const CAPTURE: usize = N - 1;
const LABEL: usize = N + 1;
const KEYWORDS: usize = N + 2;
const HIERARCHICAL: usize = N + 5;
const FIELDS: [(&str, &str, &str); N + 6] = [
    ("Title", DC, "title"),
    ("Caption", DC, "description"),
    ("Creator", DC, "creator"),
    ("Copyright", DC, "rights"),
    ("Credit", PS, "Credit"),
    ("City", PS, "City"),
    ("State / province", PS, "State"),
    ("Country", PS, "Country"),
    (
        "Rights URL",
        "http://ns.adobe.com/xap/1.0/rights/",
        "WebStatement",
    ),
    ("Headline", PS, "Headline"),
    ("Instructions", PS, "Instructions"),
    ("Source", PS, "Source"),
    ("Creator role", PS, "AuthorsPosition"),
    ("Caption writer", PS, "CaptionWriter"),
    ("Job identifier", PS, "TransmissionReference"),
    ("Location", IPTC, "Location"),
    ("Country code", IPTC, "CountryCode"),
    ("Capture time", EXIF, "DateTimeOriginal"),
    ("Rating", XMP, "Rating"),
    ("Label", XMP, "Label"),
    ("Keywords", DC, "subject"),
    ("Latitude", EXIF, "GPSLatitude"),
    ("Longitude", EXIF, "GPSLongitude"),
    ("Hierarchical keywords", "http://ns.adobe.com/lightroom/1.0/", "hierarchicalSubject"),
];
const EMPTY: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"></rdf:RDF></x:xmpmeta>"#;
type Fields = [Option<String>; N];
fn xml(s: &str) -> Result<roxmltree::Document<'_>> {
    roxmltree::Document::parse_with_options(
        s,
        roxmltree::ParsingOptions {
            nodes_limit: 50000,
            ..Default::default()
        },
    )
    .map_err(err)
}
fn namespaced(n: roxmltree::Node<'_, '_>, i: usize) -> bool {
    let (_, ns, key) = FIELDS[i];
    n.has_tag_name((ns, key))
}
fn values(doc: &roxmltree::Document<'_>, i: usize) -> Vec<String> {
    let (_, ns, key) = FIELDS[i];
    let mut v = vec![];
    for n in doc
        .descendants()
        .filter(|n| n.has_tag_name((RDF, "Description")))
    {
        if let Some(val) = n.attribute((ns, key)) {
            v.push(val.into())
        }
        for child in n.children().filter(|c| namespaced(*c, i)) {
            let mut items = child
                .descendants()
                .filter(|c| {
                    c.has_tag_name((RDF, "li"))
                        && c.attribute((XML, "lang"))
                            .is_none_or(|lang| lang == "x-default")
                })
                .peekable();
            if items.peek().is_some() {
                v.extend(items.map(|c| c.text().unwrap_or_default().into()))
            } else {
                v.push(child.text().unwrap_or_default().into())
            }
        }
    }
    v
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
fn update(old: &str, changes: &[(usize, Vec<String>)]) -> Result<String> {
    let doc = xml(old)?;
    let mut roots = doc.descendants().filter(|n| n.has_tag_name((RDF, "RDF")));
    let root = roots.next().ok_or("Missing RDF")?;
    if roots.next().is_some() {
        return Err("Multiple RDF packets".into());
    }
    let mut edits = vec![];
    let mut add = String::new();
    for (i, items) in changes {
        let (label, ns, key) = FIELDS[*i];
        let mut found = 0;
        let unsupported = format!("Cannot safely replace complex or repeated {label} metadata.");
        for desc in root
            .children()
            .filter(|n| n.has_tag_name((RDF, "Description")))
        {
            if let Some(a) = desc.attribute_node((ns, key)) {
                edits.push((a.range(), String::new()));
                found += 1;
            }
            for node in desc.children().filter(|c| namespaced(*c, *i)) {
                for c in node.descendants() {
                    if c != node
                        && !c.is_text()
                        && !["Alt", "Seq", "Bag", "li"]
                            .iter()
                            .any(|tag| c.has_tag_name((RDF, *tag)))
                    {
                        return Err(unsupported);
                    }
                    if c.attributes().any(|a| {
                        !(a.namespace() == Some(XML)
                            && a.name() == "lang"
                            && a.value() == "x-default")
                    }) {
                        return Err(unsupported);
                    }
                }
                edits.push((node.range(), String::new()));
                found += 1;
            }
        }
        if found > 1 || (*i == 2 && values(&doc, *i).len() > 1) {
            return Err(unsupported);
        }
        if items.is_empty() {
            continue;
        }
        let escaped = items.iter().map(|s| escape(s)).collect::<Vec<_>>();
        let body = match *i {
            0 | 1 | 3 => format!(
                r#"<rdf:Alt><rdf:li xml:lang="x-default">{}</rdf:li></rdf:Alt>"#,
                escaped[0]
            ),
            2 => format!("<rdf:Seq><rdf:li>{}</rdf:li></rdf:Seq>", escaped[0]),
            KEYWORDS | HIERARCHICAL => format!(
                "<rdf:Bag><rdf:li>{}</rdf:li></rdf:Bag>",
                escaped.join("</rdf:li><rdf:li>")
            ),
            _ => escaped[0].clone(),
        };
        let prefix = match ns {
            DC => "dc",
            PS => "photoshop",
            XMP => "xmp",
            EXIF => "exif",
            IPTC => "Iptc4xmpCore",
            "http://ns.adobe.com/lightroom/1.0/" => "lr",
            _ => "xmpRights",
        };
        add.push_str(&format!(
            r#"<{prefix}:{key} xmlns:{prefix}="{ns}">{body}</{prefix}:{key}>"#
        ));
    }
    let mut out = old.to_owned();
    if !add.is_empty() {
        let at = old[root.range()].rfind("</").ok_or("Empty RDF container")? + root.range().start;
        edits.push((
            at..at,
            format!(r#"<rdf:Description xmlns:rdf="{RDF}" rdf:about="">{add}</rdf:Description>"#),
        ));
    }
    edits.sort_by_key(|r| r.0.start);
    for (range, replacement) in edits.into_iter().rev() {
        out.replace_range(range, &replacement)
    }
    if out.len() > 2097152 {
        return Err("Sidecar exceeds 2 MiB".into());
    }
    let check = xml(&out)?;
    if changes.iter().any(|(i, v)| &values(&check, *i) != v) {
        return Err("Could not verify metadata. No changes written.".into());
    }
    Ok(out)
}
fn suffix(p: &Path, end: &str) -> PathBuf {
    let mut b = p.as_os_str().to_owned();
    b.push(end);
    b.into()
}
pub(crate) type PhotoId = (u64, u64, u64, u64);
pub(crate) fn safe_id(p: &Path) -> Result<PhotoId> {
    if p.ancestors()
        .filter(|part| !part.as_os_str().is_empty())
        .any(library::is_link)
    {
        return Err(format!(
            "Linked or unavailable photo path • {}",
            p.display()
        ));
    }
    let id = rename::identity(p)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(p).map_err(err)?;
        Ok((
            id.0,
            id.1,
            id.2,
            (meta.mtime() as u64)
                .wrapping_mul(1_000_000_000)
                .wrapping_add(id.3),
        ))
    }
    #[cfg(not(unix))]
    Ok(id)
}
fn read(p: &Path) -> Result<Option<String>> {
    if !p.try_exists().map_err(err)? {
        return Ok(None);
    }
    if library::is_link(p) || !p.is_file() {
        return Err("Not a regular sidecar".into());
    }
    let mut s = String::new();
    fs::File::open(p)
        .map_err(err)?
        .take(2_097_153)
        .read_to_string(&mut s)
        .map_err(err)?;
    if s.len() > 2_097_152 {
        return Err("Sidecar exceeds 2 MiB".into());
    }
    Ok(Some(s))
}
#[derive(Clone, PartialEq)]
struct Packet {
    path: PathBuf,
    old: Option<String>,
    base: Option<String>,
    adobe: bool,
}
pub(crate) type Stems = std::collections::HashMap<PathBuf, (usize, usize)>;
pub(crate) fn migration_sidecar(
    p: &Path,
    cache: &mut std::collections::HashMap<PathBuf, Stems>,
) -> Result<Option<String>> {
    let candidate = with_directory(p, cache)?;
    Ok(candidate.old.or(candidate.base))
}
fn case_path(path: PathBuf) -> Result<PathBuf> {
    if path.try_exists().map_err(err)? {
        return Ok(path);
    }
    let upper = path.with_extension("XMP");
    if upper.try_exists().map_err(err)? {
        Ok(upper)
    } else {
        Ok(path)
    }
}
pub(crate) fn gps_and_stamp(packet: &str) -> Result<[Option<String>; 3]> {
    let doc = xml(packet)?;
    Ok([N + 3, N + 4, CAPTURE].map(|i| values(&doc, i).into_iter().next()))
}
pub(crate) struct GpsPlan(edit::Review);
impl GpsPlan {
    pub(crate) fn ui(&self, ui: &mut egui::Ui) {
        self.0.ui(ui);
    }
    pub(crate) fn write(self) -> Result<String> {
        self.0.confirm()
    }
}
#[derive(Clone)]
pub(crate) enum GpsEdit {
    Set([String; 2]),
    Clear,
    Private,
}
type GpsChange = (PathBuf, PhotoId, GpsEdit);
pub(crate) fn gps_plan(points: Vec<GpsChange>) -> Result<GpsPlan> {
    let mut plans = vec![];
    let mut bytes = 0;
    let mut cache = Default::default();
    for (file, id, coords) in points {
        if safe_id(&file)? != id {
            return Err("Photo changed. Reopen Places.".into());
        }
        let before = with_directory(&file, &mut cache)?;
        let coords = match coords {
            GpsEdit::Set(xy) => Some(xy),
            GpsEdit::Clear => None,
            GpsEdit::Private => {
                if let Some(p) = privacy::clean(file, id, before, false)? {
                    bytes += p.before.data().len()
                        + p.after.len()
                        + p.diff.iter().map(String::len).sum::<usize>();
                    if bytes > 48 * 1024 * 1024 {
                        return Err("Select fewer photos for review".into());
                    }
                    plans.push(p);
                }
                continue;
            }
        };
        let doc = xml(before.data())?;
        let mut changes = vec![];
        let mut diff = vec![];
        for k in 0..2 {
            let i = N + 3 + k;
            let old = values(&doc, i);
            let next: Vec<_> = coords
                .as_ref()
                .map(|xy| xy[k].clone())
                .into_iter()
                .collect();
            if old != next {
                diff.push(format!("{}    {old:?} → {next:?}", FIELDS[i].0));
                changes.push((i, next));
            }
        }
        if changes.is_empty() {
            continue;
        }
        let after = update(before.data(), &changes)?;
        bytes += before.data().len() + after.len() + diff.iter().map(String::len).sum::<usize>();
        if bytes > 48 * 1024 * 1024 {
            return Err("Select fewer photos for review".into());
        }
        plans.push(Plan {
            id,
            file,
            before,
            after,
            diff,
            recipe: None,
            compatibility: None,
            recipe_watch: false,
        });
    }
    if plans.is_empty() {
        return Err("No changed coordinates or location fields".into());
    }
    Ok(GpsPlan(edit::Review::Sidecars(plans)))
}
fn packet(p: &Path) -> Result<Packet> {
    with_directory(p, &mut Default::default())
}
fn with_directory(
    p: &Path,
    cache: &mut std::collections::HashMap<PathBuf, Stems>,
) -> Result<Packet> {
    let path = case_path(suffix(p, ".xmp"))?;
    let old = read(&path)?;
    let mut base = None;
    if old.is_none() {
        let shared = case_path(p.with_extension("xmp"))?;
        if shared.try_exists().map_err(err)? {
            // Match the browser's RAW + JPEG pairing; never modify a shared path.
            let dir = p.parent().ok_or("Missing parent")?;
            if !cache.contains_key(dir) {
                let mut stems = Stems::new();
                for e in fs::read_dir(dir).map_err(err)? {
                    let path = e.map_err(err)?.path();
                    if crate::decode::supported(&path) {
                        let count = stems.entry(path.with_extension("")).or_default();
                        count.0 += 1;
                        count.1 += usize::from(crate::decode::raw(&path));
                    }
                }
                cache.insert(dir.to_owned(), stems);
            }
            let (total, raw) = cache[dir]
                .get(&p.with_extension(""))
                .copied()
                .unwrap_or_default();
            if total == 1 || (crate::decode::raw(p) && raw == 1) {
                base = read(&shared)?
            }
        }
    }
    Ok(Packet { path, old, base, adobe: false })
}
type AdobeStems = std::collections::HashMap<PathBuf, std::collections::HashMap<String, (usize, usize, usize)>>;
fn write_packet(p: &Path, adobe: bool) -> Result<Packet> {
    write_packet_cached(p, adobe, &mut AdobeStems::new())
}
fn write_packet_cached(p: &Path, adobe: bool, cache: &mut AdobeStems) -> Result<Packet> {
    if !adobe || !crate::decode::raw(p) {
        return packet(p);
    }
    let private = case_path(suffix(p, ".xmp"))?;
    if read(&private)?.is_some() {
        return Err(format!("Existing FastBridge sidecar conflicts with Adobe naming: {}", private.display()));
    }
    let stem = p.file_stem().ok_or("Missing filename")?.to_string_lossy().to_lowercase();
    let dir = p.parent().ok_or("Missing parent")?;
    if !cache.contains_key(dir) {
        let mut stems: std::collections::HashMap<String, (usize, usize, usize)> = Default::default();
        for entry in fs::read_dir(dir).map_err(err)? {
            let path = entry.map_err(err)?.path();
            if !crate::decode::supported(&path) { continue; }
            let Some(name) = path.file_stem() else { continue };
            let count = stems.entry(name.to_string_lossy().to_lowercase()).or_default();
            if crate::decode::raw(&path) { count.0 += 1; }
            else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg") || x.eq_ignore_ascii_case("jpeg")) { count.1 += 1; }
            else { count.2 += 1; }
        }
        cache.insert(dir.to_path_buf(), stems);
    }
    let (raw, jpeg, other) = cache[dir].get(&stem).copied().unwrap_or_default();
    if raw != 1 || jpeg > 1 || other != 0 { return Err("Ambiguous same-stem files. Cannot choose Adobe sidecar.".into()); }
    let path = case_path(p.with_extension("xmp"))?;
    let old = read(&path)?;
    Ok(Packet { path, old, base: None, adobe: true })
}
impl Packet {
    fn data(&self) -> &str {
        self.old
            .as_deref()
            .or(self.base.as_deref())
            .unwrap_or(EMPTY)
    }
}
fn save_new(path: &Path, data: &str) -> Result<()> {
    let mut file = fs::File::create_new(path).map_err(err)?;
    file.write_all(data.as_bytes()).map_err(err)?;
    file.sync_all().map_err(err)
}
struct Compatibility {
    route: &'static str,
    eligible: usize,
    native: usize,
    check: bool,
}
impl Compatibility {
    fn review(file: &Path, sidecar: &Path, eligible: usize, native: usize) -> Self {
        let conventional = crate::decode::raw(file) && file.with_extension("xmp").as_os_str()
            .to_string_lossy().eq_ignore_ascii_case(&sidecar.as_os_str().to_string_lossy());
        let dng = crate::decode::extension(file) == "dng";
        let route = if !conventional { "Private sidecar · open in FastBridge" }
            else if dng { "DNG · check Adobe sidecar settings" }
            else { "Adobe RAW sidecar" };
        Self { route, eligible, native, check: !conventional || dng || native > 0 }
    }
}
struct Plan {
    before: Packet,
    after: String,
    diff: Vec<String>,
    recipe: Option<crate::develop::Recipe>,
    compatibility: Option<Compatibility>,
    recipe_watch: bool,
    file: PathBuf,
    id: (u64, u64, u64, u64),
}
impl Plan {
    fn confirm(&self) -> Result<String> {
        let verify = || -> Result<()> {
            if safe_id(&self.file)? != self.id || write_packet(&self.file, self.before.adobe)? != self.before || self.recipe_watch && crate::develop::saved_recipe_if_present(&self.file)? != self.recipe {
                return Err("Photo or sidecar changed. Reopen File Info.".into());
            }
            Ok(())
        };
        verify()?;
        let path = &self.before.path;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(err)?
            .as_nanos();
        let tmp = suffix(path, &format!(".{stamp}.tmp"));
        save_new(&tmp, &self.after)?;
        let tmp_id = safe_id(&tmp)?;
        let verify_tmp = || -> Result<()> {
            if safe_id(&tmp)? != tmp_id || read(&tmp)?.as_ref() != Some(&self.after) {
                return Err("Temporary sidecar changed before commit.".into());
            }
            Ok(())
        };
        let msg = if let Some(old) = &self.before.old {
            let backup = suffix(path, &format!(".{stamp}.bak"));
            save_new(&backup, old)?;
            if read(&backup)?.as_ref() != Some(old) {
                return Err("Backup verification failed".into());
            }
            verify()?;
            verify_tmp()?;
            fs::rename(&tmp, path).map_err(err)?;
            format!("Updated • Backup at {}", backup.display())
        } else {
            verify()?;
            verify_tmp()?;
            #[cfg(windows)]
            rename::mv(&tmp, path)?;
            #[cfg(not(windows))]
            {
                fs::hard_link(&tmp, path).map_err(err)?;
                fs::remove_file(&tmp).map_err(err)?;
            }
            format!("Created {}", path.display())
        };
        if read(path)?.as_ref() != Some(&self.after) {
            return Err("Sidecar verification failed".into());
        }
        Ok(msg)
    }
}
#[derive(Clone)]
struct Row {
    identity: PhotoId,
    effective: Fields,
    mark: Mark,
    path: PathBuf,
    local: Fields,
}
#[derive(Default)]
struct State {
    rows: Vec<Row>,
    values: [String; N],
    mixed: [bool; N],
    dirty: [bool; N],
    xmp: bool,
    editor: edit::Editor,
    technical: String,
    marks: bool,
    adobe_naming: bool,
    include_develop: bool,
}
fn connection() -> Result<Connection> {
    let c = desk::db()?;
    c.execute_batch("CREATE TABLE IF NOT EXISTS iptc09(path BLOB PRIMARY KEY,v TEXT NOT NULL); CREATE TABLE IF NOT EXISTS capture_undo_v2(path BLOB PRIMARY KEY,adjusted TEXT NOT NULL,previous TEXT,photo TEXT NOT NULL)")
        .map_err(err)?;
    Ok(c)
}
fn local(c: &Connection, p: &Path) -> Result<Fields> {
    let data: Option<String> = c
        .query_row(
            "SELECT v FROM iptc09 WHERE path=?",
            [catalog::key(p)],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    if let Some(data) = data {
        let mut values: Vec<Option<String>> = serde_json::from_str(&data).map_err(err)?;
        if values.len() != 9 && values.len() != N {
            return Err("Unsupported metadata record".into());
        }
        values.resize(N, None);
        values
            .try_into()
            .map_err(|_| "Invalid IPTC fields".to_owned())
    } else {
        Ok(Default::default())
    }
}
pub fn credits(p: &Path) -> Result<(Option<String>, Option<String>)> {
    let mut data = local(&connection()?, p)?;
    Ok((data[2].take(), data[3].take()))
}
pub(crate) fn capture_override(c: &Connection, p: &Path) -> Result<Option<String>> {
    let has: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='iptc09')",
            [],
            |r| r.get(0),
        )
        .map_err(err)?;
    if !has {
        return Ok(None);
    }
    Ok(local(c, p)?[CAPTURE].take())
}
fn technical(p: &Path) -> String {
    let Ok(f) = fs::File::open(p) else {
        return String::new();
    };
    let mut r = std::io::BufReader::new(f);
    let Some(info) = crate::quick_exif::read(&mut r, crate::quick_exif::Fields::Technical) else {
        return "No supported EXIF fields".into();
    };
    [
        exif::Tag::Make,
        exif::Tag::Model,
        exif::Tag::LensModel,
        exif::Tag::DateTimeOriginal,
        exif::Tag::FNumber,
        exif::Tag::ExposureTime,
        exif::Tag::FocalLength,
        exif::Tag::PhotographicSensitivity,
    ]
    .iter()
    .filter_map(|&t| {
        info.get_field(t, exif::In::PRIMARY)
            .map(|f| format!("{}  {}", t, f.display_value().with_unit(&info)))
    })
    .collect::<Vec<_>>()
    .join("\n")
}
impl State {
    fn load(files: Vec<(PathBuf, Mark)>, xmp: bool) -> Result<Self> {
        let c = connection()?;
        let single = files.len() == 1;
        let mut s = State {
            xmp,
            editor: edit::Editor::load(&c)?,
            ..Default::default()
        };
        let mut cache = Default::default();
        for (path, mark) in files {
            let identity = safe_id(&path)?;
            let local = local(&c, &path)?;
            let mut effective = local.clone();
            if xmp {
                let packet = with_directory(&path, &mut cache)?;
                let doc = xml(packet.data())?;
                for (i, v) in effective.iter_mut().enumerate() {
                    if v.is_none() {
                        *v = values(&doc, i).first().cloned()
                    }
                }
            }
            if single {
                s.technical = technical(&path)
            }
            for (i, v) in effective.iter().cloned().enumerate() {
                let v = v.unwrap_or_default();
                if s.rows.is_empty() {
                    s.values[i] = v
                } else if s.values[i] != v {
                    s.mixed[i] = true
                }
            }
            s.rows.push(Row {
                identity,
                path,
                local,
                effective,
                mark,
            });
        }
        for i in 0..N {
            if s.mixed[i] {
                s.values[i].clear()
            }
        }
        Ok(s)
    }
}
fn preview(row: &Row, before: Packet, marks: bool, include_develop: bool) -> Result<Option<Plan>> {
    let recipe = if include_develop { crate::develop::saved_recipe_if_present(&row.path)? } else { None };
    preview_recipe(row, before, marks, recipe, include_develop)
}
fn preview_recipe(row: &Row, before: Packet, marks: bool, recipe: Option<crate::develop::Recipe>, recipe_watch: bool) -> Result<Option<Plan>> {
    let doc = xml(before.data())?;
    let mut changes = vec![];
    let mut diff = vec![];
    for (i, (field, ..)) in FIELDS.iter().enumerate() {
        let old = values(&doc, i);
        let next = match i {
            N if marks => vec![if row.mark.reject {
                "-1".into()
            } else {
                row.mark.stars.to_string()
            }],
            LABEL if marks => vec![row.mark.label.clone()],
            KEYWORDS if marks => {
                let mut flat = Vec::new();
                for keyword in &row.mark.keywords {
                    let leaf = keyword.rsplit('|').next().unwrap_or_default().trim();
                    if !leaf.is_empty() && !flat.iter().any(|x: &String| x == leaf) { flat.push(leaf.to_owned()); }
                }
                flat
            },
            HIERARCHICAL if marks => row.mark.keywords.iter().filter(|x| x.contains('|')).cloned().collect(),
            _ if i < N && row.local[i].is_some() => {
                vec![row.local[i].clone().unwrap_or_default()]
            }
            _ => continue,
        };
        let next: Vec<_> = next.into_iter().filter(|v| !v.is_empty()).collect();
        if next != old {
            diff.push(format!("{field}    {old:?}   →   {next:?}"));
            changes.push((i, next));
        }
    }
    let mut after = update(before.data(), &changes)?;
    let mut compatibility = None;
    if let Some(recipe) = &recipe {
        let (eligible, native) = crate::develop::migration::mask_projection(recipe, Some(&row.path));
        compatibility = Some(Compatibility::review(&row.path, &before.path, eligible, native.len()));
        for (id, reason) in native { diff.push(format!("Mask {id}: {reason}")); }
        let merged = crate::develop::migration::merge_develop_for_photo(&after, recipe, &row.path)?;
        if merged != after { diff.push(format!("Saved Develop settings: Exposure {:+.2} EV; tone, color, detail and curves", recipe.exposure)); }
        after = merged;
    }
    if after == before.data() { return Ok(None); }
    Ok(Some(Plan {
        file: row.path.clone(),
        id: row.identity,
        before,
        after,
        diff,
        recipe,
        compatibility,
        recipe_watch,
    }))
}
#[derive(Default)]
pub struct Dialog {
    visible: bool,
    state: Option<State>,
    job: Option<thread::JoinHandle<Result<State>>>,
    status: String,
    plan: Option<edit::Review>,
    planning: Option<thread::JoinHandle<Result<edit::Review>>>,
    writing: Option<thread::JoinHandle<Result<String>>>,
    confirmed: bool,
    personal: bool,
}
impl Dialog {
    pub fn visible(&self) -> bool {
        self.visible
    }
    pub fn open(&mut self, files: Vec<(PathBuf, Mark)>, read_xmp: bool, adobe_naming: bool, include_develop: bool) {
        *self = Self::default();
        self.visible = true;
        if files.is_empty() {
            self.status = "Select a photo first.".into();
            return;
        }
        self.job = Some(thread::spawn(move || { let mut state = State::load(files, read_xmp)?; state.adobe_naming = adobe_naming; state.include_develop = include_develop; Ok(state) }))
    }
    pub fn ui(&mut self, ctx: &egui::Context) {
        if self.job.as_ref().is_some_and(|j| j.is_finished()) {
            match self
                .job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Failed to load".into()))
            {
                Ok(s) => self.state = Some(s),
                Err(e) => self.status = e,
            }
        }
        if self.planning.as_ref().is_some_and(|job| job.is_finished()) {
            match self
                .planning
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Review stopped".into()))
            {
                Ok(plan) => self.plan = Some(plan),
                Err(why) => self.status = why,
            }
        }
        if self.writing.as_ref().is_some_and(|job| job.is_finished()) {
            self.status = self
                .writing
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Writing stopped. Inspect sidecars.".into()))
                .unwrap_or_else(|e| e);
            self.state = None;
        }
        let busy = self.planning.is_some() || self.writing.is_some();
        if self.writing.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let modal=egui::Modal::new("grainstride_file_info".into()).show(ctx,|ui|{
  ui.set_width((ctx.screen_rect().width()-60.).clamp(240.,690.));
  let height=(ctx.screen_rect().height()-60.).clamp(280.,770.);
  ui.set_max_height(height);
  ui.heading("File Info   /   IPTC and XMP");
  if self.job.is_some() || busy {ui.spinner();ctx.request_repaint_after(std::time::Duration::from_millis(80));return;}
   if let Some(plan)=&self.plan{
    egui::ScrollArea::vertical().id_salt("xmp_diff").max_height(height-150.).min_scrolled_height((height-150.).min(320.)).show(ui,|ui|plan.ui(ui));
    ui.separator();
    ui.checkbox(&mut self.confirmed,"I reviewed the changes above");
    if ui.add_enabled(self.confirmed,egui::Button::new(if matches!(plan,edit::Review::Time(..)){"Save times locally"}else{"Write XMP sidecars"})).clicked(){
     let review=self.plan.take().unwrap();
     self.writing=Some(thread::spawn(move||review.confirm()));
    }else if ui.button("Back to fields").clicked(){self.plan=None}
   }else if let Some(s)=&mut self.state{
    let mut action=None;
    egui::ScrollArea::vertical().id_salt("file_info_values").max_height((height-205.).max(100.)).min_scrolled_height((height-205.).clamp(100.,520.)).show(ui,|ui|{
    if s.rows.len()==1{
     let path = &s.rows[0].path;
     ui.add(egui::Label::new(egui::RichText::new(path.file_name().unwrap_or_default().to_string_lossy()).strong()).truncate())
         .on_hover_text(path.display().to_string());
     ui.collapsing("Camera data   ·   read-only",|ui|{ui.label(&s.technical);});
    }else{ui.strong(format!("{} photos",s.rows.len()));}
    s.templates(ui,&mut self.status);
    if s.xmp {
        ui.collapsing("Sidecar privacy before sharing", |ui| {
            ui.small("Remove known GPS and place fields from all selected sidecars. No local edits are copied. Originals, shared XMP, backups and custom tags can still reveal identity or location.");
            ui.checkbox(&mut self.personal,"Also remove creator, rights, contact, captions, keywords, names and serial numbers");
            if ui.add_enabled(!s.dirty.contains(&true),egui::Button::new("Review privacy cleanup…")).clicked() {
                action=Some(edit::Action::Privacy(self.personal));
            }
        });
    }
    ui.small("Only checked fields are saved in FastBridge. In Replace mode, a checked empty field clears the value.");
    egui::Grid::new("metadata_fields").num_columns(2).show(ui,|ui|{
     for (i,(label,..)) in FIELDS.iter().take(N).enumerate(){
       ui.checkbox(&mut s.dirty[i],*label);
       let edit=egui::TextEdit::singleline(&mut s.values[i]).hint_text(if s.mixed[i]{"Mixed values"}else{""}).desired_width((ui.available_width()-5.).max(130.));
       if ui.add(edit).changed(){s.dirty[i]=true}
       ui.end_row();
     }
    });
    });
    ui.separator();
    if ui.add_enabled(s.dirty.contains(&true),egui::Button::new("Save checked fields locally")).clicked(){
     self.status=s.save().map(|_|"Saved locally. No files written.".to_owned()).unwrap_or_else(|e|e)
    }
    ui.separator();
    ui.add_enabled_ui(!s.dirty.contains(&true),|ui|{
        if let Some(time)=s.time_ui(ui){action=Some(time)}
        if s.xmp{
            ui.small("Optional • write saved local IPTC fields for the selection to XMP.");
            ui.checkbox(&mut s.marks,"Also replace rating, label and keywords with browser values");
            ui.checkbox(&mut s.include_develop,"Also write saved Develop settings (Adobe Camera Raw)");
            if ui.button("Review XMP changes…").clicked(){action=Some(edit::Action::Xmp)}
        }else{ui.small("Enable Read XMP to review sidecar writes.");}
    });
    if let Some(action)=action{
        self.confirmed=false;
        self.status.clear();
        let rows=s.rows.clone();
        let marks=s.marks;
        let adobe=s.adobe_naming;
        let develop=s.include_develop;
        self.planning=Some(thread::spawn(move||edit::Review::plan(rows,action,marks,adobe,develop)));
    }
   }
   if !self.status.is_empty(){ui.add(egui::Label::new(&self.status).truncate()).on_hover_text(&self.status);}
  if ui.button("Close").clicked(){self.visible=false}
 });
        if self.writing.is_none() && (!self.visible || modal.should_close()) {
            *self = Self::default()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hierarchical_keywords_round_trip_and_unrelated_edits_preserve_them() {
        let existing = update(EMPTY, &[(KEYWORDS, vec!["Birds".into()]), (HIERARCHICAL, vec!["Nature|Birds".into()])]).unwrap();
        let before = Packet { path: "test.nef.xmp".into(), old: Some(existing.clone()), base: None, adobe: false };
        let mut row = Row { identity: Default::default(), path: "test.nef".into(), local: Default::default(), effective: Default::default(), mark: Mark { keywords: vec!["Birds".into(), "Nature|Birds".into(), "Places|City".into(), "Travel".into()], ..Default::default() } };
        row.local[0] = Some("A title".into());
        let unchanged = preview(&row, before.clone(), false, false).unwrap().unwrap().after;
        assert_eq!(values(&xml(&unchanged).unwrap(), HIERARCHICAL), vec!["Nature|Birds"]);
        let changed = preview(&row, before, true, false).unwrap().unwrap().after;
        let doc = xml(&changed).unwrap();
        assert_eq!(values(&doc, KEYWORDS), vec!["Birds", "City", "Travel"]);
        assert_eq!(values(&doc, HIERARCHICAL), vec!["Nature|Birds", "Places|City"]);
        assert!(update("<bad>", &[(KEYWORDS, vec!["x".into()])]).is_err());
    }
    #[test]
    fn compatibility_marks_private_and_partial_writes() {
        let status = |photo: &str, xmp: &str, skipped| Compatibility::review(Path::new(photo), Path::new(xmp), 2, skipped);
        assert!(!status("photo.NEF", "photo.XMP", 0).check);
        assert!(status("photo.NEF", "photo.xmp", 1).check);
        assert!(status("photo.NEF", "photo.NEF.xmp", 0).check);
        assert!(status("photo.DNG", "photo.xmp", 0).check);
        assert!(status("photo.jpg", "photo.jpg.xmp", 0).check);
    }
    #[test]
    fn adobe_sidecar_ownership_and_stale_writes() {
        let root = std::env::temp_dir().join(format!("fb-xmp-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        let raw = root.join("pair.nef");
        fs::write(&raw, b"raw").unwrap();
        fs::write(root.join("pair.jpg"), b"jpeg").unwrap();
        let before = write_packet(&raw, true).unwrap();
        assert_eq!(before.path, root.join("pair.xmp"));
        let row = Row { identity: safe_id(&raw).unwrap(), path: raw.clone(), local: Default::default(), effective: Default::default(), mark: Mark { stars: 4, keywords: vec!["FastBridge".into()], ..Default::default() } };
        let plan = preview(&row, before, true, false).unwrap().unwrap();
        fs::write(root.join("pair.xmp"), EMPTY).unwrap();
        assert!(plan.confirm().is_err());
        let plan = preview(&row, write_packet(&raw, true).unwrap(), true, false).unwrap().unwrap();
        plan.confirm().unwrap();
        let written = fs::read_to_string(root.join("pair.xmp")).unwrap();
        let doc = xml(&written).unwrap();
        assert_eq!(values(&doc, N), vec!["4"]);
        assert_eq!(values(&doc, KEYWORDS), vec!["FastBridge"]);
        assert!(fs::read_dir(&root).unwrap().any(|e| e.unwrap().path().extension().is_some_and(|x| x == "bak")));
        fs::write(suffix(&raw, ".xmp"), EMPTY).unwrap();
        assert!(write_packet(&raw, true).is_err());
        fs::remove_file(suffix(&raw, ".xmp")).unwrap();
        fs::write(root.join("pair.cr2"), b"raw").unwrap();
        assert!(write_packet(&raw, true).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn real_fixture_sidecar_round_trip() {
        let Some(fixtures) = std::env::var_os("FASTBRIDGE_XMP_FIXTURES") else { return };
        let fixtures = PathBuf::from(fixtures);
        let keep = std::env::var_os("FASTBRIDGE_XMP_KEEP").is_some_and(|v| v == "1");
        let parent = if keep { fixtures.parent().unwrap().to_path_buf() } else { std::env::temp_dir() };
        let root = parent.join(format!("fb-xmp-fixtures-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        for entry in fs::read_dir(&fixtures).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_file() { fs::copy(entry.path(), root.join(entry.file_name())).unwrap(); }
        }
        for name in ["F01.CR2", "F02.NEF", "F03.ORF", "F04.DNG", "F05.ARW", "Antenna.NEF", "Portrait.NEF"] {
            let photo = root.join(name);
            let row = Row { identity: safe_id(&photo).unwrap(), path: photo.clone(), local: Default::default(), effective: Default::default(), mark: Mark { stars: 4, keywords: vec!["FastBridge".into()], ..Default::default() } };
            let mut recipe = crate::develop::Recipe::default();
            recipe.exposure = 0.75;
            let mut plan = preview_recipe(&row, write_packet(&photo, true).unwrap(), true, Some(recipe), false).unwrap().unwrap();
            // Synthetic test recipe is not saved to the real catalog.
            plan.recipe = None;
            plan.confirm().unwrap();
            let written = read(&plan.before.path).unwrap().unwrap();
            let doc = xml(&written).unwrap();
            assert_eq!(values(&doc, N), vec!["4"]);
            assert_eq!(values(&doc, KEYWORDS), vec!["FastBridge"]);
            assert!(written.contains("0.75"));
        }
        if keep { println!("Fixture output: {}", root.display()); } else { fs::remove_dir_all(root).unwrap(); }
    }
    #[test]
    fn custom_and_foreign_labels_survive_sidecar_round_trips() {
        let root = std::env::temp_dir().join(format!("fastbridge-label-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        let photo = root.join("photo.jpg");
        fs::write(&photo, b"sample").unwrap();
        let side = suffix(&photo, ".xmp");
        let original = update(EMPTY, &[(LABEL, vec!["Foreign & label".into()])]).unwrap();
        fs::write(&side, original).unwrap();
        let external = crate::xmp::parse(&fs::read_to_string(&side).unwrap()).unwrap();
        assert_eq!(external.label, "Foreign & label");
        // Editing a rating retains an imported label in the effective catalog mark.
        let mut mark = external.clone();
        mark.stars = 4;
        mark.edited(&external);
        mark.inherit(&external);
        let mut local: Fields = Default::default();
        local[0] = Some("A title".into());
        let mut row = Row { identity: safe_id(&photo).unwrap(), path: photo.clone(), local, effective: Default::default(), mark };
        preview(&row, packet(&photo).unwrap(), false, false).unwrap().unwrap().confirm().unwrap();
        assert_eq!(crate::xmp::parse(&fs::read_to_string(&side).unwrap()).unwrap().label, "Foreign & label");
        // An explicitly authored custom label is written and read as its exact name.
        row.mark.label = "Client's pick & review".into();
        row.mark.mask |= 4;
        preview(&row, packet(&photo).unwrap(), true, false).unwrap().unwrap().confirm().unwrap();
        let loaded = crate::xmp::parse(&fs::read_to_string(&side).unwrap()).unwrap();
        assert_eq!(loaded.label, "Client's pick & review");
        assert_eq!(loaded.stars, 4);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn gps_batch_checks_every_input_before_writing_and_keeps_backups() {
        let root = std::env::temp_dir().join(format!(
            "grain-gps-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let a = root.join("one.jpg");
        let b = root.join("two.nef");
        for path in [&a, &b] {
            fs::write(path, b"sample").unwrap();
        }
        let side = suffix(&a, ".xmp");
        fs::write(&side, EMPTY).unwrap();
        let data = GpsEdit::Set(["50,0N".into(), "4,0E".into()]);
        let points = vec![
            (a.clone(), safe_id(&a).unwrap(), data.clone()),
            (b.clone(), safe_id(&b).unwrap(), data),
        ];
        let plan = gps_plan(points.clone()).unwrap();
        fs::write(&b, b"changed").unwrap();
        assert!(plan.write().is_err());
        assert_eq!(fs::read_to_string(&side).unwrap(), EMPTY);
        assert!(gps_plan(points.clone()).is_err());
        let mut points = points;
        points[1].1 = safe_id(&b).unwrap();
        gps_plan(points).unwrap().write().unwrap();
        let values = gps_and_stamp(&fs::read_to_string(&side).unwrap()).unwrap();
        assert_eq!(values[0].as_deref(), Some("50,0N"));
        let files = fs::read_dir(&root)
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect::<Vec<_>>();
        let backup = files
            .iter()
            .find(|f| f.extension().is_some_and(|ext| ext == "bak"))
            .unwrap();
        assert_eq!(fs::read_to_string(backup).unwrap(), EMPTY);
        for file in files {
            fs::remove_file(file).unwrap();
        }
        fs::remove_dir(&root).unwrap();
    }
    #[test]
    fn legacy_catalog_fields_and_expanded_xmp() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE iptc09(path BLOB PRIMARY KEY,v TEXT NOT NULL)")
            .unwrap();
        let file = Path::new("one.nef");
        let mut old: [Option<String>; 9] = Default::default();
        old[2] = Some("A".into());
        db.execute(
            "INSERT INTO iptc09 VALUES(?,?)",
            rusqlite::params![catalog::key(file), serde_json::to_string(&old).unwrap()],
        )
        .unwrap();
        let loaded = local(&db, file).unwrap();
        assert_eq!(loaded[2].as_deref(), Some("A"));
        assert!(loaded[CAPTURE].is_none());
        let changes = vec![
            (16, vec!["BEL".to_owned()]),
            (CAPTURE, vec!["2026-03-01T22:30:10".to_owned()]),
        ];
        let output = update(EMPTY, &changes).unwrap();
        let doc = xml(&output).unwrap();
        for (i, expected) in changes {
            assert_eq!(values(&doc, i), expected);
        }
    }
    #[test]
    fn xmp_preserves_other_namespaces() {
        let old=EMPTY.replace("</rdf:RDF>",r#"<rdf:Description xmlns:q="urn:custom" q:Keep="yes" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="3"><q:Tag>Test</q:Tag></rdf:Description></rdf:RDF>"#);
        let out = update(
            &old,
            &[
                (N, vec!["5".into()]),
                (0, vec!["A&B".into()]),
                (KEYWORDS, vec!["abc".into(), "def".into()]),
            ],
        )
        .unwrap();
        assert!(out.contains(r#"q:Keep="yes""#) && out.contains("<q:Tag>Test</q:Tag>"));
        assert_eq!(values(&xml(&out).unwrap(), 0), vec!["A&B"]);
        assert_eq!(values(&xml(&out).unwrap(), N), vec!["5"]);
        let cleared = update(&out, &[(0, vec![])]).unwrap();
        assert!(values(&xml(&cleared).unwrap(), 0).is_empty());
        assert!(update(&out.replace("x-default", "nl"), &[(0, vec![])]).is_err());
    }
}
