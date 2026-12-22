use super::*;

fn month_length(y: i32, m: i32) -> i32 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
pub(crate) fn shift(stamp: &str, seconds: i32) -> Result<String> {
    let bad = "Expected YYYY-MM-DDTHH:MM:SS with an optional fraction and UTC offset";
    if stamp.len() < 19
        || !stamp.is_ascii()
        || !matches!(&stamp[4..5], "-" | ":")
        || stamp[4..5] != stamp[7..8]
        || !matches!(&stamp[10..11], "T" | " ")
        || &stamp[13..14] != ":"
        || &stamp[16..17] != ":"
    {
        return Err(bad.into());
    }
    let number = |s: &str| -> Result<i32> {
        if !s.bytes().all(|c| c.is_ascii_digit()) {
            return Err(bad.into());
        }
        s.parse().map_err(err)
    };
    let (mut y, mut m, mut d) = (
        number(&stamp[..4])?,
        number(&stamp[5..7])?,
        number(&stamp[8..10])?,
    );
    let (h, min, sec) = (
        number(&stamp[11..13])?,
        number(&stamp[14..16])?,
        number(&stamp[17..19])?,
    );
    if y < 1
        || !(1..=12).contains(&m)
        || !(1..=month_length(y, m)).contains(&d)
        || h > 23
        || min > 59
        || sec > 59
    {
        return Err("Invalid capture date or time".into());
    }
    let mut suffix = &stamp[19..];
    if let Some(frac) = suffix.strip_prefix('.') {
        let n = frac.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 {
            return Err(bad.into());
        }
        suffix = &frac[n..];
    }
    if !matches!(suffix, "" | "Z") {
        if suffix.len() != 6 || !matches!(&suffix[..1], "+" | "-") || &suffix[3..4] != ":" {
            return Err(bad.into());
        }
        let (hours, minutes) = (number(&suffix[1..3])?, number(&suffix[4..])?);
        if hours > 14 || minutes >= 60 || hours * 60 + minutes > 840 {
            return Err("Invalid UTC offset".into());
        }
    }
    let time = (h * 3600 + min * 60 + sec)
        .checked_add(seconds)
        .ok_or("Shift is too large")?;
    d += time.div_euclid(86400);
    while d < 1 {
        m -= 1;
        if m == 0 {
            m = 12;
            y -= 1;
        }
        d += month_length(y, m);
    }
    while d > month_length(y, m) {
        d -= month_length(y, m);
        m += 1;
        if m > 12 {
            m = 1;
            y += 1;
        }
    }
    if !(1..=9999).contains(&y) {
        return Err("Year outside supported range".into());
    }
    let t = time.rem_euclid(86400);
    Ok(format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}{}",
        t / 3600,
        t / 60 % 60,
        t % 60,
        &stamp[19..]
    ))
}
pub(super) fn embedded(path: &Path) -> Option<String> {
    capture(path).map(|(stamp, _)| stamp)
}
pub(crate) fn capture(path: &Path) -> Option<(String, String)> {
    let info = crate::quick_exif::read(
        &mut std::io::BufReader::new(fs::File::open(path).ok()?),
        crate::quick_exif::Fields::Capture,
    )?;
    let text = |tag| match &info.get_field(tag, exif::In::PRIMARY)?.value {
        exif::Value::Ascii(parts) => {
            Some(String::from_utf8_lossy(parts.first()?).trim().to_owned())
        }
        _ => None,
    };
    let mut value = text(exif::Tag::DateTimeOriginal)?;
    if let Some(fraction) = text(exif::Tag::SubSecTimeOriginal)
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
    {
        value.push('.');
        value.push_str(&fraction);
    }
    if let Some(offset) = text(exif::Tag::OffsetTimeOriginal) {
        value.push_str(&offset);
    }
    let camera = format!(
        "{}|{}|{}",
        text(exif::Tag::Make).unwrap_or_default(),
        text(exif::Tag::Model).unwrap_or_default(),
        text(exif::Tag::BodySerialNumber).unwrap_or_default()
    );
    Some((shift(&value, 0).ok()?, camera))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shift_and_reverse() {
        let old = "2024-03-01T00:01:00.123+01:00";
        let adjusted = shift(old, -120).unwrap();
        assert_eq!(adjusted, "2024-02-29T23:59:00.123+01:00");
        assert_eq!(shift(&adjusted, 120).unwrap(), old);
        assert_eq!(
            shift("1999:12:31 23:59:59", 1).unwrap(),
            "2000-01-01T00:00:00"
        );
        assert!(shift("2025-02-29T10:20:30", 0).is_err());
        assert!(shift("2025-01-01T10:20:30+14:30", 0).is_err());
    }
}
