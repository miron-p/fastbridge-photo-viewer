//! Lossless grid proxies. Delta-code green and the two colour differences.
//! Every eight pixels share a bit width per channel. A raw block stays
//! bounded even for noise, so corrupt input cannot expand beyond the target.
use image::RgbaImage;

pub fn encode(image: &RgbaImage) -> Option<Vec<u8>> {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("bmi2") && std::is_x86_feature_detected!("ssse3") {
        // SAFETY: both optional instruction sets were detected above.
        return unsafe { encode_bmi2(image) };
    }
    encode_scalar(image.as_raw(), [0; 3], buffer(image))
}

fn buffer(image: &RgbaImage) -> Vec<u8> {
    Vec::with_capacity(image.len() / 4 * 3 + 32)
}

// Pack eight RGBA pixels at once, preserving the scalar bitstream. Work
// directly in wrapping byte lanes, including the previous block's last pixel.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "bmi2,ssse3")]
fn encode_bmi2(image: &RgbaImage) -> Option<Vec<u8>> {
    use std::arch::x86_64::*;
    let mut out = buffer(image);
    let zero = _mm_setzero_si128();
    let mut prev = zero;
    let greens = _mm_setr_epi8(1, -1, 1, -1, 5, -1, 5, -1, 9, -1, 9, -1, 13, -1, 13, -1);
    let planar = _mm_setr_epi8(1, 5, 9, 13, 0, 4, 8, 12, 2, 6, 10, 14, -1, -1, -1, -1);
    let (blocks, tail) = image.as_raw().as_chunks::<32>();
    for block in blocks {
        let mut halves = [zero; 2];
        for (dst, bytes) in halves.iter_mut().zip(block.as_chunks::<16>().0) {
            // SAFETY: bytes is a complete 16-byte chunk. Alignment is unrestricted.
            let rgba = unsafe { _mm_loadu_si128(bytes.as_ptr().cast()) };
            if _mm_movemask_epi8(_mm_cmpeq_epi8(rgba, _mm_set1_epi8(-1))) & 0x8888 != 0x8888 {
                return None;
            }
            let channels = _mm_sub_epi8(rgba, _mm_shuffle_epi8(rgba, greens));
            let delta = _mm_sub_epi8(channels, _mm_alignr_epi8::<12>(channels, prev));
            prev = channels;
            let zigzag = _mm_xor_si128(_mm_add_epi8(delta, delta), _mm_cmpgt_epi8(zero, delta));
            *dst = _mm_shuffle_epi8(zigzag, planar);
        }
        let rg = _mm_unpacklo_epi32(halves[0], halves[1]);
        let b = _mm_unpackhi_epi32(halves[0], halves[1]);
        let words = [
            _mm_cvtsi128_si64(rg) as u64,
            _mm_cvtsi128_si64(_mm_srli_si128::<8>(rg)) as u64,
            _mm_cvtsi128_si64(b) as u64,
        ];
        let bits = words.map(|v| {
            let v = v | (v >> 32);
            let v = v | (v >> 16);
            8 - ((v | (v >> 8)) as u8).leading_zeros() as usize
        });
        out.push((bits[0] | (bits[1] << 4)) as u8);
        out.push(bits[2] as u8);
        for k in 0..3 {
            let n = bits[k];
            let mask = ((1u64 << n) - 1) * 0x0101010101010101;
            let packed = _pext_u64(words[k], mask);
            out.extend_from_slice(&packed.to_le_bytes()[..n]);
        }
    }
    let [r, g, b, _] = _mm_cvtsi128_si32(_mm_srli_si128::<12>(prev)).to_le_bytes();
    encode_scalar(tail, [g, r, b], out)
}

fn encode_scalar(bytes: &[u8], mut last: [u8; 3], mut out: Vec<u8>) -> Option<Vec<u8>> {
    for block in bytes.chunks(32) {
        let mut codes = [[0u8; 8]; 3];
        let mut mask = [0u8; 3];
        for (i, &[r, g, b, a]) in block.as_chunks::<4>().0.iter().enumerate() {
            if a != 255 {
                return None;
            }
            let now = [g, r.wrapping_sub(g), b.wrapping_sub(g)];
            for k in 0..3 {
                let d = now[k].wrapping_sub(last[k]) as i8;
                let code = ((d << 1) ^ (d >> 7)) as u8;
                codes[k][i] = code;
                mask[k] |= code;
            }
            last = now;
        }
        let bits = mask.map(|v| 8 - v.leading_zeros() as usize);
        out.push((bits[0] | (bits[1] << 4)) as u8);
        out.push(bits[2] as u8);
        for k in 0..3 {
            let n = bits[k];
            let mut word = 0u64;
            for &v in codes[k].iter().rev() {
                word = (word << n) | u64::from(v);
            }
            out.extend_from_slice(&word.to_le_bytes()[..n]);
        }
    }
    Some(out)
}
pub fn decode(bytes: &[u8], image: &mut RgbaImage) -> Option<()> {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("bmi2") {
        // SAFETY: checked BMI2 above. SSE2 is guaranteed by x86-64.
        return unsafe { decode_bmi2(bytes, image) };
    }
    decode_scalar(bytes, image)
}

#[inline(always)]
fn unpack(mut bytes: &[u8]) -> Option<([u8; 3], [u64; 3], &[u8])> {
    let (&[rg, b], rest) = bytes.split_first_chunk::<2>()?;
    bytes = rest;
    let bits = [rg & 15, rg >> 4, b];
    if bytes.len() >= 24 {
        let [g, r, b] = bits.map(usize::from);
        if g > 8 || r > 8 || b > 8 {
            return None;
        }
        // At most eight bytes per channel. All three overlapping loads
        // fit in this 24-byte window, including zero-width channels.
        let read = |offset: usize| {
            bytes[offset..]
                .first_chunk::<8>()
                .copied()
                .map(u64::from_le_bytes)
        };
        return Some((
            bits,
            [read(0)?, read(g)?, read(g + r)?],
            &bytes[g + r + b..],
        ));
    }
    let mut words = [0u64; 3];
    for k in 0..3 {
        let n = bits[k] as usize;
        if n > 8 {
            return None;
        }
        // Eight pixels consume exactly n bytes. Higher bytes in the
        // overlapping load never reach the low n bits of those pixels.
        words[k] = if let Some(word) = bytes.first_chunk::<8>() {
            u64::from_le_bytes(*word)
        } else {
            let mut buf = [0; 8];
            buf[..n].copy_from_slice(bytes.get(..n)?);
            u64::from_le_bytes(buf)
        };
        bytes = &bytes[n..];
    }
    Some((bits, words, bytes))
}

fn decode_scalar(mut bytes: &[u8], image: &mut RgbaImage) -> Option<()> {
    let mut last = [0u8; 3];
    for block in image.as_mut().chunks_mut(32) {
        let (bits, mut words, rest) = unpack(bytes)?;
        bytes = rest;
        let masks = bits.map(|n| ((1u16 << n) - 1) as u8);
        for px in block.as_chunks_mut::<4>().0 {
            for k in 0..3 {
                let n = bits[k];
                let code = words[k] as u8 & masks[k];
                words[k] >>= n;
                last[k] = last[k].wrapping_add((code >> 1) ^ 0u8.wrapping_sub(code & 1));
            }
            let [g, r, b] = last;
            *px = [g.wrapping_add(r), g, g.wrapping_add(b), 255];
        }
    }
    bytes.is_empty().then_some(())
}

// Each block has eight zigzag deltas per component. Deposit the bits into
// byte lanes, reconstruct RGB deltas, then prefix-sum four pixels at a time.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "bmi2,sse2")]
fn decode_bmi2(mut bytes: &[u8], image: &mut RgbaImage) -> Option<()> {
    use std::arch::x86_64::*;
    let zero = _mm_setzero_si128();
    let ones = _mm_set1_epi8(1);
    let mut carry = _mm_set1_epi32(0xff000000u32 as i32);
    for block in image.as_mut().chunks_mut(32) {
        let (bits, words, rest) = unpack(bytes)?;
        bytes = rest;
        let mut lanes = [zero; 3];
        for k in 0..3 {
            let mask = ((1u64 << bits[k]) - 1) * 0x0101010101010101;
            lanes[k] = _mm_cvtsi64_si128(_pdep_u64(words[k], mask) as i64);
        }
        let signed = |x| {
            let negative = _mm_sub_epi8(zero, _mm_and_si128(x, ones));
            _mm_xor_si128(
                negative,
                _mm_and_si128(_mm_srli_epi16::<1>(x), _mm_set1_epi8(127)),
            )
        };
        let [green, red, blue] = lanes;
        let g = signed(_mm_unpacklo_epi64(green, green));
        let rb = _mm_add_epi8(g, signed(_mm_unpacklo_epi64(red, blue)));
        let rg = _mm_unpacklo_epi8(rb, g);
        let ba = _mm_unpackhi_epi8(rb, zero);
        let halves = [_mm_unpacklo_epi16(rg, ba), _mm_unpackhi_epi16(rg, ba)];
        let expand = |mut values, previous| {
            values = _mm_add_epi8(values, _mm_slli_si128::<4>(values));
            values = _mm_add_epi8(values, _mm_slli_si128::<8>(values));
            _mm_add_epi8(values, previous)
        };
        let lo = expand(halves[0], carry);
        let hi = expand(halves[1], _mm_shuffle_epi32::<255>(lo));
        carry = _mm_shuffle_epi32::<255>(hi);
        // SAFETY: both layouts contain 32 bytes and accept every bit pattern.
        let pixels = unsafe { std::mem::transmute::<[__m128i; 2], [u8; 32]>([lo, hi]) };
        if let Some(full) = block.first_chunk_mut::<32>() {
            *full = pixels;
        } else {
            block.copy_from_slice(&pixels[..block.len()]);
        }
    }
    bytes.is_empty().then_some(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_image_timing() {
        let Some(path) = std::env::var_os("GRAINSTRIDE_PACKED_TEST") else {
            return;
        };
        let source = image::open(path)
            .unwrap()
            .thumbnail(1600, 1600)
            .into_rgba8();
        let data = encode(&source).unwrap();
        let mut dest = source.clone();
        let mut timings = [Vec::new(), Vec::new()];
        for pass in 0..22 {
            for turn in 0..2 {
                let mode = (turn + pass) % 2;
                let start = std::time::Instant::now();
                if mode == 0 {
                    decode_scalar(&data, &mut dest)
                } else {
                    decode(&data, &mut dest)
                }
                .unwrap();
                let elapsed = start.elapsed().as_secs_f64() * 1000.;
                assert!(dest == source);
                if pass > 0 {
                    timings[mode].push(elapsed);
                }
            }
        }
        let med = timings.map(|mut times| {
            times.sort_unstable_by(f64::total_cmp);
            times[10]
        });
        println!(
            "Cached {:?} scalar {:.3} ms dispatched {:.3} ms",
            source.dimensions(),
            med[0],
            med[1]
        );
    }
    #[test]
    fn mixed_widths_match_portable_decoder() {
        let mut data = Vec::new();
        for g in 0..=8u8 {
            for r in 0..=8u8 {
                for b in 0..=8u8 {
                    data.extend([g | (r << 4), b]);
                    data.extend((0..g + r + b).map(|i| i.wrapping_mul(47) ^ 173));
                }
            }
        }
        for tail in 0..8 {
            let mut reference = RgbaImage::new(8 * 729 - tail, 1);
            let mut actual = reference.clone();
            decode_scalar(&data, &mut reference).unwrap();
            decode(&data, &mut actual).unwrap();
            assert!(reference == actual);
        }
    }
    #[test]
    fn overlapping_reads_handle_all_bit_widths_and_short_tails() {
        for n in 0..=8u8 {
            let mut data = vec![n | (n << 4), n];
            data.extend(std::iter::repeat_n(255, usize::from(n) * 3));
            data.extend_from_slice(&[0, 0]);
            let mut img = RgbaImage::new(9, 1);
            decode(&data, &mut img).unwrap();
            let delta = if n == 0 {
                0
            } else {
                (1u8 << (n - 1)).wrapping_neg()
            };
            for (i, p) in img.pixels().enumerate() {
                let g = delta.wrapping_mul((i + 1).min(8) as u8);
                assert_eq!(p.0, [g.wrapping_mul(2), g, g.wrapping_mul(2), 255]);
            }
            for end in 0..data.len() {
                assert!(decode(&data[..end], &mut img).is_none());
            }
        }
    }
    #[test]
    fn full_window_rejects_bad_widths_and_truncated_blocks() {
        let mut data = [0u8; 26];
        let mut img = RgbaImage::new(8, 1);
        for header in [[0x09, 8], [0x90, 8], [0x88, 9], [0xff, 255]] {
            data[..2].copy_from_slice(&header);
            assert!(decode(&data, &mut img).is_none());
        }
        data[..2].copy_from_slice(&[0x88, 8]);
        decode(&data, &mut img).unwrap();
        for end in 0..data.len() {
            assert!(decode(&data[..end], &mut img).is_none());
        }
        data[..2].copy_from_slice(&[0x78, 8]);
        assert!(decode(&data, &mut img).is_none());
    }
    #[test]
    fn opaque_roundtrip_and_bounds() {
        for w in 1..=35 {
            let src = RgbaImage::from_fn(w, 23, |x, y| {
                image::Rgba([(x * y * 97) as u8, (x + y) as u8, (y * 109) as u8, 255])
            });
            let mut dst = RgbaImage::new(w, 23);
            let mut data = encode(&src).unwrap();
            assert_eq!(
                Some(&data),
                encode_scalar(src.as_raw(), [0; 3], Vec::new()).as_ref()
            );
            decode(&data, &mut dst).unwrap();
            assert_eq!(src, dst);
            data.pop();
            assert!(decode(&data, &mut dst).is_none());
            data[0] = 255;
            assert!(decode(&data, &mut dst).is_none());
        }
        assert!(encode(&RgbaImage::new(1, 1)).is_none());
        for i in 0..17 {
            let mut img = RgbaImage::from_pixel(17, 1, image::Rgba([1, 2, 3, 255]));
            img[(i, 0)][3] = 254;
            assert!(encode(&img).is_none());
        }
    }
}
