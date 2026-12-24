//! Scaling a picture, byte for byte as `image::imageops::resize` does (the
//! tests hold it to that), a row at a time: that one asks its picture for
//! each pixel through its general interface, column by column, which was
//! half of what a map's pictures took to load.

use image::RgbaImage;

/// How far a sample reaches, and its weight there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kernel {
    Triangle,
    Lanczos3,
}

impl Kernel {
    fn support(self) -> f32 {
        match self {
            Kernel::Triangle => 1.0,
            Kernel::Lanczos3 => 3.0,
        }
    }

    fn weight(self, x: f32) -> f32 {
        let sinc = |t: f32| {
            let a = t * std::f32::consts::PI;
            if t == 0.0 {
                1.0
            } else {
                a.sin() / a
            }
        };
        match self {
            Kernel::Triangle if x.abs() < 1.0 => 1.0 - x.abs(),
            Kernel::Lanczos3 if x.abs() < 3.0 => sinc(x) * sinc(x / 3.0),
            _ => 0.0,
        }
    }

    /// Of `n` samples scaled to `to`: for each new one the first it reads,
    /// and the weight of that and of those after it.
    fn weights(self, n: u32, to: u32) -> Vec<(usize, Vec<f32>)> {
        let ratio = n as f32 / to as f32;
        let wide = if ratio < 1.0 { 1.0 } else { ratio };
        let reach = self.support() * wide;
        (0..to)
            .map(|out| {
                let at = (out as f32 + 0.5) * ratio;
                let left = ((at - reach).floor() as i64).clamp(0, i64::from(n) - 1);
                let right = ((at + reach).ceil() as i64).clamp(left + 1, i64::from(n));
                let at = at - 0.5;
                let mut ws: Vec<f32> = (left..right)
                    .map(|i| self.weight((i as f32 - at) / wide))
                    .collect();
                let sum = ws.iter().fold(0.0, |a, w| a + w);
                ws.iter_mut().for_each(|w| *w /= sum);
                (left as usize, ws)
            })
            .collect()
    }
}

/// `f32::round` of what lies between 0 and 255 (which would be a call for
/// every value).
fn byte(v: f32) -> u8 {
    let v = v.clamp(0.0, 255.0);
    let whole = v as i32;
    (whole + i32::from(v - whole as f32 >= 0.5)) as u8
}

/// `img` at `w` x `h`.
pub fn resize(img: &RgbaImage, w: u32, h: u32, kernel: Kernel) -> RgbaImage {
    let (from_w, from_h) = img.dimensions();
    if (w, h) == (from_w, from_h) {
        return img.clone();
    }
    let mut out = RgbaImage::new(w, h);
    if from_w == 0 || from_h == 0 || w == 0 || h == 0 {
        return out;
    }
    let across = kernel.weights(from_w, w);
    let row_len = from_w as usize * 4;
    // One new row of the old width at a time, then that row across.
    let mut row = vec![0f32; row_len];
    let rows = out.chunks_exact_mut(w as usize * 4);
    for ((top, down), line) in kernel.weights(from_h, h).iter().zip(rows) {
        row.fill(0.0);
        for (src, k) in img.as_raw()[top * row_len..]
            .chunks_exact(row_len)
            .zip(down)
        {
            for (t, &v) in row.iter_mut().zip(src) {
                *t += f32::from(v) * k;
            }
        }
        for ((left, ws), px) in across.iter().zip(line.chunks_exact_mut(4)) {
            let mut t = [0f32; 4];
            for (v, k) in row[left * 4..].chunks_exact(4).zip(ws) {
                for c in 0..4 {
                    t[c] += v[c] * k;
                }
            }
            for c in 0..4 {
                px[c] = byte(t[c]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::imageops::FilterType;

    #[test]
    fn a_byte_is_rounded_as_round_does() {
        for i in 0..=255 * 64 {
            let v = i as f32 / 64.0;
            for v in [
                v,
                f32::from_bits(v.to_bits() + 1),
                f32::from_bits(v.to_bits().max(1) - 1),
            ] {
                assert_eq!(byte(v), v.clamp(0.0, 255.0).round() as u8, "{v}");
            }
        }
        assert_eq!((byte(-3.0), byte(300.0), byte(0.499_999_97)), (0, 255, 0));
    }

    #[test]
    fn it_is_what_the_image_crate_makes() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut any = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let sizes = [
            [96, 96, 128, 128],
            [341, 512, 512, 512],
            [240, 316, 256, 256],
            [512, 140, 512, 512],
            [75, 75, 64, 64],
            [300, 7, 64, 64],
            [1, 1, 64, 64],
            [3, 200, 1, 9],
            [700, 500, 256, 256],
            [64, 64, 64, 64],
        ];
        for [fw, fh, w, h] in sizes {
            for noise in [false, true] {
                let img = RgbaImage::from_fn(fw, fh, |x, y| {
                    let edge = if (x / 5 + y / 3) % 2 == 0 { 0 } else { 255 };
                    image::Rgba(if noise {
                        (any() as u32).to_le_bytes()
                    } else {
                        [edge, (x * 7 + y) as u8, 255 - edge, edge]
                    })
                });
                for (kernel, theirs) in [
                    (Kernel::Triangle, FilterType::Triangle),
                    (Kernel::Lanczos3, FilterType::Lanczos3),
                ] {
                    let want = image::imageops::resize(&img, w, h, theirs);
                    let got = resize(&img, w, h, kernel);
                    assert!(
                        got == want,
                        "{fw}x{fh} to {w}x{h}, {kernel:?}, noise {noise}"
                    );
                }
            }
        }
    }
}
