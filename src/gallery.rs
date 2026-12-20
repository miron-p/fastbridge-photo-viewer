//! Offline gallery exporter. Public HTML receives sequential IDs only. The
//! private key to the originals stays in the photographer's local database.
mod archive;
mod ui;
use crate::{colour, desk, develop, index, output, speed};
use image::{DynamicImage, ImageEncoder};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::Arc,
};
pub use ui::Dialog;
type Result<T> = std::result::Result<T, String>;
pub type Picks = Arc<HashMap<PathBuf, String>>;
fn err(e: impl ToString) -> String {
    e.to_string()
}

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Mode {
    Portfolio,
    #[default]
    Proof,
    Delivery,
}
#[derive(Clone, Default)]
struct Settings {
    previous: Arc<HashMap<PathBuf, Cached>>,
    mode: Mode,
    title: String,
    artist: String,
    email: String,
    layout: usize,
    dark: bool,
    limit: usize,
    mark: String,
    full: bool,
    zip: bool,
    individual: bool,
    part: u64,
    logo: Option<PathBuf>,
}
#[derive(Serialize, Deserialize)]
struct Source {
    path: PathBuf,
    stamp: (u64, i64),
    recipe: u64,
}
#[derive(Default, Serialize, Deserialize)]
struct Manifest {
    revision: u32,
    limit: usize,
    files: BTreeMap<String, Source>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    project: String,
    revision: u32,
    picks: BTreeMap<String, String>,
}
fn parse(s: &str) -> Result<Reply> {
    if s.len() > 8 * 1024 * 1024 {
        return Err("Selection too large".into());
    }
    let r: Reply = serde_json::from_str(s).map_err(err)?;
    if r.project.len() != 32
        || !r.project.bytes().all(|b| b.is_ascii_hexdigit())
        || r.picks.is_empty()
        || r.picks.len() > 5000
        || r.picks
            .iter()
            .any(|(i, n)| i.len() != 5 || n.chars().count() > 500)
    {
        return Err("Invalid or empty client list".into());
    }
    Ok(r)
}
fn resolve(reply: Reply, m: &Manifest) -> Result<Vec<(String, PathBuf, String)>> {
    if reply.revision != m.revision
        || m.files.is_empty()
        || (m.limit > 0 && reply.picks.len() > m.limit)
    {
        return Err("Unknown project, revision or too many choices".into());
    }
    reply
        .picks
        .into_iter()
        .map(|(id, note)| {
            let s = m.files.get(&id).ok_or("Unknown photo ID")?;
            Ok((id, s.path.clone(), note))
        })
        .collect()
}
fn recipe_hash(r: &develop::Recipe) -> Result<u64> {
    let mut h = DefaultHasher::new();
    serde_json::to_vec(r).map_err(err)?.hash(&mut h);
    Ok(h.finish())
}
fn stamp(p: &Path) -> Result<(u64, i64)> {
    index::stamp(fs::metadata(p).map_err(err)?).ok_or_else(|| "No timestamp".into())
}
fn returned(text: &str, token: &speed::Cancel) -> Result<(Picks, Vec<String>)> {
    let r = parse(text)?;
    let m: Manifest = desk::get(&desk::db()?, &format!("gallery/{}", r.project))?;
    let mut picks = HashMap::new();
    let mut report = vec![];
    for (id, p, note) in resolve(r, &m)? {
        if speed::cancelled(token) {
            return Err("Cancelled".into());
        }
        let file = &m.files[&id];
        let status = if stamp(&p).ok() != Some(file.stamp) {
            "Missing or changed source • excluded"
        } else {
            let changed = recipe_hash(&develop::saved_recipe(&p)?)? != file.recipe;
            picks.insert(p.clone(), format!("{id}  {note}"));
            if changed {
                "Edits changed since proof"
            } else {
                "Matched"
            }
        };
        report.push(format!("{id}  {} • {status}\n{note}", p.display()));
    }
    Ok((Arc::new(picks), report))
}
fn page(data: serde_json::Value) -> String {
    include_str!("gallery/page.html").replacen(
        "GALLERY_DATA",
        &data.to_string().replace('<', "\\u003c"),
        1,
    )
}
fn jpeg(img: &DynamicImage, q: u8) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, q);
    enc.set_icc_profile(colour::Space::Srgb.bytes()?)
        .map_err(err)?;
    enc.encode_image(&img.to_rgb8()).map_err(err)?;
    Ok(bytes)
}
fn fit(img: &DynamicImage, edge: u32) -> std::borrow::Cow<'_, DynamicImage> {
    if img.width().max(img.height()) > edge {
        std::borrow::Cow::Owned(img.thumbnail(edge, edge))
    } else {
        std::borrow::Cow::Borrowed(img)
    }
}
// Only retain paths and validation metadata while the dialog is open.
// Re-encode if earlier public files were changed, moved or removed.
struct Cached {
    key: ((u64, i64), u64, Mode, String),
    paths: [PathBuf; 2],
    hashes: [u64; 2],
}
struct Built {
    message: String,
    previous: Arc<HashMap<PathBuf, Cached>>,
}
fn fingerprint(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}
impl Cached {
    fn read(&self) -> Option<(Vec<u8>, Vec<u8>)> {
        let part = |i: usize| {
            let p = &self.paths[i];
            let m = p.symlink_metadata().ok()?;
            if !m.is_file() || m.len() > 12 * 1024 * 1024 {
                return None;
            }
            let bytes = fs::read(p).ok()?;
            (fingerprint(&bytes) == self.hashes[i]).then_some(bytes)
        };
        Some((part(0)?, part(1)?))
    }
}
fn build(
    s: &Settings,
    paths: &[PathBuf],
    root: &Path,
    token: &speed::Cancel,
    progress: impl Fn(usize),
) -> Result<Built> {
    build_with(
        s,
        paths,
        root,
        token,
        progress,
        &desk::db()?,
        develop::saved_recipe,
    )
}
fn build_with(
    s: &Settings,
    paths: &[PathBuf],
    root: &Path,
    token: &speed::Cancel,
    progress: impl Fn(usize),
    db: &rusqlite::Connection,
    saved: impl Fn(&Path) -> Result<develop::Recipe>,
) -> Result<Built> {
    if paths.is_empty() || paths.len() > 5000 {
        return Err("Choose 1–5000 photographs".into());
    }
    let delivery = s.mode == Mode::Delivery;
    let proof = s.mode == Mode::Proof;
    if delivery && !s.zip && !s.individual {
        return Err("Enable a download option".into());
    }

    let project: String = db
        .query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))
        .map_err(err)?;
    // Always use a new directory. A failed build never replaces a live site.
    let dir = root.join(format!(
        "{}-{}",
        if delivery {
            "Delivery"
        } else if proof {
            "Proofs"
        } else {
            "Portfolio"
        },
        &project[..10]
    ));
    fs::create_dir(&dir).map_err(err)?;
    let mut written = 0u64;
    let mut write = |name: &str, data: &[u8]| -> Result<()> {
        use std::io::Write;
        fs::File::create_new(dir.join(name))
            .and_then(|mut f| f.write_all(data))
            .map_err(err)?;
        written += data.len() as u64;
        Ok(())
    };
    if let Some(path) = &s.logo {
        let mut reader = image::ImageReader::open(path).map_err(err)?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        reader.limits(limits);
        let logo = reader.decode().map_err(err)?.thumbnail(400, 140);
        let mut png = std::io::Cursor::new(Vec::new());
        logo.write_to(&mut png, image::ImageFormat::Png)
            .map_err(err)?;
        write("brand.png", png.get_ref())?;
    }
    let mut m = Manifest {
        revision: 1,
        limit: s.limit,
        ..Default::default()
    };
    let mut next = HashMap::new();
    let mut reused = 0;
    let mut photos = vec![];
    let mut parts = archive::Parts::default();
    let check = || {
        if speed::cancelled(token) {
            Err("Cancelled. Discard the incomplete output folder.".to_string())
        } else {
            Ok(())
        }
    };
    for (i, p) in paths.iter().enumerate() {
        check()?;
        let id = format!("P{:04}", i + 1);
        let stamp0 = stamp(p)?;
        let recipe = saved(p)?;
        let hash = recipe_hash(&recipe)?;
        let thumb = format!("{id}-small.jpg");
        let preview = format!("{id}-view.jpg");
        let full = format!("{id}.jpg");
        if proof {
            m.files.insert(
                id.clone(),
                Source {
                    path: p.clone(),
                    stamp: stamp0,
                    recipe: hash,
                },
            );
        }
        let key = (
            stamp0,
            hash,
            s.mode,
            if proof { s.mark.clone() } else { String::new() },
        );
        let (small, view) = if let Some(files) = s
            .previous
            .get(p)
            .filter(|old| !delivery && old.key == key)
            .and_then(|old| old.read())
        {
            reused += 1;
            files
        } else {
            let edge = if delivery && s.full {
                u32::MAX
            } else if delivery {
                2400
            } else {
                1600
            };
            let mut pixels = develop::edited_pixels(p, recipe, edge, token)
                .map_err(|e| format!("{} • {e}", p.display()))?;
            if stamp(p)? != stamp0 {
                return Err("Source changed during export".into());
            }
            if proof {
                let w = pixels.width();
                let h = pixels.height();
                let mark = output::gallery_mark(&s.mark, (w / 3).max(1), (h / 10).max(1))?;
                let x = (w.saturating_sub(mark.width())) / 2;
                let y = (h.saturating_sub(mark.height())) / 2;
                let band =
                    image::RgbaImage::from_pixel(w, mark.height(), image::Rgba([0, 0, 0, 85]));
                image::imageops::overlay(&mut pixels, &band, 0, y.into());
                image::imageops::overlay(&mut pixels, &mark, x.into(), y.into());
            }
            let img = DynamicImage::ImageRgba8(pixels);
            if delivery {
                check()?;
                let file = jpeg(&img, 95)?;
                if s.individual {
                    write(&full, &file)?
                }
                if s.zip {
                    parts
                        .add(&dir, &full, &file, s.part.clamp(250, 2000) * 1_000_000)
                        .map_err(err)?;
                }
            }

            (jpeg(&fit(&img, 560), 82)?, jpeg(&fit(&img, 1600), 88)?)
        };
        check()?;
        write(&thumb, &small)?;
        write(&preview, &view)?;
        if !delivery {
            next.insert(
                p.clone(),
                Cached {
                    key,
                    paths: [dir.join(&thumb), dir.join(&preview)],
                    hashes: [fingerprint(&small), fingerprint(&view)],
                },
            );
        }
        photos.push(json!({"id":id,"thumb":thumb,"preview":preview,"full":if delivery&&s.individual{full}else{String::new()}}));
        progress(i + 1);
    }
    parts.finish().map_err(err)?;
    check()?;
    if proof {
        desk::put(db, &format!("gallery/{project}"), &m)?;
    }
    let style = format!(
        "{} {}",
        ["grid", "story", "sheet"][s.layout],
        if s.dark { "dark" } else { "light" }
    );
    let html = page(
        json!({"style":style,"logo":s.logo.is_some(),"title":s.title,"artist":s.artist,"email":s.email,"hero":photos[0]["preview"],"photos":photos,"proof":proof,"project":project,"revision":m.revision,"limit":s.limit,"delivery":delivery,"individual":delivery&&s.individual,"parts":parts.names}),
    );
    write("index.html", html.as_bytes())?;
    for z in &parts.names {
        written += fs::metadata(dir.join(z)).map_err(err)?.len()
    }
    Ok(Built {
        previous: Arc::new(next),
        message: format!(
            "{} photos • {reused} reused • {} ZIP parts • {:.1} MB\nOpen index.html locally for desktop or phone-width preview.\n{}",
            paths.len(),
            parts.names.len(),
            written as f64 / 1e6,
            dir.display()
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_untrusted_paths_limits_and_unknown_ids() {
        let project = "a".repeat(32);
        let r = json!({"project":project,"revision":1,"picks":{"P0001":"note"},"path":"a.jpg"});
        assert!(parse(&r.to_string()).is_err());
        let m = Manifest {
            revision: 1,
            limit: 1,
            files: BTreeMap::from([(
                "P0001".into(),
                Source {
                    path: "file.nef".into(),
                    stamp: (1, 0),
                    recipe: 2,
                },
            )]),
        };
        for bad in [
            json!({"project":project,"revision":2,"picks":{"P0001":""}}),
            json!({"project":project,"revision":1,"picks":{"P0002":""}}),
            json!({"project":project,"revision":1,"picks":{"P0001":"","P0002":""}}),
        ] {
            assert!(resolve(parse(&bad.to_string()).unwrap(), &m).is_err());
        }
    }
    #[test]
    fn gallery_roundtrip() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE browser04(k TEXT PRIMARY KEY, v TEXT)")
            .unwrap();
        let dir = std::env::temp_dir().join(format!(
            "fb-gallery-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("Private Name.png");
        image::RgbImage::from_pixel(120, 80, image::Rgb([90, 120, 190]))
            .save(&path)
            .unwrap();
        for mode in [Mode::Portfolio, Mode::Proof, Mode::Delivery] {
            let s = Settings {
                mode,
                title: "</script><script>bad()".into(),
                artist: "Test".into(),
                mark: "PROOF".into(),
                individual: true,
                zip: true,
                ..Default::default()
            };
            let report = build_with(
                &s,
                std::slice::from_ref(&path),
                &dir,
                &Default::default(),
                |_| {},
                &db,
                |_| Ok(Default::default()),
            )
            .unwrap();
            let folder = PathBuf::from(report.message.lines().last().unwrap());
            let page = fs::read_to_string(folder.join("index.html")).unwrap();
            assert!(!page.contains("Private Name") && !page.contains("<script>bad()"));
            assert!(folder.join("P0001-view.jpg").is_file());
            assert_eq!(folder.join("P0001.jpg").is_file(), mode == Mode::Delivery);
            assert_eq!(
                folder.join("Photos-01.zip").is_file(),
                mode == Mode::Delivery
            );
            if mode == Mode::Portfolio {
                let mut repeat = s.clone();
                repeat.previous = report.previous.clone();
                let run = |options: &Settings| {
                    build_with(
                        options,
                        std::slice::from_ref(&path),
                        &dir,
                        &Default::default(),
                        |_| {},
                        &db,
                        |_| Ok(Default::default()),
                    )
                    .unwrap()
                };
                assert!(run(&repeat).message.contains("1 reused"));
                repeat.mode = Mode::Proof;
                assert!(run(&repeat).message.contains("0 reused"));
                repeat.mode = Mode::Portfolio;
                fs::write(folder.join("P0001-small.jpg"), b"modified").unwrap();
                assert!(run(&repeat).message.contains("0 reused"));
            }
            if mode == Mode::Proof {
                let key: String = db
                    .query_row("SELECT k FROM browser04", [], |row| row.get(0))
                    .unwrap();
                let r=parse(&json!({"project":key.trim_start_matches("gallery/"),"revision":1,"picks":{"P0001":"Brighten"}}).to_string()).unwrap();
                let m = desk::get::<Manifest>(&db, &key).unwrap();
                let found = resolve(r, &m).unwrap();
                assert_eq!(found[0].1, path);
                assert_eq!(found[0].2, "Brighten");
            }
            if mode == Mode::Delivery {
                let data = fs::read(folder.join("Photos-01.zip")).unwrap();
                let jpg = fs::read(folder.join("P0001.jpg")).unwrap();
                assert_eq!(&data[39..39 + jpg.len()], jpg.as_slice());
                assert_eq!(&data[data.len() - 22..][..4], b"PK\x05\x06");
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
#[test]
#[ignore = "explicit public demo, creates files in target only"]
fn sample_gallery() {
    if std::env::var_os("FASTBRIDGE_GALLERY_DEMO").is_none() {
        return;
    }
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE browser04(k TEXT PRIMARY KEY, v TEXT)")
        .unwrap();
    let mut files = crate::decode::files(Path::new("samples")).unwrap();
    assert_eq!(files.len(), 5);
    files.swap(0, 1);
    let s = Settings {
        title: "By the water".into(),
        artist: "FastBridge  /  Sample proofs".into(),
        mark: "PROOF".into(),
        limit: 2,
        ..Default::default()
    };
    let report = build_with(
        &s,
        &files,
        Path::new("target"),
        &Default::default(),
        |_| {},
        &db,
        |_| Ok(Default::default()),
    )
    .unwrap();
    let folder = PathBuf::from(report.message.lines().last().unwrap());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 11);
    eprintln!("{}", report.message);
}
