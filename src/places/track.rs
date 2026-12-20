use super::*;
type Fix = (i64, Point);
#[derive(Default)]
pub(super) struct Track(Vec<Vec<Fix>>);

pub(super) fn epoch(stamp: &str, fallback: i32) -> Option<i64> {
    let s = metadata::time::shift(stamp, 0).ok()?;
    let num = |a: usize, b: usize| s[a..b].parse::<i64>().ok();
    let y = num(0, 4)?;
    let m = num(5, 7)?;
    let d = num(8, 10)?;
    let leaps = |y: i64| y / 4 - y / 100 + y / 400;
    let days = (y - 1970) * 365 + leaps(y - 1) - leaps(1969)
        + [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334][m as usize - 1]
        + i64::from(m > 2 && leaps(y) > leaps(y - 1))
        + d
        - 1;
    let zone = s[19..].trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match zone {
        "Z" => 0,
        "" => i64::from(fallback),
        _ => {
            (zone[1..3].parse::<i64>().ok()? * 60 + zone[4..].parse::<i64>().ok()?)
                * if zone.starts_with('-') { -1 } else { 1 }
        }
    };
    Some(days * 86400 + (num(11, 13)? * 60 + num(14, 16)? - offset) * 60 + num(17, 19)?)
}
impl Track {
    pub fn parse(text: &str) -> Result<Self> {
        let doc = roxmltree::Document::parse_with_options(
            text,
            roxmltree::ParsingOptions {
                nodes_limit: 600000,
                ..Default::default()
            },
        )
        .map_err(err)?;
        let mut segments = vec![];
        for segment in doc
            .descendants()
            .filter(|n| n.tag_name().name() == "trkseg")
        {
            let mut rows = vec![];
            for point in segment
                .children()
                .filter(|n| n.tag_name().name() == "trkpt")
            {
                let Some(stamp) = point
                    .children()
                    .find(|n| n.tag_name().name() == "time")
                    .and_then(|n| n.text())
                else {
                    continue;
                };
                let Some(at) = epoch(stamp.trim(), 0) else {
                    continue;
                };
                let Some(pos) = point
                    .attribute("lat")
                    .zip(point.attribute("lon"))
                    .and_then(|(a, b)| parse(a, b))
                else {
                    continue;
                };
                rows.push((at, pos));
            }
            if !rows.is_empty() {
                rows.sort_by_key(|r| r.0);
                segments.push(rows);
            }
        }
        if segments.is_empty() {
            return Err("No timed GPX track points".into());
        }
        Ok(Self(segments))
    }
    pub fn count(&self) -> usize {
        self.0.iter().map(Vec::len).sum()
    }
    pub fn interpolate(&self, t: i64, gap: i64) -> Option<Point> {
        for rows in &self.0 {
            match rows.binary_search_by_key(&t, |p| p.0) {
                Ok(i) => return Some(rows[i].1),
                Err(i) if i > 0 && i < rows.len() => {
                    let (a, (lat, lon)) = rows[i - 1];
                    let (b, (y, x)) = rows[i];
                    if b - a > gap {
                        continue;
                    }
                    let f = (t - a) as f64 / (b - a) as f64;
                    let delta = (x - lon + 180.).rem_euclid(360.) - 180.;
                    return Some((
                        lat + f * (y - lat),
                        (lon + f * delta + 180.).rem_euclid(360.) - 180.,
                    ));
                }
                _ => {}
            }
        }
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn track_gap_and_midnight() {
        assert_eq!(epoch("1970-01-01T01:00:00+01:00", 0), Some(0));
        assert_eq!(
            epoch("2024-02-29T23:15:00Z", 0),
            epoch("2024:03:01 00:15:00", 60)
        );
        let tr=Track::parse(r#"<gpx><trk><trkseg><trkpt lat="3" lon="179"><time>1970-01-01T00:00:00Z</time></trkpt><trkpt lat="5" lon="-179"><time>1970-01-01T00:01:00Z</time></trkpt></trkseg></trk></gpx>"#).unwrap();
        assert_eq!(tr.interpolate(30, 60), Some((4., -180.)));
        assert_eq!(tr.interpolate(30, 10), None);
        assert_eq!(tr.interpolate(61, 60), None);
    }
}
