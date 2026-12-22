//! A terrain's heightmap overlay (`heightmap_blob`): `Terrain.
//! _decode_heightmap_blob`, `_sample_heightmap_scalar`, `_sample_heightmap_batch`,
//! `_bilinear_sample(_batch)`, `_world_to_heightmap_uv(_batch)`.
//!
//! The array keeps NumPy's type, and the scalar query's arithmetic follows
//! it: a `float32` heightmap's sample is a NumPy `float32`, so from there
//! the scalar height is `float32` arithmetic (NumPy 2's weak Python
//! scalars) until `_apply_csg_subtractions_scalar` makes it a `float` again.
//! The batch query samples in `float64` whatever the type (the weights are
//! a `float32` minus an `int32`).

use fio_format::npy::{Array, Dtype};
use fio_json::Value;

/// How the scalar query's arithmetic runs on a sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A `float32` array: its samples are `float32`. A `float16` one is
    /// read as this (Python's whole scalar height is then `float16`, steps
    /// of a sixteenth of a unit and more).
    F32,
    /// `float64` or an integer type: samples are `float64`.
    F64,
}

/// A decoded heightmap: `h` rows of `w`, row-major, as `float64` (exact for
/// every type NumPy saves but 64-bit integers past 2^53, which NumPy rounds
/// the same way).
#[derive(Clone, Debug, PartialEq)]
pub struct Heightmap {
    pub w: usize,
    pub h: usize,
    pub kind: Kind,
    data: Vec<f64>,
    pub strength: f64,
    pub replace: bool,
}

/// What a scalar sample is: a Python `float` (outside the map: `0.0`), or
/// a NumPy `float32`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sample {
    F64(f64),
    F32(f32),
}

/// A blob NumPy reads that this port does not (`long double`): the terrain is not loaded rather than loaded wrong.
#[derive(Debug)]
pub struct Unsupported;

/// `Terrain.load_heightmap` as the map keeps it: `h` rows of `w` heights,
/// 0..1, saved as NumPy saves a `float32` array.
pub fn encode(w: usize, h: usize, heights: &[f32]) -> Value {
    let mut head = format!("{{'descr': '<f4', 'fortran_order': False, 'shape': ({h}, {w}), }}");
    // The header fills a whole number of 64 bytes, a newline last.
    let pad = (64 - (10 + head.len() + 1) % 64) % 64;
    head.extend(std::iter::repeat_n(' ', pad));
    head.push('\n');
    let mut out = b"\x93NUMPY\x01\x00".to_vec();
    out.extend((head.len() as u16).to_le_bytes());
    out.extend(head.as_bytes());
    out.extend(heights.iter().flat_map(|v| v.to_le_bytes()));
    Value::Str(super::stamps::base64(&out))
}

impl Heightmap {
    /// `_decode_heightmap_blob(blob)`: `Ok(None)` where Python drops the
    /// heightmap (unreadable, not a 2-D numeric array).
    pub fn decode(
        blob: &Value,
        strength: f64,
        replace: bool,
    ) -> Result<Option<Heightmap>, Unsupported> {
        // `b64decode` refuses a str with non-ASCII characters.
        let Value::Str(text) = blob else {
            return Ok(None);
        };
        if !text.is_ascii() {
            return Ok(None);
        }
        let Ok(bytes) = fio_format::gltf::base64_decode(text) else {
            return Ok(None);
        };
        // Python reads any numeric kind; only 'f', 'i' and 'u' are kept.
        match npy_kind(&bytes) {
            Some(k) if matches!(k, b'f' | b'i' | b'u') => {}
            _ => return Ok(None),
        }
        let array = match Array::from_npy(&bytes) {
            Ok(a) => a,
            Err(e) if e.contains("not supported") => return Err(Unsupported),
            Err(_) => return Ok(None),
        };
        if array.shape.len() != 2 || array.len() == 0 || array.dtype == Dtype::Bool {
            return Ok(None);
        }
        let kind = if array.dtype == Dtype::F32 {
            Kind::F32
        } else {
            Kind::F64
        };
        let data = (0..array.len()).map(|i| array.get_f64(i)).collect();
        Ok(Some(Heightmap {
            h: array.shape[0],
            w: array.shape[1],
            kind,
            data,
            strength,
            replace,
        }))
    }

    #[inline]
    fn at(&self, y: usize, x: usize) -> f64 {
        self.data[y * self.w + x]
    }

    /// `_sample_heightmap_scalar(x, z, proc_height)` over the world
    /// rectangle `rect` (`_heightmap_bounds`: `(x0, x1, z0, z1)`), with the
    /// biome's base height and the terrain's lift for `replace`.
    pub fn sample_scalar(
        &self,
        x: f64,
        z: f64,
        proc_height: f64,
        rect: [f64; 4],
        base_height: f64,
        offset_y: f64,
    ) -> Sample {
        let (range_x, range_z) = (rect[1] - rect[0], rect[3] - rect[2]);
        let (u, v) = if range_x == 0.0 || range_z == 0.0 {
            (0.5, 0.5)
        } else {
            ((x - rect[0]) / range_x, (z - rect[2]) / range_z)
        };
        if u < 0.0 || u > 1.0 || v < 0.0 || v > 1.0 {
            return Sample::F64(0.0);
        }
        // `_bilinear_sample(u, v)`.
        let (w, h) = (self.w as i64, self.h as i64);
        let px = u * (w - 1) as f64;
        let py = v * (h - 1) as f64;
        let (x0, y0) = (px.floor() as i64, py.floor() as i64);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (x0, y0) = (x0.max(0), y0.max(0));
        let fx = px - x0 as f64;
        let fy = py - y0 as f64;
        let (x0, x1, y0, y1) = (x0 as usize, x1 as usize, y0 as usize, y1 as usize);
        match self.kind {
            Kind::F32 => {
                let a = |y, x| self.at(y, x) as f32;
                let (gx, gy) = ((1.0 - fx) as f32, (1.0 - fy) as f32);
                let top = a(y0, x0) * gx + a(y0, x1) * fx as f32;
                let bot = a(y1, x0) * gx + a(y1, x1) * fx as f32;
                let s = top * gy + bot * fy as f32;
                Sample::F32(if self.replace {
                    let target = base_height as f32 + s * self.strength as f32 + offset_y as f32;
                    target - proc_height as f32
                } else {
                    (s - 0.5) * self.strength as f32
                })
            }
            Kind::F64 => {
                let top = self.at(y0, x0) * (1.0 - fx) + self.at(y0, x1) * fx;
                let bot = self.at(y1, x0) * (1.0 - fx) + self.at(y1, x1) * fx;
                let s = top * (1.0 - fy) + bot * fy;
                Sample::F64(if self.replace {
                    base_height + s * self.strength + offset_y - proc_height
                } else {
                    (s - 0.5) * self.strength
                })
            }
        }
    }

    /// One point of `_sample_heightmap_batch(x, z, proc_heights)` (`float32`
    /// points and heights; the result as the `float32` array holds it).
    pub fn sample_f32(
        &self,
        x: f32,
        z: f32,
        proc_height: f32,
        rect: [f64; 4],
        base_height: f64,
        offset_y: f64,
    ) -> f32 {
        let (range_x, range_z) = (rect[1] - rect[0], rect[3] - rect[2]);
        let (u, v) = if range_x == 0.0 || range_z == 0.0 {
            (0.5f32, 0.5f32)
        } else {
            (
                (x - rect[0] as f32) / range_x as f32,
                (z - rect[2] as f32) / range_z as f32,
            )
        };
        if !(u >= 0.0 && u <= 1.0 && v >= 0.0 && v <= 1.0) {
            return 0.0;
        }
        // `_bilinear_sample_batch(u, v)`: clipped `float32` pixel positions,
        // `float64` weights.
        let (w, h) = (self.w as i64, self.h as i64);
        let px = clip_f32(u * (w - 1) as f32, 0.0, (w - 1) as f32);
        let py = clip_f32(v * (h - 1) as f32, 0.0, (h - 1) as f32);
        let (x0, y0) = (px.floor() as i32 as i64, py.floor() as i32 as i64);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let fx = px as f64 - x0 as f64;
        let fy = py as f64 - y0 as f64;
        let (x0, x1, y0, y1) = (x0 as usize, x1 as usize, y0 as usize, y1 as usize);
        let top = self.at(y0, x0) * (1.0 - fx) + self.at(y0, x1) * fx;
        let bot = self.at(y1, x0) * (1.0 - fx) + self.at(y1, x1) * fx;
        let s = top * (1.0 - fy) + bot * fy;
        if self.replace {
            (base_height + s * self.strength + offset_y - proc_height as f64) as f32
        } else {
            ((s - 0.5) * self.strength) as f32
        }
    }
}

fn clip_f32(v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_nan() {
        return v;
    }
    let v = if v < lo { lo } else { v };
    if v > hi {
        hi
    } else {
        v
    }
}

/// The kind letter of a `.npy` header's `descr` (`'f'` of `'<f4'`), if the
/// bytes start like one.
fn npy_kind(bytes: &[u8]) -> Option<u8> {
    if bytes.len() < 10 || &bytes[..6] != b"\x93NUMPY" {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes[8..bytes.len().min(8 + 4096)]);
    let at = text.find("'descr':")?;
    let rest = text[at + 8..].trim_start().strip_prefix('\'')?;
    rest.as_bytes().get(1).copied()
}
