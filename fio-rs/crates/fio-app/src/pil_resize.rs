//! Pillow's `Image.resize` for 8-bit images (`libImaging/Resample.c`), so a
//! picture Python scales before measuring it is scaled to the same bytes:
//! the convolution's coefficients worked out in doubles, normalised, held
//! in 22-bit fixed point; a horizontal pass over the rows the vertical pass
//! reads, then the vertical pass; each sum rounded and clipped to 0..255.

/// `PRECISION_BITS`.
const PRECISION_BITS: u32 = 32 - 8 - 2;

/// `bicubic_filter` (a = -0.5), support 2.
fn bicubic(x: f64) -> f64 {
    let a = -0.5;
    let x = x.abs();
    if x < 1.0 {
        ((a + 2.0) * x - (a + 3.0)) * x * x + 1.0
    } else if x < 2.0 {
        (((x - 5.0) * x + 8.0) * x - 4.0) * a
    } else {
        0.0
    }
}

/// `precompute_coeffs` then `normalize_coeffs_8bpc`: per output pixel, its
/// first input pixel, how many it reads, and their fixed-point weights.
fn coeffs(in_size: usize, out_size: usize) -> (usize, Vec<(usize, usize)>, Vec<i32>) {
    let (in0, in1) = (0.0f32, in_size as f32);
    let scale = (in1 - in0) as f64 / out_size as f64;
    let filterscale = scale.max(1.0);
    let support = 2.0 * filterscale;
    let ksize = support.ceil() as usize * 2 + 1;
    let mut bounds = Vec::with_capacity(out_size);
    let mut kk = vec![0.0f64; out_size * ksize];
    for xx in 0..out_size {
        let center = in0 as f64 + (xx as f64 + 0.5) * scale;
        let ss = 1.0 / filterscale;
        let xmin = ((center - support + 0.5) as i64).max(0) as usize;
        let xmax = ((center + support + 0.5) as i64).min(in_size as i64) as usize;
        let n = xmax - xmin;
        let k = &mut kk[xx * ksize..(xx + 1) * ksize];
        let mut ww = 0.0;
        for x in 0..n {
            let w = bicubic((x as f64 + xmin as f64 - center + 0.5) * ss);
            k[x] = w;
            ww += w;
        }
        for v in k.iter_mut().take(n) {
            if ww != 0.0 {
                *v /= ww;
            }
        }
        bounds.push((xmin, n));
    }
    let one = (1u32 << PRECISION_BITS) as f64;
    let fixed = kk
        .iter()
        .map(|&v| if v < 0.0 { (-0.5 + v * one) as i32 } else { (0.5 + v * one) as i32 })
        .collect();
    (ksize, bounds, fixed)
}

fn clip8(v: i32) -> u8 {
    (v >> PRECISION_BITS).clamp(0, 255) as u8
}

/// `Image.open(...).convert("RGB").resize((w, h))` (BICUBIC, the whole
/// image) of an RGBA8 image `sw` x `sh`, as RGB8.
pub fn bicubic_rgb(rgba: &[u8], sw: u32, sh: u32, w: u32, h: u32) -> Vec<u8> {
    let (sw, sh, w, h) = (sw as usize, sh as usize, w as usize, h as usize);
    let (kh, bh, ch) = coeffs(sw, w);
    let (kv, bv, cv) = coeffs(sh, h);
    let need_h = w != sw;
    let need_v = h != sh;
    // The rows the vertical pass reads.
    let first = bv[0].0;
    let last = bv[h - 1].0 + bv[h - 1].1;
    let half = 1i32 << (PRECISION_BITS - 1);
    let (tmp, tw, row0) = if need_h {
        let rows = last - first;
        let mut out = vec![0u8; w * rows * 3];
        for yy in 0..rows {
            let src = &rgba[(yy + first) * sw * 4..];
            for xx in 0..w {
                let (xmin, n) = bh[xx];
                let k = &ch[xx * kh..];
                let mut s = [half; 3];
                for x in 0..n {
                    let p = &src[(x + xmin) * 4..];
                    for c in 0..3 {
                        s[c] += p[c] as i32 * k[x];
                    }
                }
                for c in 0..3 {
                    out[(yy * w + xx) * 3 + c] = clip8(s[c]);
                }
            }
        }
        (out, w, first)
    } else {
        let mut out = vec![0u8; sw * sh * 3];
        for i in 0..sw * sh {
            out[i * 3..i * 3 + 3].copy_from_slice(&rgba[i * 4..i * 4 + 3]);
        }
        (out, sw, 0)
    };
    if !need_v {
        return tmp;
    }
    let mut out = vec![0u8; tw * h * 3];
    for yy in 0..h {
        let (ymin, n) = bv[yy];
        let ymin = ymin - row0;
        let k = &cv[yy * kv..];
        for xx in 0..tw {
            let mut s = [half; 3];
            for y in 0..n {
                let p = &tmp[((y + ymin) * tw + xx) * 3..];
                for c in 0..3 {
                    s[c] += p[c] as i32 * k[y];
                }
            }
            for c in 0..3 {
                out[(yy * tw + xx) * 3 + c] = clip8(s[c]);
            }
        }
    }
    out
}
