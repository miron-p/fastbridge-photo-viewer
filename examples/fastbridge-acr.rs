//! Read-only, bounded inspection of observed ACR containers and optional XMP.
//! Usage: cargo run --offline --example fastbridge-acr -- file.acr [file.xmp]
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
};

const MAX_ACR: u64 = 32 * 1024 * 1024;
const MAX_XMP: u64 = 4 * 1024 * 1024;
const MAX_RESOURCES: usize = 4096;

fn bounded(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("Not a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err(format!("File exceeds {max} bytes"));
    }
    Ok(bytes)
}
fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes(b.try_into().unwrap())
}
fn u64le(b: &[u8]) -> u64 {
    u64::from_le_bytes(b.try_into().unwrap())
}
fn tiff_fields(t: &[u8]) -> Result<String, String> {
    if t.len() < 8 {
        return Err("Truncated TIFF".into());
    }
    let little = &t[..4] == b"II\x2a\0";
    if !little && &t[..4] != b"MM\0\x2a" {
        return Err("Invalid TIFF signature".into());
    }
    let read = |offset: usize, n: usize| -> Result<u32, String> {
        let b = t
            .get(offset..offset.checked_add(n).ok_or("TIFF offset overflow")?)
            .ok_or("Truncated TIFF field")?;
        Ok(match (n, little) {
            (2, true) => u16::from_le_bytes([b[0], b[1]]) as u32,
            (2, false) => u16::from_be_bytes([b[0], b[1]]) as u32,
            (4, true) => u32::from_le_bytes(b.try_into().unwrap()),
            (4, false) => u32::from_be_bytes(b.try_into().unwrap()),
            _ => return Err("Unsupported TIFF value".into()),
        })
    };
    let ifd = read(4, 4)? as usize;
    let count = read(ifd, 2)? as usize;
    if count > 1024 {
        return Err("TIFF entry count exceeds limit".into());
    }
    let table = ifd
        .checked_add(2)
        .and_then(|v| v.checked_add(count.checked_mul(12)?))
        .and_then(|v| v.checked_add(4))
        .ok_or("TIFF table overflow")?;
    if table > t.len() {
        return Err("Truncated TIFF IFD".into());
    }
    let mut fields = Vec::new();
    for i in 0..count {
        let e = ifd + 2 + i * 12;
        let tag = read(e, 2)?;
        let label = match tag {
            256 => "width",
            257 => "height",
            258 => "bits",
            259 => "compression",
            262 => "photometric",
            277 => "samples",
            322 => "tile width",
            323 => "tile height",
            324 => "tile offsets",
            325 => "tile byte counts",
            _ => continue,
        };
        let typ = read(e + 2, 2)?;
        let size = match typ {
            3 => 2usize,
            4 => 4,
            _ => return Err(format!("Unsupported TIFF type {typ} for {label}")),
        };
        let n = read(e + 4, 4)? as usize;
        if n > 4096 {
            return Err("TIFF value count exceeds limit".into());
        }
        let bytes = n.checked_mul(size).ok_or("TIFF count overflow")?;
        let start = if bytes <= 4 {
            e + 8
        } else {
            read(e + 8, 4)? as usize
        };
        if start.checked_add(bytes).ok_or("TIFF offset overflow")? > t.len() {
            return Err(format!("Truncated TIFF {label}"));
        }
        let mut values = Vec::new();
        for j in 0..n.min(32) {
            values.push(read(start + j * size, size)?);
        }
        fields.push(format!(
            "{label}={values:?}{}",
            if n > 32 { " (truncated)" } else { "" }
        ));
    }
    Ok(fields.join(", "))
}
fn inspect(data: &[u8]) -> Result<String, String> {
    if data.len() < 20 || &data[..4] != b"ACR\0" {
        return Err("Missing ACR header".into());
    }
    let version = u32le(&data[4..8]);
    if version != 1 {
        return Err(format!("Unsupported observed format version {version}"));
    }
    let count = u32le(&data[12..16]) as usize;
    if count > MAX_RESOURCES {
        return Err("Resource count exceeds limit".into());
    }
    let end = 20usize
        .checked_add(count.checked_mul(32).ok_or("Table overflow")?)
        .ok_or("Table overflow")?;
    if end > data.len() {
        return Err("Truncated resource table".into());
    }
    let format = String::from_utf8_lossy(&data[8..12]);
    let mut out = format!(
        "ACR version {version}; format bytes {:?}; resources {count}; header reserved {:02x?}\n",
        format,
        &data[16..20]
    );
    let mut ranges = Vec::new();
    for i in 0..count {
        let entry = &data[20 + i * 32..20 + (i + 1) * 32];
        let len = u64le(&entry[16..24]);
        let offset = u64le(&entry[24..32]);
        let stop = offset.checked_add(len).ok_or("Resource range overflow")?;
        if offset < end as u64 || stop > data.len() as u64 {
            return Err(format!("Resource {i} outside file or overlaps table"));
        }
        ranges.push((offset, stop));
    }
    ranges.sort_unstable();
    if ranges.windows(2).any(|w| w[0].1 > w[1].0) {
        return Err("Overlapping resources".into());
    }
    for i in 0..count {
        let entry = &data[20 + i * 32..20 + (i + 1) * 32];
        let len = u64le(&entry[16..24]);
        let offset = u64le(&entry[24..32]);
        let stop = offset.checked_add(len).ok_or("Resource range overflow")?;
        if offset < end as u64 || stop > data.len() as u64 {
            return Err(format!("Resource {i} outside file or overlaps table"));
        }
        let resource = &data[offset as usize..stop as usize];
        let id = entry[..16]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<String>();
        let tiff = resource
            .windows(4)
            .position(|w| w == b"II\x2a\0" || w == b"MM\0\x2a");
        let jxl = resource
            .windows(12)
            .position(|w| w == b"\0\0\0\x0cJXL \r\n\x87\n");
        out.push_str(&format!("resource {i}: id {id}, offset {offset}, length {len}; TIFF signature offset within resource: {tiff:?}"));
        out.push_str(&format!("; first bytes {:02X?} (uninterpreted)", &resource[..resource.len().min(16)]));
        if let Some(pos) = jxl {
            out.push_str(&format!(
                "; JXL container signature at file offset {} (signature only)",
                offset + pos as u64
            ));
        }
        out.push('\n');
        if let Some(pos) = tiff {
            out.push_str(&format!("  TIFF IFD: {}\n", tiff_fields(&resource[pos..])?));
        }
    }
    Ok(out)
}
fn refs(data: &[u8], acr: &[u8]) -> Result<String, String> {
    inspect(acr)?;
    let xml = std::str::from_utf8(data).map_err(|e| e.to_string())?;
    let doc = roxmltree::Document::parse(xml).map_err(|e| e.to_string())?;
    let ids: Vec<_> = (0..u32le(&acr[12..16]) as usize)
        .map(|i| {
            acr[20 + i * 32..36 + i * 32]
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<String>()
        })
        .collect();
    let crs = "http://ns.adobe.com/camera-raw-settings/1.0/";
    let mut references = Vec::new();
    let mut result = String::from("XMP identifiers/digests:\n");
    for node in doc.descendants().filter(|n| n.is_element()) {
        for a in node.attributes() {
            let n = a.name().to_ascii_lowercase();
            if a.namespace() == Some(crs) && ["pm_patch", "maskdigest", "maskbrushtable"].contains(&n.as_str()) {
                references.push((a.name().to_owned(), a.value().to_owned(), node));
            } else if n == "uuid" || n == "masksyncid" || n.contains("digest") {
                result.push_str(&format!("  {} = {}\n", a.name(), a.value()));
            }
        }
        if node.tag_name().namespace() == Some(crs) && ["pm_patch", "MaskDigest", "MaskBrushTable"].contains(&node.tag_name().name()) {
            if node.children().any(|c| c.is_element()) { return Err(format!("Structured {} cannot be associated as an identifier", node.tag_name().name())); }
            references.push((node.tag_name().name().to_owned(), node.text().unwrap_or("").trim().to_owned(), node));
        }
    }
    for (name, value, node) in &references {
        if value.len() != 32 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            result.push_str(&format!("  crs:{name} = {value:?}: invalid 32-digit hexadecimal identifier; no association\n"));
            continue;
        }
        let matches: Vec<_> = ids.iter().enumerate().filter(|(_, id)| id.eq_ignore_ascii_case(value)).map(|(i, _)| i).collect();
        let occurrences = references.iter().filter(|(_, v, _)| v.eq_ignore_ascii_case(value)).count();
        let what = node.ancestors().find_map(|n| n.attribute((crs, "What"))).unwrap_or("unspecified");
        if matches.len() > 1 || occurrences > 1 {
            result.push_str(&format!("  crs:{name} = {value}: ambiguous ({} XMP references, resource indices {:?}); no association\n", occurrences, matches));
        } else {
            result.push_str(&format!("  crs:{name} = {value}: matching resource indices {:?}; XMP What={what}\n", matches));
        }
    }
    Ok(result)
}
// Accept only a single classic TIFF IFD with bounded, non-overlapping data.
// Unknown tags/types are rejected because their offset semantics are not known.
fn validate_extract_tiff(t: &[u8]) -> Result<(), String> {
    tiff_fields(t)?;
    let le = &t[..2] == b"II";
    let read = |o: usize, n: usize| -> Result<u32, String> {
        let b = t
            .get(o..o.checked_add(n).ok_or("overflow")?)
            .ok_or("truncated TIFF")?;
        Ok(match (n, le) {
            (2, true) => u16::from_le_bytes([b[0], b[1]]) as u32,
            (2, false) => u16::from_be_bytes([b[0], b[1]]) as u32,
            (4, true) => u32::from_le_bytes(b.try_into().unwrap()),
            (4, false) => u32::from_be_bytes(b.try_into().unwrap()),
            _ => return Err("unsupported TIFF type".into()),
        })
    };
    let ifd = read(4, 4)? as usize;
    let n = read(ifd, 2)? as usize;
    if n > 1024 || ifd < 8 {
        return Err("invalid TIFF IFD".into());
    }
    let end = ifd.checked_add(2 + n * 12 + 4).ok_or("overflow")?;
    if end > t.len() || read(end - 4, 4)? != 0 {
        return Err("unsupported or truncated TIFF IFD chain".into());
    }
    let mut occupied = vec![(0usize, 8usize), (ifd, end)];
    let mut offsets = None;
    let mut lengths = None;
    let mut tags = std::collections::HashSet::new();
    let mut layout = None;
    for i in 0..n {
        let e = ifd + 2 + i * 12;
        let tag = read(e, 2)?;
        let typ = read(e + 2, 2)?;
        let count = read(e + 4, 4)? as usize;
        if !tags.insert(tag) {
            return Err("duplicate TIFF tag".into());
        }
        if ![
            254, 256, 257, 258, 259, 262, 273, 277, 278, 279, 284, 322, 323, 324, 325,
        ]
        .contains(&tag)
        {
            return Err(format!("unsupported TIFF tag {tag}"));
        }
        let size = match typ {
            3 => 2usize,
            4 => 4,
            _ => return Err("unsupported TIFF field type".into()),
        };
        if count == 0 || count > 4096 {
            return Err("invalid TIFF field count".into());
        }
        let bytes = count.checked_mul(size).ok_or("overflow")?;
        let start = if bytes <= 4 {
            e + 8
        } else {
            read(e + 8, 4)? as usize
        };
        let stop = start.checked_add(bytes).ok_or("overflow")?;
        if stop > t.len() {
            return Err("TIFF value outside resource".into());
        }
        if bytes > 4 {
            occupied.push((start, stop));
        }
        if [273, 279, 324, 325].contains(&tag) {
            let kind = if tag == 273 || tag == 279 { 0 } else { 1 };
            if layout.is_some_and(|x| x != kind) {
                return Err("mixed TIFF strips and tiles".into());
            }
            layout = Some(kind);
            let mut values = Vec::new();
            for j in 0..count {
                values.push(read(start + j * size, size)? as usize);
            }
            if tag == 273 || tag == 324 {
                offsets = Some(values)
            } else {
                lengths = Some(values)
            }
        }
    }
    let (a, b) = (
        offsets.ok_or("missing TIFF data offsets")?,
        lengths.ok_or("missing TIFF data lengths")?,
    );
    if a.len() != b.len() {
        return Err("TIFF data count mismatch".into());
    }
    for (offset, len) in a.into_iter().zip(b) {
        let end = offset.checked_add(len).ok_or("overflow")?;
        if len == 0 || end > t.len() {
            return Err("TIFF data outside resource".into());
        }
        occupied.push((offset, end));
    }
    occupied.sort_unstable();
    if occupied.windows(2).any(|w| w[0].1 > w[1].0) {
        return Err("overlapping TIFF ranges".into());
    }
    Ok(())
}
fn extract(acr: &[u8], folder: &Path) -> Result<Vec<String>, String> {
    inspect(acr)?;
    let mut prepared = Vec::new();
    for i in 0..u32le(&acr[12..16]) as usize {
        let e = &acr[20 + i * 32..52 + i * 32];
        let len = u64le(&e[16..24]) as usize;
        let offset = u64le(&e[24..32]) as usize;
        let r = &acr[offset..offset + len];
        if r.len() < 20 || !(&r[16..20] == b"II\x2a\0" || &r[16..20] == b"MM\0\x2a") {
            return Err(format!(
                "Resource {i} has no supported TIFF at observed offset 16"
            ));
        }
        let t = &r[16..];
        validate_extract_tiff(t)?;
        let id = e[..16]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<String>();
        prepared.push((i, id, t));
    }
    let mut result = Vec::new();
    for (i, id, t) in prepared {
        let path = folder.join(format!("resource-{i}-{id}.tif"));
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| format!("{}: {e}; earlier outputs may remain", path.display()))?;
        f.write_all(t)
            .and_then(|_| f.flush())
            .map_err(|e| format!("{}: {e}; partial output may remain", path.display()))?;
        result.push(format!(
            "{}: {} bytes, resource ID {id}",
            path.display(),
            t.len()
        ));
    }
    Ok(result)
}
fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.is_empty() {
        return Err(
            "Usage: fastbridge-acr file.acr [file.xmp] [--extract-tiff output-folder]".into(),
        );
    }
    let mut at = 1;
    let xmp = if at < args.len() && args[at] != "--extract-tiff" {
        let v = Some(&args[at]);
        at += 1;
        v
    } else {
        None
    };
    let folder = if at < args.len() && args[at] == "--extract-tiff" && at + 2 == args.len() {
        Some(&args[at + 1])
    } else if at == args.len() {
        None
    } else {
        return Err(
            "Usage: fastbridge-acr file.acr [file.xmp] [--extract-tiff output-folder]".into(),
        );
    };
    let acr = bounded(Path::new(&args[0]), MAX_ACR)?;
    print!("{}", inspect(&acr)?);
    if let Some(xmp) = xmp {
        print!("{}", refs(&bounded(Path::new(xmp), MAX_XMP)?, &acr)?);
    }
    if let Some(folder) = folder {
        let canonical = fs::canonicalize(Path::new(folder)).map_err(|e| e.to_string())?;
        let parent = fs::canonicalize(Path::new(&args[0]).parent().unwrap_or(Path::new(".")))
            .map_err(|e| e.to_string())?;
        if canonical == parent {
            return Err("Output folder must differ from the input folder".into());
        }
        for line in extract(&acr, &canonical)? {
            println!("{line}");
        }
    }
    Ok(())
}
fn main() -> io::Result<()> {
    run().map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifier_associations_require_unambiguous_valid_ids() {
        let mut acr = vec![0; 84];
        acr[..4].copy_from_slice(b"ACR\0");
        acr[4] = 1;
        acr[12] = 2;
        acr[20..36].fill(0xAB);
        acr[52..68].fill(0xCD);
        acr[44..52].copy_from_slice(&84u64.to_le_bytes());
        acr[76..84].copy_from_slice(&84u64.to_le_bytes());
        let packet = |body: &str| format!("<r xmlns:c='http://ns.adobe.com/camera-raw-settings/1.0/'>{body}</r>");
        let id = "AB".repeat(16);
        let xml = packet(&format!("<m c:What='Mask/Paint' c:MaskDigest='{id}'/>"));
        let report = refs(xml.as_bytes(), &acr).unwrap();
        assert!(report.contains("matching resource indices [0]; XMP What=Mask/Paint"));
        let xml = packet(&format!("<m c:MaskDigest='{id}' c:MaskBrushTable='{id}'/>"));
        assert!(refs(xml.as_bytes(), &acr).unwrap().contains("ambiguous"));
        acr[52..68].fill(0xAB);
        assert!(refs(packet(&format!("<m c:MaskDigest='{id}'/>")).as_bytes(), &acr).unwrap().contains("ambiguous"));
        assert!(refs(packet("<m c:MaskDigest='xyz'/>").as_bytes(), &acr).unwrap().contains("invalid 32-digit"));
    }
    #[test]
    fn rejects_truncated_and_invalid_ranges() {
        assert!(inspect(b"ACR\0").is_err());
        let mut b = vec![0; 52];
        b[..4].copy_from_slice(b"ACR\0");
        b[4] = 1;
        b[12] = 1;
        b[36..44].copy_from_slice(&u64::MAX.to_le_bytes());
        b[44..52].copy_from_slice(&52u64.to_le_bytes());
        assert!(inspect(&b).is_err());
        b[36..44].copy_from_slice(&1u64.to_le_bytes());
        b[44..52].copy_from_slice(&0u64.to_le_bytes());
        assert!(inspect(&b).is_err());
        assert!(refs(b"<broken", &b).is_err());
        let mut overlap = vec![0; 100];
        overlap[..4].copy_from_slice(b"ACR\0");
        overlap[4] = 1;
        overlap[12] = 2;
        overlap[36..44].copy_from_slice(&10u64.to_le_bytes());
        overlap[44..52].copy_from_slice(&84u64.to_le_bytes());
        overlap[68..76].copy_from_slice(&10u64.to_le_bytes());
        overlap[76..84].copy_from_slice(&89u64.to_le_bytes());
        assert!(inspect(&overlap).unwrap_err().contains("Overlapping"));
        assert!(tiff_fields(b"II\x2a\0\xff\xff\xff\xff").is_err());
    }
    #[test]
    fn extraction_is_bounded_and_never_overwrites() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../references/MaskLab");
        if !dir.exists() {
            return;
        }
        let scratch = std::env::temp_dir().join(format!(
            "fb-acr-extract-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&scratch).unwrap();
        for name in ["Portrait.acr", "Study.acr"] {
            let folder = scratch.join(name);
            fs::create_dir(&folder).unwrap();
            let acr = bounded(&dir.join(name), MAX_ACR).unwrap();
            let files = extract(&acr, &folder).unwrap();
            assert!(!files.is_empty());
            for entry in fs::read_dir(&folder).unwrap() {
                let bytes = fs::read(entry.unwrap().path()).unwrap();
                validate_extract_tiff(&bytes).unwrap();
            }
            assert!(extract(&acr, &folder).is_err());
            let mut bad = acr.clone();
            let off = u64le(&bad[44..52]) as usize;
            bad[off + 16 + 4..off + 16 + 8].copy_from_slice(&u32::MAX.to_le_bytes());
            assert!(extract(&bad, &folder).is_err());
        }
        let portrait = refs(&bounded(&dir.join("Portrait.xmp"), MAX_XMP).unwrap(), &bounded(&dir.join("Portrait.acr"), MAX_ACR).unwrap()).unwrap();
        assert!(portrait.contains("matching resource indices [0]"));
        assert!(portrait.contains("matching resource indices [1]"));
        fs::remove_dir_all(scratch).unwrap();
    }
    #[test]
    fn real_reference_fixtures() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../references/MaskLab");
        if !dir.exists() {
            eprintln!("Optional local reference fixtures unavailable");
            return;
        }
        for name in ["Portrait.acr", "Study.acr"] {
            let report = inspect(&bounded(&dir.join(name), MAX_ACR).unwrap()).unwrap();
            assert!(
                report.contains("TIFF signature offset within resource: Some("),
                "{name}: {report}"
            );
        }
        assert!(
            refs(
                &bounded(&dir.join("Portrait.xmp"), MAX_XMP).unwrap(),
                &bounded(&dir.join("Portrait.acr"), MAX_ACR).unwrap()
            )
            .unwrap()
            .contains("MaskSyncID")
        );
        let study = dir.join("../XmpLab-Results/Study-embedded.xmp");
        if study.exists() {
            assert!(
                refs(
                    &bounded(&study, MAX_XMP).unwrap(),
                    &bounded(&dir.join("Study.acr"), MAX_ACR).unwrap()
                )
                .unwrap()
                .contains("matching resource indices [0]")
            );
        }
    }
}
