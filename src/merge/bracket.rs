//! Accumulate exposure-weighted samples one stripe at a time. Two frames
//! need no backing store. The last pass writes directly over the reference.
use super::*;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};

const RAM: usize = 128 << 20;
const STRIP: usize = 4 << 20;

struct Scratch {
    file: Option<File>,
    path: PathBuf,
}
impl Scratch {
    fn new() -> Result<Self, String> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "grainstride-hdr-{}-{stamp}.tmp",
            std::process::id()
        ));
        let mut opt = File::options();
        opt.create_new(true).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opt.mode(0o600);
        }
        let file = opt.open(&path).map_err(io_error)?;
        Ok(Self {
            file: Some(file),
            path,
        })
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = std::fs::remove_file(&self.path);
    }
}
fn io_error(e: std::io::Error) -> String {
    format!("HDR temporary storage failed. Check free space or reduce the input edge. {e}")
}

fn finish(p: [u16; 3], v: [f32; 4], ev: f32) -> Rgb<u16> {
    let wt = weight(p);
    let rgb: [f32; 3] =
        std::array::from_fn(|k| (v[k] + wt * p[k] as f32) * ev / ((wt + v[3]) * 65535.));
    let peak = rgb.into_iter().fold(0., f32::max);
    let scale = if peak > 0.6 {
        (1. - 0.16 / (peak - 0.2)) / peak
    } else {
        1.
    };
    Rgb(rgb.map(|x| (x * scale * 65535.).round() as u16))
}

pub(super) fn hdr(paths: &[PathBuf], s: Settings, token: &speed::Cancel) -> Result<Linear, String> {
    run(paths, s, token, RAM)
}

fn run(
    paths: &[PathBuf],
    s: Settings,
    token: &speed::Cancel,
    budget: usize,
) -> Result<Linear, String> {
    let mut base = load(&paths[0], s, token)?;
    let (w, h) = (base.width() as i32, base.height() as i32);
    let stride = w as usize * 16;
    let bytes = h as usize * stride;
    let mut scratch = (paths.len() > 2 && bytes > budget)
        .then(Scratch::new)
        .transpose()?;
    let rows = if scratch.is_some() || paths.len() == 2 {
        (STRIP / stride).max(1)
    } else {
        h as usize
    };
    let mut sum = vec![0_u8; rows.min(h as usize) * stride];
    let mut bounds = [0, 0, w, h];
    let ev = s.exposure.exp2();
    for (i, path) in paths.iter().enumerate().skip(1) {
        let last = i + 1 == paths.len();
        let b = load(path, s, token)?;
        if base.dimensions() != b.dimensions() {
            return Err("Use equal-size bracket frames.".into());
        }
        let (dx, dy) = if s.align {
            align::find(&base, &b, false)?
        } else {
            (0, 0)
        };
        let gain = align::ratio(&base, &b, dx, dy)
            .ok_or("Insufficient midtone overlap to estimate exposure.")?
            .clamp(1. / 64., 64.);
        bounds = [
            bounds[0].max(dx),
            bounds[1].max(dy),
            bounds[2].min(w + dx),
            bounds[3].min(h + dy),
        ];
        let [x0, y0, x1, y1] = bounds;
        if x1 <= x0 || y1 <= y0 {
            return Err("No common bracket area.".into());
        }
        // Stripe boundaries are fixed across passes even when the crop shrinks.
        for start in (0..h as usize).step_by(rows) {
            check(token)?;
            let end = (start + rows).min(h as usize);
            if end <= y0 as usize || start >= y1 as usize {
                continue;
            }
            let offset = SeekFrom::Start((start * stride) as u64);
            let block = &mut sum[..(end - start) * stride];
            if i > 1
                && let Some(file) = scratch.as_mut().and_then(|s| s.file.as_mut())
            {
                file.seek(offset).map_err(io_error)?;
                file.read_exact(block).map_err(io_error)?;
            }
            for y in (start as i32).max(y0)..(end as i32).min(y1) {
                check(token)?;
                let line = (y as usize - start) * stride;
                for x in x0..x1 {
                    let p = base[(x as u32, y as u32)].0;
                    let q = b[((x - dx) as u32, (y - dy) as u32)].0;
                    let wt = weight(q) * ghost_weight(p, q, gain, s.ghost);
                    let pos = line + x as usize * 16;
                    let buf = &mut block[pos..pos + 16];
                    let mut v: [f32; 4] = if i == 1 {
                        [0.; 4]
                    } else {
                        std::array::from_fn(|k| {
                            f32::from_ne_bytes(buf[k * 4..k * 4 + 4].try_into().unwrap())
                        })
                    };
                    for k in 0..3 {
                        v[k] += q[k] as f32 * gain * wt;
                    }
                    v[3] += wt;
                    if last {
                        base[((x - x0) as u32, (y - y0) as u32)] = finish(p, v, ev);
                    } else {
                        for (dst, value) in buf.as_chunks_mut::<4>().0.iter_mut().zip(v) {
                            dst.copy_from_slice(&value.to_ne_bytes());
                        }
                    }
                }
            }
            if !last && let Some(file) = scratch.as_mut().and_then(|s| s.file.as_mut()) {
                file.seek(offset).map_err(io_error)?;
                file.write_all(block).map_err(io_error)?;
            }
        }
    }
    let [x0, y0, x1, y1] = bounds;
    let (width, height) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let mut data = base.into_raw();
    for y in 1..height as usize {
        let start = y * w as usize * 3;
        data.copy_within(start..start + width as usize * 3, y * width as usize * 3);
    }
    data.truncate(width as usize * height as usize * 3);
    Linear::from_raw(width, height, data).ok_or("Invalid HDR crop.".into())
}
#[cfg(test)]
pub(super) fn disk_test(
    paths: &[PathBuf],
    s: Settings,
    token: &speed::Cancel,
) -> Result<Linear, String> {
    run(paths, s, token, 0)
}
