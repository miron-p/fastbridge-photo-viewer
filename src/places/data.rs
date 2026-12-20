use super::*;
use rusqlite::{Connection, OptionalExtension};
use std::io::{BufRead, Read};

fn coordinate(s: &str) -> Option<f64> {
    let s = s.trim();
    let dir = s.chars().last()?;
    if !matches!(dir, 'N' | 'E' | 'S' | 'W') {
        return s.parse().ok();
    }
    let mut fields = s[..s.len() - 1].split(',');
    let deg: f64 = fields.next()?.trim().parse().ok()?;
    let min: f64 = fields.next().unwrap_or("0").trim().parse().ok()?;
    let sec: f64 = fields.next().unwrap_or("0").trim().parse().ok()?;
    if fields.next().is_some()
        || deg < 0.
        || !(0.0..60.).contains(&min)
        || !(0.0..60.).contains(&sec)
    {
        return None;
    }
    Some((deg + min / 60. + sec / 3600.) * if matches!(dir, 'W' | 'S') { -1. } else { 1. })
}
pub(super) fn xmp((lat, lon): Point) -> [String; 2] {
    let encode = |v: f64, neg: &str, pos: &str| {
        let ticks = (v.abs() * 60_000_000.).round() as u64;
        format!(
            "{},{:.6}{}",
            ticks / 60_000_000,
            (ticks % 60_000_000) as f64 / 1e6,
            if v < 0. { neg } else { pos }
        )
    };
    [encode(lat, "S", "N"), encode(lon, "W", "E")]
}
fn embedded(path: &Path) -> (Option<Point>, Option<String>) {
    use exif::{In, Tag, Value};
    let Some(ex) = std::fs::File::open(path).ok().and_then(|f| {
        exif::Reader::new()
            .read_from_container(&mut std::io::BufReader::new(f))
            .ok()
    }) else {
        return (None, None);
    };
    let text = |tag| match &ex.get_field(tag, In::PRIMARY)?.value {
        Value::Ascii(v) => Some(String::from_utf8_lossy(v.first()?).trim().to_owned()),
        _ => None,
    };
    let component = |tag, sign| {
        let Value::Rational(r) = &ex.get_field(tag, In::PRIMARY)?.value else {
            return None;
        };
        let [a, b, c] = r.as_slice() else { return None };
        coordinate(&format!(
            "{},{},{}{}",
            a.to_f64(),
            b.to_f64(),
            c.to_f64(),
            text(sign)?
        ))
    };
    let point = component(Tag::GPSLatitude, Tag::GPSLatitudeRef)
        .zip(component(Tag::GPSLongitude, Tag::GPSLongitudeRef))
        .filter(valid);
    let stamp = text(Tag::DateTimeOriginal).map(|mut s| {
        s.push_str(&text(Tag::OffsetTimeOriginal).unwrap_or_default());
        s
    });
    (point, stamp)
}
fn db() -> Result<Connection> {
    let c = desk::db()?;
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS places_v2(path BLOB PRIMARY KEY,lat REAL,lon REAL,photo TEXT NOT NULL)",
    )
    .map_err(err)?;
    Ok(c)
}
fn current(db: &Connection, path: &Path, id: metadata::PhotoId) -> Result<Option<Option<Point>>> {
    db.query_row(
        "SELECT lat,lon FROM places_v2 WHERE path=? AND photo=?",
        rusqlite::params![catalog::key(path), format!("{id:?}")],
        |r| Ok(r.get::<_, Option<f64>>(0)?.zip(r.get::<_, Option<f64>>(1)?)),
    )
    .optional()
    .map_err(err)
}
pub(super) fn load(paths: Vec<PathBuf>, read_xmp: bool) -> Result<Loaded> {
    let db = db()?;
    let mut cache = Default::default();
    let mut rows = vec![];
    let mut issues = 0;
    for path in paths {
        let identity = metadata::safe_id(&path)?;
        let initial = current(&db, &path, identity)?;
        let (mut point, mut stamp) = embedded(&path);
        if read_xmp {
            match metadata::migration_sidecar(&path, &mut cache)
                .and_then(|x| x.map(|s| metadata::gps_and_stamp(&s)).transpose())
            {
                Ok(Some([lat, lon, date])) => {
                    if let Some((a, b)) = lat.zip(lon) {
                        point = coordinate(&a).zip(coordinate(&b)).filter(valid).or(point);
                    }
                    stamp = date.or(stamp);
                }
                Ok(None) => {}
                Err(_) => issues += 1,
            }
        }
        stamp = metadata::capture_override(&db, &path)?.or(stamp);
        let point = initial.unwrap_or(point).filter(valid);
        rows.push(Row {
            identity,
            path,
            point,
            old: point,
            initial,
            stamp,
            checked: true,
        });
    }
    Ok(Loaded {
        rows,
        spots: desk::get(&db, "named_places_v1")?,
        issues,
    })
}
pub(super) fn save(rows: &mut [Row]) -> Result<usize> {
    let mut c = db()?;
    let tx = c.transaction().map_err(err)?;
    let mut count = 0;
    for row in rows.iter().filter(|r| r.old != r.point) {
        if metadata::safe_id(&row.path)? != row.identity
            || current(&tx, &row.path, row.identity)? != row.initial
        {
            return Err("Location changed elsewhere. Reopen Places.".into());
        }
        tx.execute(
            "INSERT OR REPLACE INTO places_v2 VALUES(?,?,?,?)",
            rusqlite::params![
                catalog::key(&row.path),
                row.point.map(|p| p.0),
                row.point.map(|p| p.1),
                format!("{:?}", row.identity)
            ],
        )
        .map_err(err)?;
        count += 1;
    }
    tx.commit().map_err(err)?;
    for row in rows.iter_mut().filter(|r| r.old != r.point) {
        row.old = row.point;
        row.initial = Some(row.point);
    }
    Ok(count)
}
pub(super) fn read_track(path: &Path) -> Result<track::Track> {
    let mut text = String::new();
    std::fs::File::open(path)
        .map_err(err)?
        .take(24 * 1024 * 1024 + 1)
        .read_to_string(&mut text)
        .map_err(err)?;
    if text.len() > 24 * 1024 * 1024 {
        return Err("GPX exceeds 24 MiB".into());
    }
    track::Track::parse(&text)
}
pub(super) fn nearest(path: &Path, point: Point) -> Result<String> {
    let reader = std::io::BufReader::new(std::fs::File::open(path).map_err(err)?);
    let mut best = f64::INFINITY;
    let mut name = String::new();
    for line in reader.lines() {
        let line = line.map_err(err)?;
        let cols: Vec<_> = line.split('\t').take(6).collect();
        let (label, lat, lon) = match cols.as_slice() {
            [name, y, x] => (*name, *y, *x),
            [_, name, _, _, y, x] => (*name, *y, *x),
            _ => continue,
        };
        if let Some(p) = parse(lat, lon) {
            let d = distance(point, p);
            if d < best {
                best = d;
                name = label.to_owned()
            }
        }
    }
    if name.is_empty() {
        return Err("Expected GeoNames text or Name, Latitude, Longitude separated by tabs".into());
    }
    Ok(format!("Nearest • {name} • {best:.2} km"))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn location_is_bound_to_the_original_file_identity() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE places_v2(path BLOB PRIMARY KEY,lat REAL,lon REAL,photo TEXT NOT NULL)",
        )
        .unwrap();
        let p = Path::new("card/0001.nef");
        let id = (1, 2, 3, 4);
        db.execute(
            "INSERT INTO places_v2 VALUES(?,?,?,?)",
            rusqlite::params![catalog::key(p), 12., 34., format!("{id:?}")],
        )
        .unwrap();
        assert_eq!(current(&db, p, id).unwrap(), Some(Some((12., 34.))));
        assert_eq!(current(&db, p, (1, 99, 3, 4)).unwrap(), None);
    }
    #[test]
    fn coordinates_roundtrip() {
        let [a, b] = xmp((-27.5, 179.75));
        assert_eq!(coordinate(&a), Some(-27.5));
        assert_eq!(coordinate(&b), Some(179.75));
        assert_eq!(coordinate("27,60S"), None);
    }
}
