use crate::{
    catalog::{Mark, Rows, key},
    decode, egui,
};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::mpsc,
};
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const CRS: &str = "http://ns.adobe.com/camera-raw-settings/1.0/";
pub(crate) fn supported_rdf(n: roxmltree::Node<'_, '_>) -> bool {
    n.has_tag_name((RDF, "RDF"))
        && n.parent().is_some_and(|p| {
            p.is_root()
                || (p.has_tag_name(("adobe:ns:meta/", "xmpmeta"))
                    && p.parent().is_some_and(|root| root.is_root()))
        })
}
pub(crate) fn photo_description(n: roxmltree::Node<'_, '_>) -> bool {
    n.has_tag_name((RDF, "Description")) && n.parent().is_some_and(supported_rdf)
}
// Do not combine properties from distinct RDF resources in one photo packet.
pub(crate) fn unambiguous_subject(doc: &roxmltree::Document<'_>) -> bool {
    // Separate RDF containers are separate graphs even when both use rdf:about="".
    // Never combine their properties or modify both as though they were one photo.
    if doc.descendants().filter(|n| supported_rdf(*n)).count() > 1 { return false; }
    if doc.descendants().any(|n| n.attribute(("http://www.w3.org/XML/1998/namespace", "base")).is_some()) { return false; }
    let mut subject: Option<&str> = None;
    let mut count = 0;
    let mut missing_about = false;
    for n in doc.descendants().filter(|n| photo_description(*n) ||
        (n.has_tag_name((RDF, "Description")) && n.parent().is_some_and(|p| p.is_root()))) {
        if n.attribute((RDF, "nodeID")).is_some() || n.attribute((RDF, "ID")).is_some() {
            return false;
        }
        count += 1;
        missing_about |= n.attribute((RDF, "about")).is_none();
        if count > 1 && missing_about { return false; }
        let current = n.attribute((RDF, "about")).unwrap_or("");
        if subject.is_some_and(|s| s != current) { return false; }
        subject = Some(current);
    }
    true
}
pub(crate) fn writable_subject(doc: &roxmltree::Document<'_>) -> bool {
    if !unambiguous_subject(doc) { return false; }
    // Named resources are writable only when the RDF graph contains no other
    // top-level resource types. Reuse an existing description when adding data.
    let named = doc.descendants().filter(|n| photo_description(*n))
        .any(|n| n.attribute((RDF, "about")).is_some_and(|v| !v.is_empty()));
    !named || doc.descendants().filter(|n| supported_rdf(*n)).all(|rdf|
        rdf.children().filter(|n| n.is_element()).all(photo_description))
}
#[test]
fn rejects_distinct_rdf_subjects_but_accepts_split_photo() {
    let xml = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xmp="http://ns.adobe.com/xap/1.0/"><rdf:Description rdf:about="" xmp:Rating="4"/><rdf:Description rdf:about="" xmp:Label="Blue"/></rdf:RDF>"#;
    let mark = parse(xml).unwrap();
    assert_eq!(mark.stars, 4);
    assert_eq!(mark.label, "Blue");
    assert!(parse(&xml.replace("rdf:about=\"\" xmp:Label", "rdf:about=\"other\" xmp:Label")).is_none());
    assert!(parse(&xml.replace("rdf:about=\"\" xmp:Label", "rdf:nodeID=\"other\" xmp:Label")).is_none());
}
pub(crate) fn lightroom_flag(doc: &roxmltree::Document<'_>) -> Result<Option<i8>, ()> {
    const DM: &str = "http://ns.adobe.com/xmp/1.0/DynamicMedia/";
    let mut descriptions: Vec<_> = doc.descendants().filter(|n| photo_description(*n)).collect();
    if descriptions.is_empty() && doc.root_element().tag_name().namespace() != Some(CRS) { descriptions.push(doc.root_element()); }
    let mut values = Vec::new();
    for n in descriptions {
        values.extend(n.attributes().filter(|a| a.namespace() == Some(DM) && a.name() == "pick").map(|a| a.value()));
        for child in n.children().filter(|c| c.has_tag_name((DM, "pick"))) {
            if child.attributes().len() != 0 || child.children().count() != 1 || !child.first_child().is_some_and(|c| c.is_text()) { return Err(()); }
            values.push(child.text().ok_or(())?);
        }
    }
    match values.as_slice() {
        [] => Ok(None),
        [v] => match v.trim() { "-1" => Ok(Some(-1)), "0" => Ok(Some(0)), "1" => Ok(Some(1)), _ => Err(()) },
        _ => Err(()),
    }
}
pub(crate) fn parse(xml: &str) -> Option<Mark> {
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 50000,
            ..Default::default()
        },
    )
    .ok()?;
    if !unambiguous_subject(&doc) { return None; }
    let mut m = Mark::default();
    // Nested descriptions belong to snapshots, masks or structured metadata.
    // Only the packet's resource descriptions describe the current photograph.
    let mut descriptions: Vec<_> = doc
        .descendants()
        .filter(|n| photo_description(*n))
        .collect();
    // Retain support for legacy compact packets with properties on the root.
    // This fallback still never searches nested structures for photo metadata.
    if descriptions.is_empty() && doc.root_element().tag_name().namespace() != Some(CRS) {
        descriptions.push(doc.root_element());
    }
    let value = |name: &str| {
        descriptions.iter().find_map(|n| {
            n.attribute((XMP, name)).or_else(|| {
                n.children()
                    .find(|c| c.has_tag_name((XMP, name)))
                    .and_then(|c| c.text())
            })
        })
    };
    match value("Rating").and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite() && v.fract() == 0. && (-1. ..=5.).contains(v)).map(|v| v as i8) {
        Some(-1) => m.reject = true,
        Some(v @ 1..=5) => m.stars = v as u8,
        _ => {}
    }
    match lightroom_flag(&doc) {
        Ok(Some(1)) if !m.reject => m.pick = true,
        Ok(Some(-1)) if m.stars > 0 && !m.reject => m.external_flag_conflict = true,
        Ok(Some(-1)) if m.stars == 0 => m.reject = true,
        Err(()) => m.external_flag_conflict = true,
        _ => {}
    }
    if let Some(label) = value("Label") {
        m.label = label.trim().to_owned();
    }
    for s in descriptions.iter().flat_map(|n| n.children()).filter(|n| {
        n.has_tag_name((DC, "subject"))
            || n.has_tag_name(("http://ns.adobe.com/lightroom/1.0/", "hierarchicalSubject"))
    }) {
        if m.keywords.len() >= 1024 {
            break;
        }
        for item in s
            .descendants()
            .filter(|n| n.has_tag_name((RDF, "li")))
            .filter_map(|n| n.text())
        {
            let kw = item.split_whitespace().collect::<Vec<_>>().join(" ");
            if !kw.is_empty() && !m.keywords.contains(&kw) {
                m.keywords.push(kw);
            }
            if m.keywords.len() >= 1024 {
                break;
            }
        }
    }
    Some(m)
}
fn read(path: &Path) -> Option<Mark> {
    let mut data = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(2_097_153)
        .read_to_string(&mut data)
        .ok()?;
    if data.len() > 2_097_152 {
        return None;
    }
    parse(data.trim_matches(['\0', '\u{feff}']))
}
// Read metadata segments without decoding pixels or reading complete camera files.
pub(crate) fn embedded(p: &Path) -> Option<Mark> {
    let xml = embedded_packet(p)?;
    parse(
        std::str::from_utf8(&xml)
            .ok()?
            .trim_matches(['\0', '\u{feff}']),
    )
}
pub(crate) fn embedded_packet(p: &Path) -> Option<Vec<u8>> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::io::BufReader::with_capacity(4096, std::fs::File::open(p).ok()?);
    let mut head = [0; 8];
    f.read_exact(&mut head).ok()?;
    let xml = if head.starts_with(&[255, 216]) {
        f.seek(SeekFrom::Start(2)).ok()?;
        let mut found = None;
        for _ in 0..128 {
            let mut marker = [0; 4];
            f.read_exact(&mut marker).ok()?;
            if marker[0] != 255 || matches!(marker[1], 0xda | 0xd9) {
                break;
            }
            let n = u16::from_be_bytes([marker[2], marker[3]]).checked_sub(2)?;
            if marker[1] == 0xe1 {
                let mut data = vec![0; n as usize];
                f.read_exact(&mut data).ok()?;
                if let Some(packet) = data.strip_prefix(b"http://ns.adobe.com/xap/1.0/\0") {
                    found = Some(packet.to_vec());
                    break;
                }
            } else {
                f.seek_relative(i64::from(n)).ok()?;
            }
        }
        found?
    } else if matches!(&head[..2], b"II" | b"MM") {
        let le = head[0] == b'I';
        let u16at = |v: &[u8]| {
            if le {
                u16::from_le_bytes([v[0], v[1]])
            } else {
                u16::from_be_bytes([v[0], v[1]])
            }
        };
        let u32at = |v: &[u8]| {
            let b = [v[0], v[1], v[2], v[3]];
            if le {
                u32::from_le_bytes(b)
            } else {
                u32::from_be_bytes(b)
            }
        };
        let offset = u32at(&head[4..]);
        if offset != 8 {
            f.seek(SeekFrom::Start(offset.into())).ok()?;
        }
        let mut n = [0; 2];
        f.read_exact(&mut n).ok()?;
        let mut packet = None;
        for _ in 0..u16at(&n).min(2048) {
            let mut entry = [0; 12];
            f.read_exact(&mut entry).ok()?;
            if u16at(&entry) != 700 {
                continue;
            }
            let size = u32at(&entry[4..]) as usize;
            if !(5..=2_097_152).contains(&size) {
                return None;
            }
            f.seek(SeekFrom::Start(u32at(&entry[8..]).into())).ok()?;
            let mut data = vec![0; size];
            f.read_exact(&mut data).ok()?;
            packet = Some(data);
            break;
        }
        packet?
    } else if head.starts_with(b"\x89PNG") || head.starts_with(b"RIFF") {
        use image::ImageDecoder;
        f.rewind().ok()?;
        let mut reader = image::ImageReader::new(f).with_guessed_format().ok()?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(16 << 20);
        reader.limits(limits);
        reader.into_decoder().ok()?.xmp_metadata().ok()??
    } else {
        return None;
    };
    if xml.len() > 2_097_152 {
        return None;
    }
    Some(xml)
}

pub struct Job {
    pub rx: mpsc::Receiver<Report>,
    cancel: crate::speed::Cancel,
}
impl Drop for Job {
    fn drop(&mut self) {
        crate::speed::stop(&self.cancel);
    }
}
#[derive(Default)]
pub struct Report {
    pub done: bool,
    pub hits: usize,
    pub ms: u128,
    pub rows: Rows,
    pub skipped: usize,
    pub read: usize,
}
pub fn start(
    ctx: egui::Context,
    files: &[PathBuf],
    sidecars: &[PathBuf],
    index: Option<PathBuf>,
    stamps: crate::index::Stamps,
    force: bool,
) -> Job {
    start_inner(ctx, files, sidecars, index, stamps, force, false)
}
pub fn start_sources(ctx: egui::Context, files: &[PathBuf], index: Option<PathBuf>) -> Job {
    start_inner(ctx, files, &[], index, Default::default(), false, true)
}
#[derive(Clone, Debug, Eq)]
pub(crate) struct PathKey(PathBuf);
impl PartialEq for PathKey { fn eq(&self, other: &Self) -> bool { self.cmp(other).is_eq() } }
impl PartialOrd for PathKey { fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(other)) } }
impl Ord for PathKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        #[cfg(windows)] {
            use std::os::windows::ffi::OsStrExt;
            #[link(name = "kernel32")]
            unsafe extern "system" { fn CompareStringOrdinal(a: *const u16, alen: i32, b: *const u16, blen: i32, ignore_case: i32) -> i32; }
            let a: Vec<_> = self.0.as_os_str().encode_wide().collect();
            let b: Vec<_> = other.0.as_os_str().encode_wide().collect();
            return match unsafe { CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1) } {
                1 => std::cmp::Ordering::Less, 2 => std::cmp::Ordering::Equal, 3 => std::cmp::Ordering::Greater,
                _ => a.cmp(&b),
            };
        }
        #[cfg(not(windows))] { self.0.cmp(&other.0) }
    }
}
pub(crate) fn matching_path(path: &Path) -> PathKey { PathKey(path.to_owned()) }
fn start_inner(
    ctx: egui::Context,
    files: &[PathBuf],
    sidecars: &[PathBuf],
    index: Option<PathBuf>,
    stamps: crate::index::Stamps,
    force: bool,
    discover: bool,
) -> Job {
    let cancel = crate::speed::Cancel::default();
    let token = cancel.clone();
    let (tx, rx) = mpsc::channel();
    let paths = files.to_vec();
    let mut sides = sidecars.to_vec();
    std::thread::spawn(move || {
        crate::speed::background_io();
        let started = std::time::Instant::now();
        let mut cache = crate::index::Index::new(index, stamps);
        cache.force = force;
        if discover {
            let mut found = std::collections::BTreeSet::new();
            for path in &paths {
                if crate::speed::cancelled(&token) {
                    return;
                }
                let mut explicit = path.as_os_str().to_os_string();
                explicit.push(".xmp");
                for side in [path.with_extension("xmp"), PathBuf::from(explicit)] {
                    if found.insert(matching_path(&side)) && side.is_file() {
                        sides.push(side);
                    }
                }
            }
        }
        let exact_paths: std::collections::BTreeMap<_, _> = paths.iter().map(|p| (matching_path(p), p)).collect();
        let mut inventory = Vec::new();
        let mut dirs = std::collections::BTreeSet::new();
        let mut failed_dirs = std::collections::BTreeSet::new();
        for path in &paths {
            if sides.is_empty() { break; }
            if let Some(dir) = path.parent() && dirs.insert(matching_path(dir)) {
                match std::fs::read_dir(dir) {
                    Ok(entries) => for entry in entries {
                        if crate::speed::cancelled(&token) { return; }
                        match entry { Ok(e) => { let p = e.path(); if decode::supported(&p) { inventory.push(p); } }, Err(_) => { failed_dirs.insert(matching_path(dir)); } }
                    },
                    Err(_) => { failed_dirs.insert(matching_path(dir)); }
                }
            }
        }
        let mut stems: std::collections::BTreeMap<PathKey, Vec<&PathBuf>> = Default::default();
        for p in &inventory {
            stems.entry(matching_path(&p.with_extension(""))).or_default().push(p);
        }
        let inventory_paths: std::collections::BTreeSet<_> = inventory.iter().map(|p| matching_path(p)).collect();
        let mut unique_sides = std::collections::BTreeSet::new();
        sides.retain(|p| unique_sides.insert(matching_path(p)));
        let mut report = Report::default();
        let mut matched = std::collections::HashSet::new();
        let mut last = std::time::Instant::now();
        let flush = |r: &mut Report| {
            let out = Report {
                rows: std::mem::take(&mut r.rows),
                read: r.read,
                skipped: r.skipped,
                done: false,
                hits: 0,
                ms: 0,
            };
            let _ = tx.send(out);
            ctx.request_repaint();
        };
        // An explicit filename.ext.xmp wins over the shared base name.
        for explicit in [false, true] {
            for s in &sides {
                if crate::speed::cancelled(&token) {
                    return;
                }
                let base = s.with_extension("");
                let exact = exact_paths.get(&matching_path(&base)).copied();
                if exact.is_some() != explicit {
                    continue;
                }
                let target = exact.or_else(|| {
                    if base.parent().is_none_or(|p| failed_dirs.contains(&matching_path(p))) { return None; }
                    if inventory_paths.contains(&matching_path(&base)) { return None; }
                    let v = stems.get(&matching_path(&base))?;
                    if v.len() == 1 {
                        return v.first().copied();
                    }
                    let mut raw = v.iter().copied().filter(|p| decode::raw(p));
                    let first = raw.next()?;
                    raw.next().is_none().then_some(first)
                });
                let target = target.and_then(|p| exact_paths.get(&matching_path(p)).copied());
                if let Some(path) = target
                    && let Some(mark) = cache.get(s, read)
                {
                    report.read += 1;
                    matched.insert(path);
                    report.rows.insert(key(path).to_vec(), mark);
                } else {
                    report.skipped += 1;
                }
                if last.elapsed().as_millis() > 250 {
                    flush(&mut report);
                    last = std::time::Instant::now();
                }
            }
        }
        drop(stems);
        if !sides.is_empty() {
            flush(&mut report);
        }
        for p in &paths {
            if crate::speed::cancelled(&token) {
                return;
            }
            if matched.contains(p) {
                continue;
            }
            if let Some(m) = cache.get(p, embedded) {
                report.read += 1;
                if m != Mark::default() {
                    report.rows.insert(key(p).to_vec(), m);
                }
            }
            if last.elapsed().as_millis() > 400 && !report.rows.is_empty() {
                flush(&mut report);
                last = std::time::Instant::now();
            }
        }
        report.done = true;
        report.hits = cache.hits;
        drop(cache);
        report.ms = started.elapsed().as_millis();
        let _ = tx.send(report);
        ctx.request_repaint();
    });
    Job { rx, cancel }
}
#[test]
fn lightroom_flag_import_and_conflicts() {
    let packet = |rating: &str, flag: &str| format!(r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:r="http://ns.adobe.com/xap/1.0/" xmlns:d="http://ns.adobe.com/xmp/1.0/DynamicMedia/"><rdf:Description {rating} d:pick="{flag}"/></rdf:RDF>"#);
    let picked = parse(&packet("r:Rating='3'", "1")).unwrap();
    assert_eq!((picked.stars, picked.pick, picked.reject), (3, true, false));
    let rejected = parse(&packet("", "-1")).unwrap();
    assert!(rejected.reject);
    let conflict = parse(&packet("r:Rating='3'", "-1")).unwrap();
    assert_eq!((conflict.stars, conflict.reject, conflict.external_flag_conflict), (3, false, true));
    let precedence = parse(&packet("r:Rating='-1'", "1")).unwrap();
    assert!(precedence.reject && !precedence.pick);
    let duplicate = packet("r:Rating='3'", "-1").replace("/></rdf:RDF>", "><d:pick>1</d:pick></rdf:Description></rdf:RDF>");
    let ambiguous = parse(&duplicate).unwrap();
    assert!(ambiguous.external_flag_conflict && !ambiguous.pick && !ambiguous.reject);
    let structured = packet("", "1").replace("d:pick=\"1\"/>", " ><d:pick rdf:resource='urn:test'>1</d:pick></rdf:Description>");
    let ambiguous = parse(&structured).unwrap();
    assert!(ambiguous.external_flag_conflict && !ambiguous.pick && !ambiguous.reject);
}
#[test]
#[cfg(windows)]
fn ordinal_path_keys_preserve_unicode_distinctions() {
    assert_eq!(matching_path(Path::new("ÉCOLE.NEF")), matching_path(Path::new("école.nef")));
    assert_ne!(matching_path(Path::new("İ.NEF")), matching_path(Path::new("i\u{307}.nef")));
}
#[test]
#[cfg(windows)]
fn mixed_case_shared_sidecar_goes_only_to_raw() {
    let dir = std::env::temp_dir().join(format!("fastbridge-browse-case-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&dir).unwrap();
    let raw = dir.join("A.NEF");
    let jpg = dir.join("a.JPG");
    let side = dir.join("a.xmp");
    std::fs::write(&raw, b"raw").unwrap();
    std::fs::write(&jpg, b"jpeg").unwrap();
    std::fs::write(&side, r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xmp="http://ns.adobe.com/xap/1.0/"><rdf:Description xmp:Rating="4"/></rdf:RDF>"#).unwrap();
    for discover in [false, true] {
        let sides = if discover { vec![] } else { vec![side.clone()] };
        let job = start_inner(egui::Context::default(), &[raw.clone(), jpg.clone()], &sides, None, Default::default(), false, discover);
        let mut rows = Rows::default();
        loop {
            let report = job.rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
            rows.extend(report.rows);
            if report.done { break; }
        }
        assert_eq!(rows.get(key(&raw)).unwrap().stars, 4);
        assert!(!rows.contains_key(key(&jpg)));
    }
    let job = start_sources(egui::Context::default(), &[jpg.clone()], None);
    loop {
        let report = job.rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert!(!report.rows.contains_key(key(&jpg)));
        if report.done { break; }
    }
    std::fs::write(dir.join("a.CR3"), b"raw").unwrap();
    let job = start_sources(egui::Context::default(), &[raw.clone()], None);
    loop {
        let report = job.rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        assert!(!report.rows.contains_key(key(&raw)));
        if report.done { break; }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn standard_rdf() {
    let xml = r##"<r:RDF xmlns:r="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:a="http://ns.adobe.com/xap/1.0/" xmlns:d="http://purl.org/dc/elements/1.1/"><r:Description a:Rating="4"><a:Label>Blue</a:Label><d:subject><r:Bag><r:li>Road &amp; Sky</r:li></r:Bag></d:subject></r:Description></r:RDF>"##;
    let m = parse(xml).unwrap();
    assert_eq!(m.stars, 4);
    assert_eq!(m.label, "Blue");
    assert_eq!(m.keywords, ["Road & Sky"]);
    assert!(
        parse(&xml.replace("Rating=\"4\"", "Rating=\"-1\""))
            .unwrap()
            .reject
    );
    assert!(parse("bad").is_none());
}
#[test]
fn anonymous_descriptions_are_not_combined() {
    let xml = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xmp="http://ns.adobe.com/xap/1.0/"><rdf:Description xmp:Rating="4"/><rdf:Description rdf:about="" xmp:Label="Blue"/></rdf:RDF>"#;
    let doc = roxmltree::Document::parse(xml).unwrap();
    assert!(!unambiguous_subject(&doc));
    assert!(!writable_subject(&doc));
    assert!(parse(xml).is_none());
    let single = xml.replace(r#"<rdf:Description rdf:about="" xmp:Label="Blue"/>"#, "");
    assert_eq!(parse(&single).unwrap().stars, 4);
}
#[test]
fn separate_rdf_graphs_are_not_combined_or_writable() {
    let xml = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xmp="http://ns.adobe.com/xap/1.0/"><rdf:RDF><rdf:Description rdf:about="" xmp:Rating="4"/></rdf:RDF><rdf:RDF><rdf:Description rdf:about="" xmp:Label="Blue"/></rdf:RDF></x:xmpmeta>"#;
    let doc = roxmltree::Document::parse(xml).unwrap();
    assert!(!unambiguous_subject(&doc));
    assert!(!writable_subject(&doc));
    assert!(parse(xml).is_none());
}
#[test]
fn nested_snapshot_metadata_does_not_override_photo() {
    let xml = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/">
      <rdf:Description>
        <crs:Snapshots><rdf:Seq><rdf:li><rdf:Description xmp:Rating="1" xmp:Label="Red"><dc:subject><rdf:Bag><rdf:li>Old snapshot</rdf:li></rdf:Bag></dc:subject></rdf:Description></rdf:li></rdf:Seq></crs:Snapshots>
        <xmp:Rating>5</xmp:Rating><xmp:Label>Blue</xmp:Label>
        <dc:subject><rdf:Bag><rdf:li>Current photo</rdf:li></rdf:Bag></dc:subject>
      </rdf:Description>
    </rdf:RDF>"#;
    let m = parse(xml).unwrap();
    assert_eq!(m.stars, 5);
    assert_eq!(m.label, "Blue");
    assert_eq!(m.keywords, ["Current photo"]);
    let nested_only = xml
        .replace("<xmp:Rating>5</xmp:Rating><xmp:Label>Blue</xmp:Label>", "")
        .replace(
            "<dc:subject><rdf:Bag><rdf:li>Current photo</rdf:li></rdf:Bag></dc:subject>",
            "",
        );
    assert_eq!(parse(&nested_only).unwrap(), Mark::default());
}
#[test]
fn separate_resource_descriptions_and_hierarchical_keywords() {
    let xml = r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:lr="http://ns.adobe.com/lightroom/1.0/">
      <rdf:Description rdf:about="" xmp:Rating="4.0"/>
      <rdf:Description rdf:about="" xmp:Label="Green"><dc:subject><rdf:Bag><rdf:li>Birds</rdf:li></rdf:Bag></dc:subject><lr:hierarchicalSubject><rdf:Bag><rdf:li>Animals|Birds</rdf:li></rdf:Bag></lr:hierarchicalSubject></rdf:Description>
    </rdf:RDF>"#;
    let m = parse(xml).unwrap();
    assert_eq!(m.stars, 4);
    assert_eq!(m.label, "Green");
    assert_eq!(m.keywords, ["Birds", "Animals|Birds"]);
}
#[test]
fn keyword_limit_applies_across_all_subject_properties() {
    let items = (0..1024)
        .map(|i| format!("<rdf:li>word{i}</rdf:li>"))
        .collect::<String>();
    let xml = format!(
        r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:dc="http://purl.org/dc/elements/1.1/"><rdf:Description><dc:subject><rdf:Bag>{items}</rdf:Bag></dc:subject><dc:subject><rdf:Bag><rdf:li>extra</rdf:li></rdf:Bag></dc:subject></rdf:Description></rdf:RDF>"#
    );
    let m = parse(&xml).unwrap();
    assert_eq!(m.keywords.len(), 1024);
    assert!(!m.keywords.iter().any(|k| k == "extra"));
}
#[test]
fn compact_root_metadata_stays_supported_without_nested_leaks() {
    let xml = r#"<m xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmp:Rating="2" xmp:Label="Blue"><snapshot><rdf:Description xmp:Rating="5" xmp:Label="Red"/></snapshot></m>"#;
    let m = parse(xml).unwrap();
    assert_eq!(m.stars, 2);
    assert_eq!(m.label, "Blue");
    assert_eq!(
        parse(&xml.replace(" xmp:Rating=\"2\" xmp:Label=\"Blue\"", "")).unwrap(),
        Mark::default()
    );
}
#[test]
fn opt_in_sidecar_index_benchmark() {
    let Some(example) = std::env::var_os("FASTBRIDGE_XMP_BENCH") else {
        return;
    };
    let bytes = std::fs::read(example).expect("read FASTBRIDGE_XMP_BENCH sidecar");
    let text = std::str::from_utf8(&bytes).expect("example must be UTF-8 XMP");
    let expected = parse(text.trim_matches(['\0', '\u{feff}'])).expect("example must be valid XMP");
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Temp(std::env::temp_dir().join(format!(
        "fastbridge-xmp-bench-{}-{unique}",
        std::process::id()
    )));
    std::fs::create_dir(&dir.0).unwrap();
    let mut files = Vec::new();
    let mut sides = Vec::new();
    let mut stamps = crate::index::Stamps::new();
    for i in 0..500 {
        let raw = dir.0.join(format!("photo-{i:04}.nef"));
        let side = raw.with_extension("xmp");
        std::fs::write(&raw, []).unwrap();
        std::fs::write(&side, &bytes).unwrap();
        stamps.insert(
            side.clone(),
            crate::index::stamp(std::fs::metadata(&side).unwrap()).unwrap(),
        );
        files.push(raw);
        sides.push(side);
    }
    let index = dir.0.join("index.sqlite");
    for (name, expected_hits) in [("cold", 0), ("warm", 500)] {
        let now = std::time::Instant::now();
        let job = start(
            egui::Context::default(),
            &files,
            &sides,
            Some(index.clone()),
            stamps.clone(),
            false,
        );
        let mut rows = Rows::new();
        let report = loop {
            let mut r = job
                .rx
                .recv_timeout(std::time::Duration::from_secs(120))
                .expect("XMP job timed out");
            rows.extend(std::mem::take(&mut r.rows));
            if r.done {
                break r;
            }
        };
        assert_eq!(report.read, 500);
        assert_eq!(report.hits, expected_hits);
        assert_eq!(rows.len(), 500);
        assert!(rows.values().all(|mark| mark == &expected));
        println!(
            "XMP {name}: {} ms wall, {} ms job, {} reads, {} index hits",
            now.elapsed().as_millis(),
            report.ms,
            report.read,
            report.hits
        );
    }
}
