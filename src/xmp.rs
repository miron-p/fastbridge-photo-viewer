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
    let cancel = crate::speed::Cancel::default();
    let token = cancel.clone();
    let (tx, rx) = mpsc::channel();
    let paths = files.to_vec();
    let sides = sidecars.to_vec();
    std::thread::spawn(move || {
        crate::speed::background_io();
        let started = std::time::Instant::now();
        let mut cache = crate::index::Index::new(index, stamps);
        cache.force = force;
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
                let exact = paths.binary_search(&base).ok();
                if exact.is_some() != explicit {
                    continue;
                }
                let target = exact.map(|i| &paths[i]).or_else(|| {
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
