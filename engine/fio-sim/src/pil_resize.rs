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
    resample::<3>(rgba, sw, sh, w, h)
}

/// `Image.resize((w, h))` (BICUBIC) of an RGBA image, as RGBA8: resampled
/// premultiplied (`rgbA2rgba`, `rgba2rgbA` of `libImaging/Convert.c`), so
/// that a transparent pixel's colour does not leak into its neighbours.
pub fn bicubic_rgba(rgba: &[u8], sw: u32, sh: u32, w: u32, h: u32) -> Vec<u8> {
    let mut pre = rgba.to_vec();
    for p in pre.chunks_exact_mut(4).filter(|p| p[3] != 255) {
        for c in 0..3 {
            let t = u32::from(p[c]) * u32::from(p[3]) + 128;
            p[c] = (((t >> 8) + t) >> 8) as u8;
        }
    }
    let mut out = resample::<4>(&pre, sw, sh, w, h);
    for p in out.chunks_exact_mut(4).filter(|p| p[3] != 255 && p[3] != 0) {
        for c in 0..3 {
            p[c] = (255 * u32::from(p[c]) / u32::from(p[3])).min(255) as u8;
        }
    }
    out
}

/// `Image.reduce((fx, fy))` of an RGBA8 image (`libImaging/Reduce.c`):
/// each `fx` x `fy` block averaged, rounded as Pillow rounds (the last row
/// and column of blocks over what is left). Returns the image and its size.
pub fn reduce_rgba(rgba: &[u8], sw: u32, sh: u32, fx: u32, fy: u32) -> (Vec<u8>, u32, u32) {
    let (sw, sh, fx, fy) = (sw as usize, sh as usize, fx.max(1) as usize, fy.max(1) as usize);
    let (w, h) = (sw.div_ceil(fx), sh.div_ceil(fy));
    let mut out = vec![0u8; w * h * 4];
    for oy in 0..h {
        let (y0, y1) = (oy * fy, ((oy + 1) * fy).min(sh));
        for ox in 0..w {
            let (x0, x1) = (ox * fx, ((ox + 1) * fx).min(sw));
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            let mut sum = [0u32; 4];
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = &rgba[(y * sw + x) * 4..];
                    for c in 0..4 {
                        sum[c] += p[c] as u32;
                    }
                }
            }
            let multiplier = 1.0 / n as f64;
            for c in 0..4 {
                out[(oy * w + ox) * 4 + c] = ((sum[c] + n / 2) as f64 * multiplier) as u8;
            }
        }
    }
    (out, w as u32, h as u32)
}

/// The resize over the first `C` bands of an RGBA8 image.
fn resample<const C: usize>(rgba: &[u8], sw: u32, sh: u32, w: u32, h: u32) -> Vec<u8> {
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
        let mut out = vec![0u8; w * rows * C];
        for yy in 0..rows {
            let src = &rgba[(yy + first) * sw * 4..];
            for xx in 0..w {
                let (xmin, n) = bh[xx];
                let k = &ch[xx * kh..];
                let mut s = [half; C];
                for x in 0..n {
                    let p = &src[(x + xmin) * 4..];
                    for c in 0..C {
                        s[c] += p[c] as i32 * k[x];
                    }
                }
                for c in 0..C {
                    out[(yy * w + xx) * C + c] = clip8(s[c]);
                }
            }
        }
        (out, w, first)
    } else {
        let mut out = vec![0u8; sw * sh * C];
        for i in 0..sw * sh {
            out[i * C..i * C + C].copy_from_slice(&rgba[i * 4..i * 4 + C]);
        }
        (out, sw, 0)
    };
    if !need_v {
        return tmp;
    }
    let mut out = vec![0u8; tw * h * C];
    for yy in 0..h {
        let (ymin, n) = bv[yy];
        let ymin = ymin - row0;
        let k = &cv[yy * kv..];
        for xx in 0..tw {
            let mut s = [half; C];
            for y in 0..n {
                let p = &tmp[((y + ymin) * tw + xx) * C..];
                for c in 0..C {
                    s[c] += p[c] as i32 * k[y];
                }
            }
            for c in 0..C {
                out[(yy * tw + xx) * C + c] = clip8(s[c]);
            }
        }
    }
    out
}
