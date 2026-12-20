//! Legacy Raspberry Pi JPEG + Broadcom Bayer payloads.
//! Restrict handling to known sensor modes, identified by EXIF and the trailer.
use crate::speed::{Cancel, cancelled};
use std::io::{Read, Seek, SeekFrom};

pub(super) enum Sensor {
    Ov5647(usize),
    Imx477,
}
impl Sensor {
    pub fn trailer(&self) -> u64 {
        match self {
            Self::Ov5647(_) => 0x61b800,
            Self::Imx477 => 18_711_040,
        }
    }
    fn header(prefix: &[u8]) -> Option<Self> {
        if !prefix.starts_with(b"\xff\xd8\xff\xe1") || prefix.get(6..12) != Some(b"Exif\0\0") {
            return None;
        }
        let end = (4 + usize::from(u16::from_be_bytes([prefix[4], prefix[5]]))).min(prefix.len());
        let exif = prefix.get(12..end)?;
        exif.windows(12).position(|w| w == b"RaspberryPi\0")?;
        exif.windows(10).enumerate().find_map(|(i, w)| match w {
            b"RP_ov5647\0" => Some(Self::Ov5647(12 + i + 3)),
            b"RP_imx477\0" => Some(Self::Imx477),
            _ => None,
        })
    }
    pub fn detect(file: &mut (impl Read + Seek), len: u64) -> std::io::Result<Option<Self>> {
        let mut prefix = [0; 1024];
        file.read_exact(&mut prefix)?;
        let mut sensor = Self::header(&prefix);
        if let Some(s) = &sensor {
            let mut magic = [0; 4];
            if len <= s.trailer() {
                sensor = None
            } else {
                file.seek(SeekFrom::Start(len - s.trailer()))?;
                file.read_exact(&mut magic)?;
                if &magic != b"BRCM" {
                    sensor = None
                }
            }
        }
        file.rewind()?;
        Ok(sensor)
    }
    pub fn normalize(self, mut bytes: Vec<u8>, cancel: &Cancel) -> Result<Vec<u8>, String> {
        match self {
            Self::Ov5647(pos) => {
                // Legacy LibRaw checks RP_OV5647 case-sensitively.
                bytes
                    .get_mut(pos..pos + 2)
                    .ok_or("Truncated OV5647 RAW")?
                    .make_ascii_uppercase();
                Ok(bytes)
            }
            Self::Imx477 => {
                let offset = bytes
                    .len()
                    .checked_sub(self.trailer() as usize)
                    .ok_or("Truncated IMX477 file")?;
                let (jpeg, raw) = bytes.split_at(offset);
                let dng = imx477(jpeg, raw, cancel)?;
                drop(bytes);
                let encoded =
                    ticoraw::dng::encode_uncompressed_dng(&dng).map_err(|e| e.to_string())?;
                Ok(encoded)
            }
        }
    }
}

fn unpack(pair: &[u8]) -> [u16; 2] {
    [
        (pair[0] as u16) << 4 | u16::from(pair[2] & 15),
        (pair[1] as u16) << 4 | u16::from(pair[2] >> 4),
    ]
}
fn neutral(header: &[u8], tag: &[u8]) -> Option<(u32, u32)> {
    let start = header.windows(tag.len()).position(|v| v == tag)? + tag.len();
    let value = header[start..]
        .split(|b| !b.is_ascii_digit() && *b != b'.')
        .next()?;
    let gain = std::str::from_utf8(value).ok()?.parse::<f32>().ok()?;
    (0.1..=16.)
        .contains(&gain)
        .then_some((1000, (gain * 1000.).round() as u32))
}

fn imx477(jpeg: &[u8], raw: &[u8], cancel: &Cancel) -> Result<ticoraw::DecodedRaw, String> {
    // Full 4056x3040 RAW12 mode, two pixels per three bytes, padded rows.
    const W: usize = 4056;
    const H: usize = 3040;
    const STRIDE: usize = 6112;
    if raw.len() != 18_711_040
        || &raw[..4] != b"BRCM"
        || raw[208..216] != [216, 15, 224, 11, 2, 0, 2, 0]
        || raw[242..246] != [33, 0, 2, 4]
    {
        return Err("Unsupported IMX477 sensor mode".into());
    }
    let mut pixels = Vec::with_capacity(W * H);
    for row in raw[32768..].chunks_exact(STRIDE).take(H) {
        if cancelled(cancel) {
            return Err("Superseded".into());
        }
        pixels.extend(row[..W * 3 / 2].chunks_exact(3).flat_map(unpack));
    }
    let prefix = &jpeg[..jpeg.len().min(4096)];
    let white = neutral(prefix, b"gain_r=")
        .zip(neutral(prefix, b"gain_b="))
        .map(|(r, b)| [r, (1, 1), b]);
    let orientation = exif::Reader::new()
        .read_from_container(&mut std::io::Cursor::new(jpeg))
        .ok()
        .and_then(|e| {
            e.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?
                .value
                .get_uint(0)
        })
        .filter(|v| (1..=8).contains(v))
        .unwrap_or(1) as u16;
    // IMX477 D65 calibration from the PyDNG entry in LibRaw's camera table.
    let matrix = [5603, -1351, -600, -2872, 11180, 2132, 600, 453, 5821];
    Ok(ticoraw::DecodedRaw {
        make: "RaspberryPi".into(),
        model: "RP_imx477".into(),
        orientation,
        crop: None,
        baseline_exposure: None,
        image: ticoraw::CfaImage {
            width: W,
            height: H,
            pixels,
        },
        color: ticoraw::ColorInfo {
            cfa_pattern: [2, 1, 1, 0],
            black_level: [256; 4],
            white_level: 4095,
            color_matrix: Some(matrix.map(|v| (v, 10000))),
            as_shot_neutral: white,
        },
    })
}

#[test]
fn raw12_nibbles_and_gain() {
    assert_eq!(unpack(&[0x12, 0xab, 0xc3]), [0x123, 0xabc]);
    assert_eq!(neutral(b" gain_r=2.500 ", b"gain_r="), Some((1000, 2500)));
    assert!(neutral(b"gain_r=0", b"gain_r=").is_none());
    assert!(imx477(&[], &[0; 32], &Default::default()).is_err());
}
#[test]
fn ov5647_normalization_is_specific() {
    let b = b"\xff\xd8\xff\xe1\x00\x20Exif\0\0RaspberryPi\0RP_ov5647\0";
    assert!(matches!(Sensor::header(b), Some(Sensor::Ov5647(27))));
    assert!(Sensor::header(&b[..20]).is_none());
    assert!(Sensor::header(&b[4..]).is_none());
}
