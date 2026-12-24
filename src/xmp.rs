use crate::{
    catalog::{Mark, Rows, key},
    decode, egui,
};
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    sync::mpsc,
};
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub(crate) fn parse(xml: &str) -> Option<Mark> {
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 50000,
            ..Default::default()
        },
    )
    .ok()?;
    let mut m = Mark::default();
    let value = |name: &str| {
        doc.descendants().find_map(|n| {
            n.attribute((XMP, name))
                .or_else(|| n.has_tag_name((XMP, name)).then(|| n.text()).flatten())
        })
    };
    match value("Rating").and_then(|v| v.trim().trim_end_matches(".0").parse::<i8>().ok()) {
        Some(-1) => m.reject = true,
        Some(v @ 1..=5) => m.stars = v as u8,
        _ => {}
    }
    if let Some(label) = value("Label") {
        m.label = label.trim().to_owned();
    }
    for s in doc.descendants().filter(|n| {
        n.has_tag_name((DC, "subject"))
            || n.has_tag_name(("http://ns.adobe.com/lightroom/1.0/", "hierarchicalSubject"))
    }) {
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
            let mut found = std::collections::HashSet::new();
            for path in &paths {
                if crate::speed::cancelled(&token) {
                    return;
                }
                let mut explicit = path.as_os_str().to_os_string();
                explicit.push(".xmp");
                for side in [path.with_extension("xmp"), PathBuf::from(explicit)] {
                    if found.insert(side.clone()) && side.is_file() {
                        sides.push(side);
                    }
                }
            }
        }
        let exact_paths: std::collections::HashSet<_> = paths.iter().collect();
        let mut stems: HashMap<PathBuf, Vec<&PathBuf>> = HashMap::new();
        for p in &paths {
            stems.entry(p.with_extension("")).or_default().push(p);
        }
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
                let exact = exact_paths.get(&base).copied();
                if exact.is_some() != explicit {
                    continue;
                }
                let target = exact.or_else(|| {
                    let v = stems.get(&base)?;
                    if v.len() == 1 {
                        return v.first().copied();
                    }
                    let mut raw = v.iter().copied().filter(|p| decode::raw(p));
                    let first = raw.next()?;
                    raw.next().is_none().then_some(first)
                });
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
fn opt_in_sidecar_index_benchmark() {
    let Some(example) = std::env::var_os("FASTBRIDGE_XMP_BENCH") else { return };
    let bytes = std::fs::read(example).expect("read FASTBRIDGE_XMP_BENCH sidecar");
    let text = std::str::from_utf8(&bytes).expect("example must be UTF-8 XMP");
    let expected = parse(text.trim_matches(['\0', '\u{feff}'])).expect("example must be valid XMP");
    struct Temp(PathBuf);
    impl Drop for Temp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = Temp(std::env::temp_dir().join(format!("fastbridge-xmp-bench-{}-{unique}", std::process::id())));
    std::fs::create_dir(&dir.0).unwrap();
    let mut files = Vec::new();
    let mut sides = Vec::new();
    let mut stamps = crate::index::Stamps::new();
    for i in 0..500 {
        let raw = dir.0.join(format!("photo-{i:04}.nef"));
        let side = raw.with_extension("xmp");
        std::fs::write(&raw, []).unwrap();
        std::fs::write(&side, &bytes).unwrap();
        stamps.insert(side.clone(), crate::index::stamp(std::fs::metadata(&side).unwrap()).unwrap());
        files.push(raw);
        sides.push(side);
    }
    let index = dir.0.join("index.sqlite");
    for (name, expected_hits) in [("cold", 0), ("warm", 500)] {
        let now = std::time::Instant::now();
        let job = start(egui::Context::default(), &files, &sides, Some(index.clone()), stamps.clone(), false);
        let mut rows = Rows::new();
        let report = loop {
            let mut r = job.rx.recv_timeout(std::time::Duration::from_secs(120)).expect("XMP job timed out");
            rows.extend(std::mem::take(&mut r.rows));
            if r.done { break r; }
        };
        assert_eq!(report.read, 500);
        assert_eq!(report.hits, expected_hits);
        assert_eq!(rows.len(), 500);
        assert!(rows.values().all(|mark| mark == &expected));
        println!("XMP {name}: {} ms wall, {} ms job, {} reads, {} index hits", now.elapsed().as_millis(), report.ms, report.read, report.hits);
    }
}
