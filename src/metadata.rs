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
const FLAG: usize = N + 6;
const GOOD: usize = N + 7;
const DM: &str = "http://ns.adobe.com/xmp/1.0/DynamicMedia/";
const FIELDS: [(&str, &str, &str); N + 8] = [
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
    (
        "Hierarchical keywords",
        "http://ns.adobe.com/lightroom/1.0/",
        "hierarchicalSubject",
    ),
    ("Lightroom flag", DM, "pick"),
    ("Lightroom good", DM, "good"),
];
const EMPTY: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"></rdf:RDF></x:xmpmeta>"#;
type Fields = [Option<String>; N];
fn xml(s: &str) -> Result<roxmltree::Document<'_>> {
    let doc = roxmltree::Document::parse_with_options(
        s,
        roxmltree::ParsingOptions {
            nodes_limit: 50000,
            ..Default::default()
        },
    )
    .map_err(err)?;
    if !crate::xmp::unambiguous_subject(&doc) {
        return Err("Cannot safely read XMP with multiple RDF subjects or xml:base".into());
    }
    Ok(doc)
}
#[test]
fn update_single_anonymous_subject() {
    for description in [r#"<rdf:Description/>"#, r#"<rdf:Description><other xmlns="urn:test">keep</other></rdf:Description>"#] {
        let input = format!(r#"<rdf:RDF xmlns:rdf="{RDF}">{description}</rdf:RDF>"#);
        let output = update(&input, &[(N, vec!["3".into()])]).unwrap();
        let doc = xml(&output).unwrap();
        assert_eq!(values(&doc, N), ["3"]);
        assert!(doc.descendants().filter(|n| crate::xmp::photo_description(*n)).all(|n| n.attribute((RDF, "about")).is_none()));
        if description.contains("keep") { assert!(output.contains(r#"<other xmlns="urn:test">keep</other>"#)); }
    }
}
#[test]
fn anonymous_subject_keywords_support_aliased_and_default_rdf() {
    for input in [
        r#"<r:RDF xmlns:r="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><r:Description xmlns:x="http://ns.adobe.com/xap/1.0/" x:Rating="4"/></r:RDF>"#,
        r#"<RDF xmlns="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><Description xmlns:x="http://ns.adobe.com/xap/1.0/" x:Rating="4"/></RDF>"#,
    ] {
        let output = update(input, &[(KEYWORDS, vec!["Birds".into(), "Trees".into()])]).unwrap();
        let doc = xml(&output).unwrap();
        assert_eq!(values(&doc, KEYWORDS), ["Birds", "Trees"]);
        assert_eq!(values(&doc, N), ["4"]);
    }
}
#[test]
fn metadata_rejects_multiple_subjects() {
    let xml = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xmp="http://ns.adobe.com/xap/1.0/"><rdf:Description rdf:about="" xmp:Rating="4"/><rdf:Description rdf:about="other" xmp:Label="Blue"/></rdf:RDF>"#;
    assert!(update(xml, &[(N, vec!["3".into()])]).is_err());
    assert!(self::xml(xml).is_err());
    assert!(update(&xml.replace("rdf:about=\"other\"", "rdf:about=\"\""), &[(N, vec!["3".into()])]).is_ok());
    let named = xml.replace("rdf:about=\"\"", "rdf:about=\"other\"");
    let output = update(&named, &[(N, vec!["3".into()])]).unwrap();
    let parsed = self::xml(&output).unwrap();
    let descriptions: Vec<_> = parsed.descendants().filter(|n| crate::xmp::photo_description(*n)).collect();
    assert_eq!(descriptions.len(), 2);
    assert!(descriptions.iter().all(|n| n.attribute((RDF, "about")) == Some("other")));
    assert_eq!(values(&parsed, N), ["3"]);
    assert!(self::xml(&named.replace("<rdf:RDF ", "<rdf:RDF xml:base=\"https://example.org/\" ")).is_err());
}
#[test]
fn named_subject_preserves_escaped_identity_and_other_metadata() {
    let input = r#"<r:RDF xmlns:r="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:x="http://ns.adobe.com/xap/1.0/"><r:Description r:about="https://example.test/a?x=1&amp;y=2" x:Label="Blue"/></r:RDF>"#;
    let output = update(input, &[(KEYWORDS, vec!["A & B <C>".into()])]).unwrap();
    let doc = xml(&output).unwrap();
    let descriptions: Vec<_> = doc.descendants().filter(|n| crate::xmp::photo_description(*n)).collect();
    assert_eq!(descriptions.len(), 1);
    assert_eq!(descriptions[0].attribute((RDF, "about")), Some("https://example.test/a?x=1&y=2"));
    assert!(output.contains("r:about=\"https://example.test/a?x=1&amp;y=2\""));
    assert_eq!(values(&doc, KEYWORDS), ["A & B <C>"]);
    assert_eq!(descriptions[0].attribute((XMP, "Label")), Some("Blue"));
    let mixed = input.replace("</r:RDF>", "<x:Other r:about=\"urn:other\"/></r:RDF>");
    assert!(update(&mixed, &[(N, vec!["3".into()])]).is_err());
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
        .filter(|n| crate::xmp::photo_description(*n))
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
    if !crate::xmp::writable_subject(&doc) { return Err("Cannot safely write ambiguous XMP subject".into()); }
    let mut roots = doc.descendants().filter(|n| n.has_tag_name((RDF, "RDF")));
    let root = roots.next().ok_or("Missing RDF")?;
    if roots.next().is_some() {
        return Err("Multiple RDF packets".into());
    }
    if !crate::xmp::supported_rdf(root) {
        return Err("No supported RDF container".into());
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
                    if *i == N && c != node && c.is_element() {
                        return Err(unsupported);
                    }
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
            DM => "xmpDM",
            "http://ns.adobe.com/lightroom/1.0/" => "lr",
            _ => "xmpRights",
        };
        add.push_str(&format!(
            r#"<{prefix}:{key} xmlns:{prefix}="{ns}" xmlns:rdf="{RDF}">{body}</{prefix}:{key}>"#
        ));
    }
    let mut out = old.to_owned();
    if !add.is_empty() {
        let existing = root.children().find(|n| n.has_tag_name((RDF, "Description")));
        if let Some(desc) = existing {
            let text = &old[desc.range()];
            if text.ends_with("/>") {
                let tag = text[1..].split(|c: char| c.is_whitespace() || c == '/' || c == '>').next().ok_or("Invalid Description")?;
                let at = desc.range().end - 2;
                edits.push((at..at + 2, format!(">{add}</{tag}>")));
            } else {
                let at = text.rfind("</").ok_or("Invalid Description")? + desc.range().start;
                edits.push((at..at, add));
            }
        } else {
            let at = old[root.range()].rfind("</").ok_or("Empty RDF container")? + root.range().start;
            edits.push((at..at, format!(r#"<rdf:Description xmlns:rdf="{RDF}" rdf:about="">{add}</rdf:Description>"#)));
        }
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
pub(crate) type Stems = std::collections::BTreeMap<crate::xmp::PathKey, (usize, usize)>;
fn stem_key(path: &Path) -> crate::xmp::PathKey { crate::xmp::matching_path(&path.with_extension("")) }
fn writer_stem_key(path: &Path) -> crate::xmp::PathKey {
    #[cfg(windows)] { stem_key(path) }
    #[cfg(not(windows))] { crate::xmp::matching_path(Path::new(&path.with_extension("").to_string_lossy().to_lowercase())) }
}
type PrivateCache = std::collections::HashMap<PathBuf, (std::time::SystemTime, std::collections::BTreeSet<crate::xmp::PathKey>)>;
fn check_private_write(path: &Path) -> Result<()> { check_private_write_cached(path, &mut PrivateCache::new()) }
fn check_private_write_cached(path: &Path, cache: &mut PrivateCache) -> Result<()> {
    let dir = path.parent().ok_or("Missing parent")?;
    let target = writer_stem_key(&suffix(path, ".xmp"));
    let modified = fs::metadata(dir).map_err(err)?.modified().map_err(err)?;
    if cache.get(dir).is_none_or(|(old, _)| *old != modified) {
        let mut stems = std::collections::BTreeSet::new();
        for entry in fs::read_dir(dir).map_err(err)? {
            let sibling = entry.map_err(err)?.path();
            if crate::decode::supported(&sibling) { stems.insert(writer_stem_key(&sibling)); }
        }
        cache.insert(dir.to_owned(), (modified, stems));
    }
    if cache[dir].1.contains(&target) {
        return Err("Private sidecar conflicts with another photo's Adobe sidecar.".into());
    }
    Ok(())
}
#[cfg(all(test, windows))]
#[test]
fn explicit_sidecar_never_becomes_another_photos_shared_sidecar() {
    let dir = std::env::temp_dir().join(format!("fastbridge-suffix-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&dir).unwrap();
    let owner = dir.join("A.NEF");
    let jpeg = dir.join("A.NEF.jpg");
    let raw = dir.join("A.NEF.CR3");
    std::fs::write(&owner, b"raw").unwrap();
    let mut cache = PrivateCache::new();
    check_private_write_cached(&owner, &mut cache).unwrap();
    assert_eq!(cache.len(), 1);
    std::fs::write(&jpeg, b"jpeg").unwrap();
    std::fs::write(&raw, b"raw").unwrap();
    cache.get_mut(&dir).unwrap().0 = std::time::UNIX_EPOCH;
    assert!(check_private_write_cached(&owner, &mut cache).is_err());
    std::fs::write(dir.join("A.NEF.xmp"), b"packet").unwrap();
    assert!(migration_sidecar(&jpeg, &mut Default::default()).unwrap().is_none());
    assert!(migration_sidecar(&raw, &mut Default::default()).unwrap().is_none());
    assert!(write_packet(&raw, true).is_err());
    assert!(write_packet(&owner, false).is_err());
    assert!(check_private_write(&owner).is_err());
    assert_eq!(migration_sidecar(&owner, &mut Default::default()).unwrap().as_deref(), Some("packet"));
    std::fs::remove_dir_all(dir).unwrap();
}
#[cfg(all(test, windows))]
#[test]
fn mixed_case_shared_sidecar_obeys_raw_pairing() {
    let dir = std::env::temp_dir().join(format!("fastbridge-case-pair-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&dir).unwrap();
    let raw = dir.join("A.NEF");
    let jpg = dir.join("a.JPG");
    let other_raw = dir.join("a.CR3");
    std::fs::write(&raw, b"raw").unwrap();
    std::fs::write(&jpg, b"jpeg").unwrap();
    std::fs::write(dir.join("A.xmp"), b"packet").unwrap();
    let mut cache = Default::default();
    assert!(migration_sidecar(&raw, &mut cache).unwrap().is_some());
    assert!(migration_sidecar(&jpg, &mut cache).unwrap().is_none());
    std::fs::write(&other_raw, b"raw").unwrap();
    let mut cache = Default::default();
    assert!(migration_sidecar(&raw, &mut cache).unwrap().is_none());
    assert!(migration_sidecar(&other_raw, &mut cache).unwrap().is_none());
    std::fs::remove_dir_all(dir).unwrap();
}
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
    let mut private_cache = PrivateCache::new();
    for (file, id, coords) in points {
        if safe_id(&file)? != id {
            return Err("Photo changed. Reopen Places.".into());
        }
        check_private_write_cached(&file, &mut private_cache)?;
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
        let explicit_owner = p.with_extension("");
        if shared.try_exists().map_err(err)?
            && !(crate::decode::supported(&explicit_owner) && explicit_owner.try_exists().map_err(err)?) {
            // Match the browser's RAW + JPEG pairing; never modify a shared path.
            let dir = p.parent().ok_or("Missing parent")?;
            if !cache.contains_key(dir) {
                let mut stems = Stems::new();
                for e in fs::read_dir(dir).map_err(err)? {
                    let path = e.map_err(err)?.path();
                    if crate::decode::supported(&path) {
                        let count = stems.entry(stem_key(&path)).or_default();
                        count.0 += 1;
                        count.1 += usize::from(crate::decode::raw(&path));
                    }
                }
                cache.insert(dir.to_owned(), stems);
            }
            let (total, raw) = cache[dir]
                .get(&stem_key(p))
                .copied()
                .unwrap_or_default();
            if total == 1 || (crate::decode::raw(p) && raw == 1) {
                base = read(&shared)?
            }
        }
    }
    Ok(Packet {
        path,
        old,
        base,
        adobe: false,
    })
}
type AdobeStems =
    std::collections::HashMap<PathBuf, std::collections::BTreeMap<crate::xmp::PathKey, (usize, usize, usize)>>;
fn write_packet(p: &Path, adobe: bool) -> Result<Packet> {
    write_packet_cached(p, adobe, &mut AdobeStems::new(), &mut PrivateCache::new())
}
fn write_packet_cached(p: &Path, adobe: bool, cache: &mut AdobeStems, private_cache: &mut PrivateCache) -> Result<Packet> {
    if !adobe || !crate::decode::raw(p) {
        check_private_write_cached(p, private_cache)?;
        return packet(p);
    }
    let private = case_path(suffix(p, ".xmp"))?;
    if read(&private)?.is_some() {
        return Err(format!(
            "Existing FastBridge sidecar conflicts with Adobe naming: {}",
            private.display()
        ));
    }
    let stem = writer_stem_key(p);
    let dir = p.parent().ok_or("Missing parent")?;
    if !cache.contains_key(dir) {
        let mut stems: std::collections::BTreeMap<crate::xmp::PathKey, (usize, usize, usize)> =
            Default::default();
        for entry in fs::read_dir(dir).map_err(err)? {
            let path = entry.map_err(err)?.path();
            if !crate::decode::supported(&path) {
                continue;
            }
            let Some(_name) = path.file_stem() else {
                continue;
            };
            let count = stems
                .entry(writer_stem_key(&path))
                .or_default();
            if crate::decode::raw(&path) {
                count.0 += 1;
            } else if path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("jpg") || x.eq_ignore_ascii_case("jpeg"))
            {
                count.1 += 1;
            } else {
                count.2 += 1;
            }
        }
        cache.insert(dir.to_path_buf(), stems);
    }
    let (raw, jpeg, other) = cache[dir].get(&stem).copied().unwrap_or_default();
    if raw != 1 || jpeg > 1 || other != 0 {
        return Err("Ambiguous same-stem files. Cannot choose Adobe sidecar.".into());
    }
    let path = case_path(p.with_extension("xmp"))?;
    let explicit_owner = p.with_extension("");
    if crate::decode::supported(&explicit_owner) && explicit_owner.try_exists().map_err(err)? {
        return Err("Adobe sidecar conflicts with another photo's explicit sidecar.".into());
    }
    let old = read(&path)?;
    Ok(Packet {
        path,
        old,
        base: None,
        adobe: true,
    })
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
        let conventional = crate::decode::raw(file)
            && file
                .with_extension("xmp")
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&sidecar.as_os_str().to_string_lossy());
        let dng = crate::decode::extension(file) == "dng";
        let route = if !conventional {
            "Private sidecar · open in FastBridge"
        } else if dng {
            "DNG · check Adobe sidecar settings"
        } else {
            "Adobe RAW sidecar"
        };
        Self {
            route,
            eligible,
            native,
            check: !conventional || dng || native > 0,
        }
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
        self.confirm_with_hook(|| {})
    }
    fn confirm_with_hook(&self, before_final_check: impl FnOnce()) -> Result<String> {
        let mut hook = Some(before_final_check);
        let mut verify = |final_check: bool| -> Result<()> {
            if safe_id(&self.file)? != self.id
                || self.recipe_watch
                    && crate::develop::saved_recipe_if_present(&self.file)? != self.recipe
            {
                return Err("Photo or sidecar changed. Reopen File Info.".into());
            }
            if final_check { hook.take().unwrap()(); }
            if write_packet(&self.file, self.before.adobe)? != self.before {
                return Err("Photo or sidecar changed. Reopen File Info.".into());
            }
            Ok(())
        };
        verify(false)?;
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
            verify_tmp()?;
            // Check the source last to reduce, but not eliminate, the race
            // between verification and replacement by another application.
            verify(true)?;
            fs::rename(&tmp, path).map_err(err)?;
            format!("Updated • Backup at {}", backup.display())
        } else {
            verify_tmp()?;
            verify(true)?;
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
fn validate_lightroom_rating(doc: &roxmltree::Document<'_>, rating: &str) -> Result<()> {
    let (flag, _, _) = source_lightroom(doc)?;
    if matches!(flag, Some(-1) if rating != "-1") || matches!(flag, Some(1) if rating == "-1") {
        return Err("Lightroom flag and the requested rating cannot be safely reconciled. Resolve the flag in Lightroom before writing ratings.".into());
    }
    Ok(())
}
fn preview_rating(row: &Row, before: Packet) -> Result<Option<Plan>> {
    if crate::xmp::parse(before.data()).is_some_and(|m| m.external_flag_conflict) {
        return Err("Lightroom flag and rating conflict or cannot be read safely. Resolve the flag in Lightroom before writing ratings.".into());
    }
    let doc = xml(before.data())?;
    let old = values(&doc, N);
    let next = vec![if row.mark.reject { "-1".into() } else { row.mark.stars.to_string() }];
    validate_lightroom_rating(&doc, &next[0])?;
    let after = update(before.data(), &[(N, next.clone())])?;
    if old == next { return Ok(None); }
    if source_lightroom(&doc)?.2.is_some_and(|r| r.to_string() == next[0]) { return Ok(None); }
    if old.is_empty() && row.mark.mask & 3 != 3 { return Ok(None); }
    if row.mark.mask & 3 != 3 {
        return Err(format!("Rating is not an explicit local choice for {}. Set its rating or rejection in FastBridge before writing.", row.path.display()));
    }
    Ok(Some(Plan {
        file: row.path.clone(), id: row.identity, before, after,
        diff: vec![format!("Rating    {old:?}   →   {next:?}")],
        recipe: None, compatibility: None, recipe_watch: false,
    }))
}
fn source_lightroom(doc: &roxmltree::Document<'_>) -> Result<(Option<i8>, Option<bool>, Option<i8>)> {
    let source_flag = crate::xmp::lightroom_flag(doc).map_err(|_| "Cannot safely replace ambiguous Lightroom flag.")?;
    let mut goods = Vec::new();
    for desc in doc.descendants().filter(|n| crate::xmp::photo_description(*n)) {
        goods.extend(desc.attributes().filter(|a| a.namespace() == Some(DM) && a.name() == "good").map(|a| a.value()));
        for child in desc.children().filter(|n| n.has_tag_name((DM, "good"))) {
            if child.attributes().len() != 0 || child.children().count() != 1 || !child.first_child().is_some_and(|c| c.is_text()) { return Err("Cannot safely replace complex Lightroom good flag.".into()); }
            goods.push(child.text().ok_or("Cannot safely read Lightroom good flag.")?);
        }
    }
    let source_good = match goods.as_slice() {
        [] => None,
        [v] => match v.trim() { "true" | "True" | "1" => Some(true), "false" | "False" | "0" => Some(false), _ => return Err("Cannot safely read Lightroom good flag.".into()) },
        _ => return Err("Cannot safely replace repeated Lightroom good flags.".into()),
    };
    if source_good.is_some() && !matches!((source_flag, source_good), (Some(1), Some(true)) | (Some(-1), Some(false))) {
        return Err("Lightroom flag and good metadata disagree. Resolve the conflict in Lightroom before writing flags.".into());
    }
    let ratings = values(doc, N);
    let old_rating = match ratings.as_slice() {
        [] => None,
        [v] => {
            let value = v.trim().parse::<f64>().map_err(|_| "Cannot safely replace complex or repeated Rating metadata.")?;
            if !value.is_finite() || value.fract() != 0. || !(-1. ..=5.).contains(&value) { return Err("Cannot safely replace complex or repeated Rating metadata.".into()); }
            Some(value as i8)
        }
        _ => return Err("Cannot safely replace complex or repeated Rating metadata.".into()),
    };
    if source_flag == Some(-1) && old_rating.is_some_and(|r| r > 0) || source_flag == Some(1) && old_rating == Some(-1) {
        return Err("Lightroom flag and rating conflict. Resolve the conflict in Lightroom before writing metadata.".into());
    }
    Ok((source_flag, source_good, old_rating))
}
fn preview_flag(row: &Row, before: Packet) -> Result<Option<Plan>> {
    let doc = xml(before.data())?;
    let (source_flag, source_good, old_rating) = source_lightroom(&doc)?;
    let source_mark = crate::xmp::parse(before.data()).ok_or("Cannot safely read sidecar marks.")?;
    if source_mark.external_flag_conflict {
        return Err("Lightroom flag and rating conflict or cannot be read safely. Resolve the flag in Lightroom before writing flags.".into());
    }
    if row.mark.mask & 16 == 0 {
        return Err("Flag is not an explicit local choice. Set Pick, Reject or Unflagged in FastBridge first.".into());
    }
    let flag = if row.mark.reject { -1 } else if row.mark.pick { 1 } else { 0 };
    let rating = if row.mark.mask & 3 == 3 { Some(row.mark.rating()) } else { None };
    let target_good = match flag { 1 => Some(true), -1 => Some(false), _ => None };
    if source_flag == Some(flag) && source_good == target_good && rating.is_none_or(|v| old_rating == Some(v)) { return Ok(None); }
    if rating.is_none() && old_rating == Some(-1) && flag != -1 {
        return Err("Set an explicit rating in FastBridge before clearing the existing rejection.".into());
    }
    let mut changes = vec![(FLAG, vec![flag.to_string()])];
    changes.push((GOOD, if flag == 1 { vec!["true".into()] } else if flag == -1 { vec!["false".into()] } else { vec![] }));
    if let Some(rating) = rating { changes.push((N, vec![rating.to_string()])); }
    let after = update(before.data(), &changes)?;
    let checked = crate::xmp::parse(&after).ok_or("Cannot verify proposed sidecar.")?;
    if checked.external_flag_conflict || checked.reject != row.mark.reject || checked.pick != row.mark.pick {
        return Err("Proposed flag and rating cannot be represented safely.".into());
    }
    if after == before.data() { return Ok(None); }
    let mut diff = vec![format!("Lightroom flag    {source_flag:?}   →   {flag}"), format!("Lightroom good    {source_good:?}   →   {target_good:?}")];
    if let Some(rating) = rating { diff.push(format!("Rating    {:?}   →   {rating}", values(&doc, N))); }
    Ok(Some(Plan { file: row.path.clone(), id: row.identity, before, after, diff, recipe: None, compatibility: None, recipe_watch: false }))
}
fn preview(row: &Row, before: Packet, marks: bool, include_develop: bool) -> Result<Option<Plan>> {
    let recipe = if include_develop {
        crate::develop::saved_recipe_if_present(&row.path)?
    } else {
        None
    };
    preview_recipe(row, before, marks, recipe, include_develop)
}
fn preview_recipe(
    row: &Row,
    before: Packet,
    marks: bool,
    recipe: Option<crate::develop::Recipe>,
    recipe_watch: bool,
) -> Result<Option<Plan>> {
    if marks && row.mark.mask & 3 == 3 && crate::xmp::parse(before.data()).is_some_and(|m| m.external_flag_conflict) {
        return Err("Lightroom flag and rating conflict or cannot be read safely. Resolve the flag in Lightroom before writing ratings.".into());
    }
    let doc = xml(before.data())?;
    if marks && row.mark.mask & 3 == 3 {
        validate_lightroom_rating(&doc, &row.mark.rating().to_string())?;
    }
    if marks && row.mark.mask & 8 != 0 && values(&doc, KEYWORDS).len() + values(&doc, HIERARCHICAL).len() > 1024 {
        return Err(
            "Cannot replace keywords: the XMP packet exceeds the 1024-keyword browsing limit."
                .into(),
        );
    }
    let mut changes = vec![];
    let mut diff = vec![];
    for (i, (field, ..)) in FIELDS.iter().enumerate() {
        let old = values(&doc, i);
        let next = match i {
            N if marks && row.mark.mask & 3 == 3 => vec![if row.mark.reject {
                "-1".into()
            } else {
                row.mark.stars.to_string()
            }],
            LABEL if marks && row.mark.mask & 4 != 0 => vec![row.mark.label.clone()],
            KEYWORDS if marks && row.mark.mask & 8 != 0 => {
                let mut flat = Vec::new();
                for keyword in &row.mark.keywords {
                    let leaf = keyword.rsplit('|').next().unwrap_or_default().trim();
                    if !leaf.is_empty() && !flat.iter().any(|x: &String| x == leaf) {
                        flat.push(leaf.to_owned());
                    }
                }
                flat
            }
            HIERARCHICAL if marks && row.mark.mask & 8 != 0 => row
                .mark
                .keywords
                .iter()
                .filter(|x| x.contains('|'))
                .cloned()
                .collect(),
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
    if marks && row.mark.mask & 8 != 0 {
        let proposed = xml(&after)?;
        if values(&proposed, KEYWORDS).len() + values(&proposed, HIERARCHICAL).len() > 1024 {
            return Err(
                "Cannot write keywords: the proposed XMP exceeds the 1024-keyword browsing limit."
                    .into(),
            );
        }
    }
    let mut compatibility = None;
    if let Some(recipe) = &recipe {
        let (eligible, native) =
            crate::develop::migration::mask_projection(recipe, Some(&row.path));
        compatibility = Some(Compatibility::review(
            &row.path,
            &before.path,
            eligible,
            native.len(),
        ));
        for (id, reason) in native {
            diff.push(format!("Mask {id}: {reason}"));
        }
        let native_global = crate::develop::migration::native_global(recipe, Some(&row.path));
        if !native_global.is_empty() {
            compatibility.as_mut().unwrap().check = true;
            diff.push(format!(
                "FastBridge-only adjustments: {}",
                native_global.join(", ")
            ));
        }
        if recipe.crop != [0.; 4] {
            compatibility.as_mut().unwrap().check = true;
            diff.push("Check crop in Adobe: transfer depends on the source metadata and can be approximate or omitted.".into());
        }
        if recipe.temperature != 0. || recipe.tint != 0. {
            compatibility.as_mut().unwrap().check = true;
            diff.push("Check white balance in Adobe: transfer depends on the source metadata and can be approximate or omitted.".into());
        }
        let merged = crate::develop::migration::merge_develop_for_photo(&after, recipe, &row.path)?;
        if merged != after {
            diff.push(format!(
                "Saved Develop settings: Exposure {:+.2} EV; tone, color, detail and curves",
                recipe.exposure
            ));
        }
        after = merged;
    }
    if after == before.data() {
        return Ok(None);
    }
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
    pub fn open(
        &mut self,
        files: Vec<(PathBuf, Mark)>,
        read_xmp: bool,
        adobe_naming: bool,
        include_develop: bool,
    ) {
        *self = Self::default();
        self.visible = true;
        if files.is_empty() {
            self.status = "Select a photo first.".into();
            return;
        }
        self.job = Some(thread::spawn(move || {
            let mut state = State::load(files, read_xmp)?;
            state.adobe_naming = adobe_naming;
            state.include_develop = include_develop;
            Ok(state)
        }))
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
            ui.small("Write the ratings shown when File Info opened. Reject is written as XMP Rating -1. Rejecting clears stars, so clearing rejection writes 0 until you set a new rating.");
            ui.small("Only ratings explicitly set in FastBridge are written. Set a rating again to include a legacy partial rating.");
            if ui.button("Review ratings only…").clicked(){action=Some(edit::Action::Ratings)}
            ui.small("Write explicitly set Pick, Reject or Unflagged to Lightroom XMP, along with an explicitly set rating. Rejected ratings are -1; existing conflicts require resolution in Lightroom.");
            if ui.button("Review flags…").clicked(){action=Some(edit::Action::Flags)}
            ui.small("Optional • write saved local IPTC fields for the selection to XMP.");
            ui.checkbox(&mut s.marks,"Also replace rating, label and keywords with browser values");
            if s.marks { ui.small("Only fields explicitly changed in FastBridge are copied; inherited values stay unchanged. Set a legacy partial rating again to include it."); }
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
   if !self.status.is_empty(){ui.label(&self.status);}
  if ui.button("Close").clicked(){self.visible=false}
 });
        if self.writing.is_none() && (!self.visible || modal.should_close()) {
            *self = Self::default()
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn rating_only_refuses_structured_rating_even_if_value_matches() {
        use super::*;
        let input = format!(r#"<rdf:RDF xmlns:rdf="{RDF}" xmlns:xmp="{XMP}"><rdf:Description rdf:about=""><xmp:Rating><rdf:Bag><rdf:li>4</rdf:li><rdf:li>5</rdf:li></rdf:Bag></xmp:Rating></rdf:Description></rdf:RDF>"#);
        let before = Packet { path: "test.nef.xmp".into(), old: Some(input), base: None, adobe: false };
        let row = Row { identity: Default::default(), path: "test.nef".into(), local: Default::default(), effective: Default::default(), mark: Mark { stars: 4, ..Default::default() } };
        assert!(preview_rating(&row, before).err().unwrap().contains("complex or repeated"));
    }
    #[test]
    fn rating_only_refuses_unconfirmed_inherited_value() {
        use super::*;
        let existing = update(EMPTY, &[(N, vec!["4".into()])]).unwrap();
        let before = Packet { path: "test.nef.xmp".into(), old: Some(existing), base: None, adobe: false };
        let row = Row { identity: Default::default(), path: "test.nef".into(), local: Default::default(), effective: Default::default(), mark: Mark::default() };
        assert!(preview_rating(&row, before).err().unwrap().contains("explicit local choice"));
    }
    #[test]
    fn rating_only_skips_untouched_unrated_and_equivalent_inherited_value() {
        use super::*;
        let row = Row { identity: Default::default(), path: "test.nef".into(), local: Default::default(), effective: Default::default(), mark: Mark::default() };
        let packet = |old| Packet { path: "test.nef.xmp".into(), old: Some(old), base: None, adobe: false };
        assert!(preview_rating(&row, packet(EMPTY.into())).unwrap().is_none());
        let mut rated = row.clone();
        rated.mark.stars = 4;
        assert!(preview_rating(&rated, packet(EMPTY.into())).unwrap().is_none());
        let input = update(EMPTY, &[(N, vec!["4.0".into()])]).unwrap();
        assert!(preview_rating(&rated, packet(input)).unwrap().is_none());
    }
    #[test]
    fn browser_values_preserve_unowned_sidecar_fields() {
        use super::*;
        let input = update(EMPTY, &[(N, vec!["5".into()]), (LABEL, vec!["Blue".into()]), (KEYWORDS, vec!["Birds".into()])]).unwrap();
        let before = Packet { path: "test.nef.xmp".into(), old: Some(input), base: None, adobe: false };
        let mut row = Row { identity: Default::default(), path: "test.nef".into(), local: Default::default(), effective: Default::default(), mark: Mark::default() };
        row.local[0] = Some("New title".into());
        let out = preview(&row, before, true, false).unwrap().unwrap().after;
        let doc = xml(&out).unwrap();
        assert_eq!(values(&doc, N), ["5"]);
        assert_eq!(values(&doc, LABEL), ["Blue"]);
        assert_eq!(values(&doc, KEYWORDS), ["Birds"]);
    }
    #[test]
    fn flag_review_rejects_conflict_and_requires_explicit_choice() {
        let packet = |flag: &str, rating: &str| format!(r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:r="http://ns.adobe.com/xap/1.0/" xmlns:d="http://ns.adobe.com/xmp/1.0/DynamicMedia/"><rdf:Description d:pick="{flag}" r:Rating="{rating}"/></rdf:RDF>"#);
        let before = |s: String| Packet { path: "test.nef.xmp".into(), old: Some(s), base: None, adobe: false };
        let mut row = Row { identity: Default::default(), path: "test.nef".into(), local: Default::default(), effective: Default::default(), mark: Mark::default() };
        assert!(preview_flag(&row, before(packet("0", "0"))).is_err());
        row.mark.set_flag(1);
        assert!(preview_flag(&row, before(packet("-1", "3"))).is_err());
        assert!(preview_flag(&row, before(packet("1", "-1"))).is_err());
        assert!(preview_flag(&row, before(packet("invalid", "0"))).is_err());
        row.mark.set_stars(3);
        assert!(preview_flag(&row, before(packet("1", "-1"))).is_err());
        assert!(preview_flag(&row, before(packet("-1", "3.00"))).is_err());
        assert!(preview_flag(&row, before(packet("0", "unknown"))).is_err());
        assert!(preview_rating(&row, before(packet("-1", "3.00"))).is_err());
        assert!(preview_rating(&row, before(packet("1", "-1.00"))).is_err());
        assert!(preview_recipe(&row, before(packet("-1", "3.00")), true, None, false).is_err());
        assert!(preview_recipe(&row, before(packet("1", "-1.00")), true, None, false).is_err());
        let bad_good = packet("1", "3").replace("d:pick=\"1\"", "d:pick=\"1\" d:good=\"false\"");
        assert!(preview_flag(&row, before(bad_good.clone())).is_err());
        assert!(preview_rating(&row, before(bad_good.clone())).is_err());
        assert!(preview_recipe(&row, before(bad_good), true, None, false).is_err());
        let mut pick_only = row.clone();
        pick_only.mark = Mark::default();
        pick_only.mark.set_flag(1);
        assert!(preview_flag(&pick_only, before(packet("0", "-1.00"))).is_err());
        let source = before(packet("0", "3"));
        let result = preview_flag(&row, source).unwrap().unwrap();
        assert_eq!(values(&xml(&result.after).unwrap(), N), ["3"]);
        assert_eq!(crate::xmp::lightroom_flag(&xml(&result.after).unwrap()).unwrap(), Some(1));
        assert!(result.diff.iter().any(|d| d.contains("Lightroom flag")));
        let mut inherited = row.clone();
        inherited.mark = Mark { stars: 3, ..Default::default() };
        assert!(preview_rating(&inherited, before(packet("0", "3.00"))).unwrap().is_none());
    }
    #[test]
    fn generate_lightroom_flag_reopen_fixtures() {
        let Some(root) = std::env::var_os("FASTBRIDGE_FLAG_REOPEN") else { return; };
        for (dir, flag, stars) in [("picked", 1, 3), ("rejected", 2, 0), ("unflagged", 0, 0)] {
            let photo = PathBuf::from(&root).join(dir).join("photo.NEF");
            let mut mark = Mark::default();
            mark.set_stars(stars);
            mark.set_flag(flag);
            let row = Row { identity: safe_id(&photo).unwrap(), path: photo.clone(), local: Default::default(), effective: Default::default(), mark: mark.clone() };
            let plan = preview_flag(&row, write_packet(&photo, true).unwrap()).unwrap().unwrap();
            plan.confirm().unwrap();
            let output = fs::read_to_string(photo.with_extension("xmp")).unwrap();
            let doc = xml(&output).unwrap();
            assert_eq!(crate::xmp::lightroom_flag(&doc).unwrap(), Some(if flag == 2 { -1 } else { flag as i8 }));
            assert_eq!(values(&doc, GOOD), if flag == 1 { vec!["true"] } else if flag == 2 { vec!["false"] } else { vec![] });
            let result = crate::xmp::parse(&output).unwrap();
            assert_eq!((result.stars, result.reject, result.pick), (mark.stars, mark.reject, mark.pick));
        }
    }
    #[test]
    fn genuine_lightroom_flag_is_preserved_when_writing_rating() {
        let Some(root) = std::env::var_os("FASTBRIDGE_LIGHTROOM_FLAGS") else { return; };
        for (file, expected) in [("picked.xmp", "1"), ("rejected.xmp", "-1"), ("unflagged.xmp", "0")] {
            let input = fs::read_to_string(PathBuf::from(&root).join(file)).unwrap();
            let before = xml(&input).unwrap();
            let flag = |doc: &roxmltree::Document<'_>| doc.descendants().find_map(|n| n.attribute(("http://ns.adobe.com/xmp/1.0/DynamicMedia/", "pick")).map(str::to_owned));
            assert_eq!(flag(&before).as_deref(), Some(expected));
            let mark = crate::xmp::parse(&input).unwrap();
            assert_eq!(mark.pick, expected == "1");
            assert_eq!(mark.reject, expected == "-1");
            if expected == "-1" { assert!(validate_lightroom_rating(&before, "3").is_err()); }
            if expected == "1" { assert!(validate_lightroom_rating(&before, "-1").is_err()); }
            let out = update(&input, &[(N, vec!["3".into()])]).unwrap();
            let after = xml(&out).unwrap();
            assert_eq!(flag(&after).as_deref(), Some(expected));
            assert_eq!(values(&after, N), ["3"]);
        }
        let conflict = fs::read_to_string(PathBuf::from(&root).join("rejected-three.xmp")).unwrap();
        let mark = crate::xmp::parse(&conflict).unwrap();
        assert_eq!((mark.stars, mark.reject, mark.external_flag_conflict), (3, false, true));
        assert!(validate_lightroom_rating(&xml(&conflict).unwrap(), "3").is_err());
    }
    #[test]
    fn structured_or_empty_lightroom_flags_block_rating_writes() {
        for flag in ["<d:pick/>", "<d:pick rdf:resource='urn:test'/>", "<d:pick><rdf:Description/></d:pick>", "<d:pick>1<!--split-->0</d:pick>"] {
            let input = format!(r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:d="http://ns.adobe.com/xmp/1.0/DynamicMedia/"><rdf:Description>{flag}</rdf:Description></rdf:RDF>"#);
            assert!(validate_lightroom_rating(&xml(&input).unwrap(), "3").is_err());
        }
    }
    #[test]
    fn rating_only_preserves_other_metadata_and_encodes_reject() {
        use super::*;
        let existing = update(EMPTY, &[(N, vec!["2".into()]), (LABEL, vec!["Blue".into()]), (KEYWORDS, vec!["Birds".into()])]).unwrap();
        let before = Packet { path: "test.nef.xmp".into(), old: Some(existing), base: None, adobe: false };
        let mut mark = Mark::default();
        mark.set_stars(4);
        mark.set_reject(true);
        let mut row = Row { identity: Default::default(), path: "test.nef".into(), local: Default::default(), effective: Default::default(), mark };
        row.local[0] = Some("Local title".into());
        let rejected = preview_rating(&row, before).unwrap().unwrap().after;
        let doc = xml(&rejected).unwrap();
        assert_eq!(values(&doc, N), ["-1"]);
        assert_eq!(values(&doc, LABEL), ["Blue"]);
        assert_eq!(values(&doc, KEYWORDS), ["Birds"]);
        assert!(values(&doc, 0).is_empty());
        row.mark.set_reject(false);
        let before = Packet { path: "test.nef.xmp".into(), old: Some(rejected), base: None, adobe: false };
        let restored = preview_rating(&row, before).unwrap().unwrap().after;
        assert_eq!(values(&xml(&restored).unwrap(), N), ["0"]);
    }
    #[test]
    fn snapshot_metadata_is_not_read_as_photo_metadata() {
        use super::*;
        let input = format!(
            r#"<rdf:RDF xmlns:rdf="{RDF}" xmlns:xmp="{XMP}" xmlns:dc="{DC}" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"><rdf:Description xmp:Label="Green"><dc:subject><rdf:Bag><rdf:li>Current</rdf:li></rdf:Bag></dc:subject><crs:Snapshots><rdf:Seq><rdf:li><rdf:Description xmp:Label="Red"><dc:subject><rdf:Bag><rdf:li>Old</rdf:li></rdf:Bag></dc:subject></rdf:Description></rdf:li></rdf:Seq></crs:Snapshots></rdf:Description></rdf:RDF>"#
        );
        let doc = xml(&input).unwrap();
        assert_eq!(values(&doc, LABEL), ["Green"]);
        assert_eq!(values(&doc, KEYWORDS), ["Current"]);
        let out = update(
            &input,
            &[(LABEL, vec!["Blue".into()]), (KEYWORDS, vec!["New".into()])],
        )
        .unwrap();
        assert_eq!(values(&xml(&out).unwrap(), LABEL), ["Blue"]);
        assert_eq!(values(&xml(&out).unwrap(), KEYWORDS), ["New"]);
        assert!(out.contains("xmp:Label=\"Red\"") && out.contains(">Old</rdf:li>"));
    }
    #[test]
    fn snapshot_only_rdf_is_neither_read_nor_written() {
        let input = format!(
            r#"<root xmlns:rdf="{RDF}" xmlns:xmp="{XMP}" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"><crs:Snapshots><rdf:RDF><rdf:Description xmp:Label="Red"/></rdf:RDF></crs:Snapshots></root>"#
        );
        assert!(values(&xml(&input).unwrap(), LABEL).is_empty());
        assert!(crate::xmp::parse(&input).unwrap().label.is_empty());
        assert!(update(&input, &[(LABEL, vec!["Blue".into()])]).is_err());
        let foreign = input
            .replace("crs:Snapshots", "other:snapshot")
            .replace("<root ", "<root xmlns:other='urn:other' ");
        assert!(values(&xml(&foreign).unwrap(), LABEL).is_empty());
        assert!(crate::xmp::parse(&foreign).unwrap().label.is_empty());
        assert!(update(&foreign, &[(LABEL, vec!["Blue".into()])]).is_err());
    }
    #[test]
    fn over_limit_keywords_block_mark_write() {
        let keywords = (0..1024).map(|i| format!("Keyword{i}")).collect();
        let existing = update(
            EMPTY,
            &[
                (KEYWORDS, keywords),
                (HIERARCHICAL, vec!["Nature|Birds".into()]),
            ],
        )
        .unwrap();
        let before = Packet {
            path: "test.nef.xmp".into(),
            old: Some(existing),
            base: None,
            adobe: false,
        };
        let row = Row {
            identity: Default::default(),
            path: "test.nef".into(),
            local: Default::default(),
            effective: Default::default(),
            mark: Mark { mask: 8, ..Default::default() },
        };
        assert!(
            preview(&row, before, true, false)
                .err()
                .unwrap()
                .contains("1024-keyword")
        );
    }
    #[test]
    fn proposed_keywords_over_limit_are_rejected() {
        let before = Packet {
            path: "test.nef.xmp".into(),
            old: Some(EMPTY.into()),
            base: None,
            adobe: false,
        };
        let row = Row {
            identity: Default::default(),
            path: "test.nef".into(),
            local: Default::default(),
            effective: Default::default(),
            mark: Mark {
                mask: 8,
                keywords: (0..513).map(|i| format!("Parent|Child{i}")).collect(),
                ..Default::default()
            },
        };
        assert!(
            preview(&row, before, true, false)
                .err()
                .unwrap()
                .contains("proposed XMP")
        );
    }
    use super::*;
    #[test]
    fn hierarchical_keywords_round_trip_and_unrelated_edits_preserve_them() {
        let existing = update(
            EMPTY,
            &[
                (KEYWORDS, vec!["Birds".into()]),
                (HIERARCHICAL, vec!["Nature|Birds".into()]),
            ],
        )
        .unwrap();
        let before = Packet {
            path: "test.nef.xmp".into(),
            old: Some(existing.clone()),
            base: None,
            adobe: false,
        };
        let mut row = Row {
            identity: Default::default(),
            path: "test.nef".into(),
            local: Default::default(),
            effective: Default::default(),
            mark: Mark {
                mask: 8,
                keywords: vec![
                    "Birds".into(),
                    "Nature|Birds".into(),
                    "Places|City".into(),
                    "Travel".into(),
                ],
                ..Default::default()
            },
        };
        row.local[0] = Some("A title".into());
        let unchanged = preview(&row, before.clone(), false, false)
            .unwrap()
            .unwrap()
            .after;
        assert_eq!(
            values(&xml(&unchanged).unwrap(), HIERARCHICAL),
            vec!["Nature|Birds"]
        );
        let changed = preview(&row, before, true, false).unwrap().unwrap().after;
        let doc = xml(&changed).unwrap();
        assert_eq!(values(&doc, KEYWORDS), vec!["Birds", "City", "Travel"]);
        assert_eq!(
            values(&doc, HIERARCHICAL),
            vec!["Nature|Birds", "Places|City"]
        );
        assert!(update("<bad>", &[(KEYWORDS, vec!["x".into()])]).is_err());
    }
    #[test]
    fn compatibility_marks_private_and_partial_writes() {
        let status = |photo: &str, xmp: &str, skipped| {
            Compatibility::review(Path::new(photo), Path::new(xmp), 2, skipped)
        };
        assert!(!status("photo.NEF", "photo.XMP", 0).check);
        assert!(status("photo.NEF", "photo.xmp", 1).check);
        assert!(status("photo.NEF", "photo.NEF.xmp", 0).check);
        assert!(status("photo.DNG", "photo.xmp", 0).check);
        assert!(status("photo.jpg", "photo.jpg.xmp", 0).check);
    }
    #[test]
    fn sidecar_review_flags_untranslated_global_adjustments() {
        let before = Packet {
            path: "test.xmp".into(),
            old: Some(EMPTY.into()),
            base: None,
            adobe: true,
        };
        let row = Row {
            identity: Default::default(),
            path: "test.nef".into(),
            local: Default::default(),
            effective: Default::default(),
            mark: Mark::default(),
        };
        let mut recipe = crate::develop::Recipe::default();
        recipe.distortion = 20.;
        let plan = preview_recipe(&row, before, false, Some(recipe), false)
            .unwrap()
            .unwrap();
        assert!(plan.compatibility.unwrap().check);
        assert!(
            plan.diff.iter().any(
                |line| line.contains("FastBridge-only") && line.contains("Lens or perspective")
            )
        );
    }
    #[test]
    fn sidecar_review_warnings_match_selected_controls() {
        let row = Row {
            identity: Default::default(),
            path: "test.nef".into(),
            local: Default::default(),
            effective: Default::default(),
            mark: Mark::default(),
        };
        let review = |recipe| {
            let before = Packet {
                path: "test.xmp".into(),
                old: Some(EMPTY.into()),
                base: None,
                adobe: true,
            };
            preview_recipe(&row, before, false, Some(recipe), false)
                .unwrap()
                .unwrap()
                .diff
                .join("\n")
        };
        let mut recipe = crate::develop::Recipe::default();
        recipe.recover = true;
        recipe.camera_colour = false;
        let text = review(recipe);
        assert!(text.contains("Highlight recovery") && text.contains("Standard profile selection"));
        let mut crop = crate::develop::Recipe::default();
        crop.crop[0] = 0.1;
        let text = review(crop);
        assert!(text.contains("Check crop") && !text.contains("Check white balance"));
        let mut white = crate::develop::Recipe::default();
        white.temperature = 10.;
        let text = review(white);
        assert!(text.contains("Check white balance") && !text.contains("Check crop"));
    }
    #[test]
    fn standard_profile_warning_is_limited_to_raw_files() {
        let mut recipe = crate::develop::Recipe::default();
        recipe.camera_colour = false;
        assert!(
            crate::develop::migration::native_global(&recipe, Some(Path::new("test.nef")))
                .contains(&"Standard profile selection")
        );
        for path in ["test.jpg", "test.tif"] {
            assert!(
                !crate::develop::migration::native_global(&recipe, Some(Path::new(path)))
                    .contains(&"Standard profile selection")
            );
        }
    }
    #[test]
    fn recovery_warning_matches_active_processing_path() {
        let mut recipe = crate::develop::Recipe::default();
        recipe.recover = true;
        recipe.process18 = false;
        assert!(
            crate::develop::migration::native_global(&recipe, Some(Path::new("test.nef")))
                .contains(&"Highlight recovery")
        );
        assert!(
            !crate::develop::migration::native_global(&recipe, Some(Path::new("test.jpg")))
                .contains(&"Highlight recovery")
        );
        recipe.process18 = true;
        assert!(
            crate::develop::migration::native_global(&recipe, Some(Path::new("test.jpg")))
                .contains(&"Highlight recovery")
        );
    }
    #[test]
    fn adobe_sidecar_ownership_and_stale_writes() {
        let root = std::env::temp_dir().join(format!(
            "fb-xmp-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let raw = root.join("pair.nef");
        fs::write(&raw, b"raw").unwrap();
        fs::write(root.join("pair.jpg"), b"jpeg").unwrap();
        let before = write_packet(&raw, true).unwrap();
        assert_eq!(before.path, root.join("pair.xmp"));
        let row = Row {
            identity: safe_id(&raw).unwrap(),
            path: raw.clone(),
            local: Default::default(),
            effective: Default::default(),
            mark: Mark {
                mask: 11,
                stars: 4,
                keywords: vec!["FastBridge".into()],
                ..Default::default()
            },
        };
        let plan = preview(&row, before, true, false).unwrap().unwrap();
        fs::write(root.join("pair.xmp"), EMPTY).unwrap();
        assert!(plan.confirm().is_err());
        let plan = preview(&row, write_packet(&raw, true).unwrap(), true, false)
            .unwrap()
            .unwrap();
        plan.confirm().unwrap();
        let written = fs::read_to_string(root.join("pair.xmp")).unwrap();
        let doc = xml(&written).unwrap();
        assert_eq!(values(&doc, N), vec!["4"]);
        assert_eq!(values(&doc, KEYWORDS), vec!["FastBridge"]);
        assert!(
            fs::read_dir(&root).unwrap().any(|e| e
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "bak"))
        );
        let mut conflict_row = row.clone();
        conflict_row.mark.stars = 3;
        let conflict = preview(&conflict_row, write_packet(&raw, true).unwrap(), true, false)
            .unwrap().unwrap();
        let external = EMPTY.replace("</rdf:RDF>", "<!-- external change --></rdf:RDF>");
        let result = conflict.confirm_with_hook(|| fs::write(root.join("pair.xmp"), &external).unwrap());
        assert!(result.unwrap_err().contains("changed"));
        assert_eq!(fs::read_to_string(root.join("pair.xmp")).unwrap(), external);
        fs::write(suffix(&raw, ".xmp"), EMPTY).unwrap();
        assert!(write_packet(&raw, true).is_err());
        fs::remove_file(suffix(&raw, ".xmp")).unwrap();
        fs::write(root.join("pair.cr2"), b"raw").unwrap();
        assert!(write_packet(&raw, true).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn real_fixture_sidecar_round_trip() {
        let Some(fixtures) = std::env::var_os("FASTBRIDGE_XMP_FIXTURES") else {
            return;
        };
        let fixtures = PathBuf::from(fixtures);
        let keep = std::env::var_os("FASTBRIDGE_XMP_KEEP").is_some_and(|v| v == "1");
        let parent = if keep {
            fixtures.parent().unwrap().to_path_buf()
        } else {
            std::env::temp_dir()
        };
        let root = parent.join(format!(
            "fb-xmp-fixtures-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        for entry in fs::read_dir(&fixtures).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_file() {
                fs::copy(entry.path(), root.join(entry.file_name())).unwrap();
            }
        }
        for name in [
            "F01.CR2",
            "F02.NEF",
            "F03.ORF",
            "F04.DNG",
            "F05.ARW",
            "Antenna.NEF",
            "Portrait.NEF",
        ] {
            let photo = root.join(name);
            let row = Row {
                identity: safe_id(&photo).unwrap(),
                path: photo.clone(),
                local: Default::default(),
                effective: Default::default(),
                mark: Mark {
                    mask: 11,
                    stars: 4,
                    keywords: vec!["FastBridge".into()],
                    ..Default::default()
                },
            };
            let mut recipe = crate::develop::Recipe::default();
            recipe.exposure = 0.75;
            let mut plan = preview_recipe(
                &row,
                write_packet(&photo, true).unwrap(),
                true,
                Some(recipe),
                false,
            )
            .unwrap()
            .unwrap();
            // Synthetic test recipe is not saved to the real catalog.
            plan.recipe = None;
            plan.confirm().unwrap();
            let written = read(&plan.before.path).unwrap().unwrap();
            let doc = xml(&written).unwrap();
            assert_eq!(values(&doc, N), vec!["4"]);
            assert_eq!(values(&doc, KEYWORDS), vec!["FastBridge"]);
            assert!(written.contains("0.75"));
        }
        if keep {
            println!("Fixture output: {}", root.display());
        } else {
            fs::remove_dir_all(root).unwrap();
        }
    }
    #[test]
    fn custom_and_foreign_labels_survive_sidecar_round_trips() {
        let root = std::env::temp_dir().join(format!(
            "fastbridge-label-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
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
        mark.set_stars(4);
        mark.inherit(&external);
        let mut local: Fields = Default::default();
        local[0] = Some("A title".into());
        let mut row = Row {
            identity: safe_id(&photo).unwrap(),
            path: photo.clone(),
            local,
            effective: Default::default(),
            mark,
        };
        preview(&row, packet(&photo).unwrap(), false, false)
            .unwrap()
            .unwrap()
            .confirm()
            .unwrap();
        assert_eq!(
            crate::xmp::parse(&fs::read_to_string(&side).unwrap())
                .unwrap()
                .label,
            "Foreign & label"
        );
        // An explicitly authored custom label is written and read as its exact name.
        row.mark.label = "Client's pick & review".into();
        row.mark.mask |= 4;
        preview(&row, packet(&photo).unwrap(), true, false)
            .unwrap()
            .unwrap()
            .confirm()
            .unwrap();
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
