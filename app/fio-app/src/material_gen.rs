//! `engine/material_maps.py::generate` and its cache: a normal map (height
//! in alpha) and a material map (occlusion, roughness, metalness,
//! 1 - emission) derived from a texture's own picture, for one that has no
//! maps beside it. Its default parameters, which are all the renderer asks
//! for (`_material_generated`), and its float32 steps in its order: the
//! same bytes as NumPy's (`tests/diff/fixtures/materials/generated.json`).
//!
//! What is made is kept in Python's cache folder under Python's names
//! (`cache_key`), so either Fio finds what the other has made.

use std::path::{Path, PathBuf};

/// `GENERATOR_VERSION`.
const VERSION: u32 = 1;
/// `_canonical_params(None)`.
const PARAMS: &str = r#"{"ao_strength":1.0,"detail":0.6,"emission_mask":null,"emission_threshold":null,"height_strength":1.0,"invert":false,"metal":0.0,"roughness_base":0.7,"roughness_range":0.25}"#;
const DETAIL: f32 = 0.6;
const ROUGHNESS_BASE: f32 = 0.7;
const ROUGHNESS_RANGE: f32 = 0.25;
/// `_SLOPE_SCALE`.
const SLOPE_SCALE: f32 = 6.0;
/// `_MIN_HEIGHT_RANGE`.
const MIN_HEIGHT_RANGE: f64 = 0.25;

/// A field of `w` columns, its rows one after another; every filter wraps.
struct Field {
    w: usize,
    h: usize,
    v: Vec<f32>,
}

impl Field {
    fn row(&self, y: usize) -> &[f32] {
        &self.v[y * self.w..(y + 1) * self.w]
    }

    /// `f(before, after, here)` of every texel and its neighbours `step`
    /// away along the rows (`axis` 0) or the columns (1).
    fn along(&self, axis: usize, step: usize, f: impl Fn(f32, f32, f32) -> f32) -> Field {
        let (w, h) = (self.w, self.h);
        let mut out = vec![0.0f32; w * h];
        if axis == 0 {
            let step = step % h;
            for (y, o) in out.chunks_exact_mut(w).enumerate() {
                let (a, b) = (self.row((y + h - step) % h), self.row((y + step) % h));
                for (((o, a), b), c) in o.iter_mut().zip(a).zip(b).zip(self.row(y)) {
                    *o = f(*a, *b, *c);
                }
            }
        } else {
            let step = step % w;
            for (y, o) in out.chunks_exact_mut(w).enumerate() {
                let r = self.row(y);
                // The middle of the row needs no wrapping.
                if 2 * step < w {
                    let mid = o[step..w - step].iter_mut();
                    for (((o, a), b), c) in mid.zip(r).zip(&r[2 * step..]).zip(&r[step..]) {
                        *o = f(*a, *b, *c);
                    }
                    for x in (0..step).chain(w - step..w) {
                        o[x] = f(r[(x + w - step) % w], r[(x + step) % w], r[x]);
                    }
                } else {
                    for x in 0..w {
                        o[x] = f(r[(x + w - step) % w], r[(x + step) % w], r[x]);
                    }
                }
            }
        }
        Field { w, h, v: out }
    }

    /// `_blur`.
    fn blur(&self, levels: u32) -> Field {
        let mut f = self.smooth(0, 1).smooth(1, 1);
        for level in 1..levels {
            let step = 1usize << level;
            f = f.smooth(0, step).smooth(1, step);
        }
        f
    }

    fn smooth(&self, axis: usize, step: usize) -> Field {
        self.along(axis, step, |a, b, c| (a + b + c + c) * 0.25)
    }

    fn zip(&self, o: &Field, f: impl Fn(f32, f32) -> f32) -> Field {
        let v = self.v.iter().zip(&o.v).map(|(a, b)| f(*a, *b)).collect();
        Field {
            w: self.w,
            h: self.h,
            v,
        }
    }
}

/// `np.clip(np.rint(x), 0, 255)` as a byte.
fn byte(x: f32) -> u8 {
    x.round_ties_even().clamp(0.0, 255.0) as u8
}

/// The normal and the material map of the RGBA picture `rgba`, each as
/// large, top row first.
pub fn generate(rgba: &[u8], w: usize, h: usize) -> (Vec<u8>, Vec<u8>) {
    if w == 0 || h == 0 {
        return (Vec::new(), Vec::new());
    }
    let texels = || rgba.chunks_exact(4);
    // Rec. 709 luminance in whole numbers.
    let whole = |p: &[u8]| 54 * i64::from(p[0]) + 183 * i64::from(p[1]) + 19 * i64::from(p[2]);
    let mut lum = Field {
        w,
        h,
        v: texels()
            .map(|p| whole(p) as f32 / (256.0f32 * 255.0))
            .collect(),
    };
    if texels().any(|p| p[3] != 255) {
        // What lies under transparent texels is arbitrary: faded to the
        // visible part's mean, so it reads as flat.
        let weight: i64 = texels().map(|p| i64::from(p[3])).sum();
        let sum: i64 = texels().map(|p| whole(p) * i64::from(p[3])).sum();
        let mean = if weight != 0 {
            sum as f64 / (weight as f64 * 256.0 * 255.0)
        } else {
            0.5
        } as f32;
        for (l, p) in lum.v.iter_mut().zip(texels()) {
            let cover = f32::from(p[3]) / 255.0;
            *l = *l * cover + mean * (1.0 - cover);
        }
    }
    let soft = lum.blur(1);
    let broad = lum.blur(5);
    drop(lum);
    let raw = broad.zip(&soft, |broad, soft| {
        (1.0 - DETAIL) * broad + DETAIL * (0.5 + (soft - broad) * 2.0)
    });
    let low = raw.v.iter().copied().fold(f32::INFINITY, f32::min);
    let high = raw.v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let scale = (1.0 / (f64::from(high) - f64::from(low)).max(MIN_HEIGHT_RANGE)) as f32;
    let mut height = raw;
    for v in &mut height.v {
        *v = (1.0 - (high - *v) * scale).clamp(0.0, 1.0);
    }
    let slope_x = height.along(1, 1, |a, b, _| (b - a) * 0.5).smooth(0, 1);
    let slope_y = height.along(0, 1, |a, b, _| (b - a) * 0.5).smooth(1, 1);
    let mut normal = vec![0u8; w * h * 4];
    let slopes = slope_x.v.iter().zip(&slope_y.v).zip(&height.v);
    for (o, ((sx, sy), z)) in normal.chunks_exact_mut(4).zip(slopes) {
        let (nx, ny) = (-*sx * SLOPE_SCALE, *sy * SLOPE_SCALE);
        let inverse = 1.0 / (nx * nx + ny * ny + 1.0).sqrt();
        for (o, c) in o.iter_mut().zip([nx * inverse, ny * inverse, inverse]) {
            *o = byte(c * 127.0 + 128.0);
        }
        o[3] = byte(z * 255.0);
    }
    drop((slope_x, slope_y));
    let around = height.blur(4);
    let darker = broad.zip(&soft, |broad, soft| broad - soft);
    let mut busy = Field {
        w,
        h,
        v: darker.v.iter().map(|d| d.abs()).collect(),
    };
    busy = busy.blur(3);
    let mut material = vec![0u8; w * h * 4];
    let from = around.v.iter().zip(&height.v).zip(&darker.v).zip(&busy.v);
    for (o, (((around, z), darker), busy)) in material.chunks_exact_mut(4).zip(from) {
        let cavity = ((around - z) * 3.0).clamp(0.0, 1.0);
        let swing = (darker * 3.0 + busy * 2.0).clamp(-1.0, 1.0);
        let rough = (ROUGHNESS_BASE + ROUGHNESS_RANGE * swing).clamp(0.04, 1.0);
        o[0] = byte((1.0 - cavity).clamp(0.0, 1.0) * 255.0);
        o[1] = byte(rough * 255.0);
        o[3] = 255;
    }
    (normal, material)
}

/// `cache_key(image_bytes)`.
pub fn cache_key(image: &[u8]) -> String {
    let mut d = fio_sim::sha256::Sha256::new();
    d.update(b"fio-material-maps\0");
    d.update(format!("{VERSION}\0{PARAMS}\0").as_bytes());
    let mut inner = fio_sim::sha256::Sha256::new();
    inner.update(image);
    d.update(&inner.digest());
    d.hexdigest()
}

/// `cache_dir`: `$FIO_MATERIAL_CACHE`, else `cache/materials` in Fio's
/// per-user data folder.
pub fn cache_dir() -> PathBuf {
    match std::env::var_os("FIO_MATERIAL_CACHE") {
        Some(d) if !d.is_empty() => d.into(),
        _ => crate::settings::user_data_dir()
            .join("cache")
            .join("materials"),
    }
}

/// `_atomic_write` of a PNG, compressed little (it is read far more often
/// than it is written).
fn write_png(path: &Path, rgba: &[u8], w: u32, h: u32) -> Option<()> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::ImageEncoder;
    let mut out = Vec::new();
    PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive)
        .write_image(rgba, w, h, image::ExtendedColorType::Rgba8)
        .ok()?;
    std::fs::create_dir_all(path.parent()?).ok()?;
    let temp = path.with_extension(format!("png.{}.tmp", std::process::id()));
    let done = std::fs::write(&temp, out)
        .and_then(|()| std::fs::rename(&temp, path))
        .is_ok();
    if !done {
        let _ = std::fs::remove_file(&temp);
    }
    done.then_some(())
}

/// `ensure_cached` and the decode after it: the maps of the image file
/// `image`, from the cache in `folder` or made now and kept there. None for
/// a file that is no image. A cache that cannot be written costs only the
/// making of them again.
pub fn maps_of(image: &[u8], folder: &Path) -> Option<crate::hd_material::Maps> {
    let key = cache_key(image);
    let paths = ["n", "m"].map(|s| folder.join(format!("{key}_{s}.png")));
    if let [Ok(n), Ok(m)] = [&paths[0], &paths[1]].map(std::fs::read) {
        if let Some(maps) = crate::hd_material::decode_maps(&n, None, &m) {
            // Used now: the cache's size cap drops the longest unused first.
            for p in &paths {
                if let Ok(f) = std::fs::File::options().append(true).open(p) {
                    let _ = f.set_modified(std::time::SystemTime::now());
                }
            }
            return Some(maps);
        }
    }
    let _large = fio_sim::pictures::one_at_a_time(&[image]);
    let rgba = fio_sim::pictures::load(image).ok()?.into_rgba8();
    let (w, h) = rgba.dimensions();
    let (normal, material) = generate(rgba.as_raw(), w as usize, h as usize);
    drop(rgba);
    let _ = write_png(&paths[0], &normal, w, h);
    let _ = write_png(&paths[1], &material, w, h);
    crate::hd_material::maps_from(
        image::RgbaImage::from_raw(w, h, normal)?,
        image::RgbaImage::from_raw(w, h, material)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_json::Value;

    fn fixture() -> Value {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/diff/fixtures/materials/generated.json");
        fio_json::parse(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    /// The emitter's `picture`.
    fn picture(w: usize, h: usize, seed: u32, kind: i64) -> Vec<u8> {
        let mut state = seed;
        let mut out = Vec::new();
        for y in 0..h {
            for x in 0..w {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = state >> 24;
                if kind == 2 {
                    out.extend([90, 120, 30, 255]);
                    continue;
                }
                let base: u32 = if (x / 8 + y / 8) % 2 != 0 { 180 } else { 60 };
                let alpha = match kind {
                    0 => 255,
                    3 => 0,
                    _ => (state >> 16) & 255,
                };
                let c = [
                    (base + noise / 8).min(255),
                    (base / 2 + noise / 4).min(255),
                    noise,
                    alpha,
                ];
                out.extend(c.map(|v| v as u8));
            }
        }
        out
    }

    #[test]
    fn generates_the_bytes_python_does() {
        let f = fixture();
        let cases = f.get("cases").and_then(Value::as_array).unwrap();
        assert!(cases.len() >= 7);
        for c in cases {
            let n = |k: &str| c.get(k).and_then(Value::as_f64).unwrap() as usize;
            let rgba = picture(n("width"), n("height"), n("seed") as u32, n("kind") as i64);
            let (normal, material) = generate(&rgba, n("width"), n("height"));
            for (k, got) in [("normal", &normal), ("material", &material)] {
                let first: Vec<u8> = c
                    .get(&format!("{k}_first"))
                    .and_then(Value::as_array)
                    .unwrap()
                    .iter()
                    .map(|v| v.as_f64().unwrap() as u8)
                    .collect();
                assert_eq!(got[..first.len()], first[..], "{k} {c:?}");
                assert_eq!(
                    fio_sim::sha256::sha256_hex(got),
                    c.get(k).and_then(Value::as_str).unwrap(),
                    "{k} {c:?}"
                );
            }
        }
    }

    #[test]
    fn the_cache_is_shared_with_python() {
        for k in fixture().get("keys").and_then(Value::as_array).unwrap() {
            let [Value::Str(text), Value::Str(key)] = k.as_array().unwrap().as_slice() else {
                panic!("a pair of strings");
            };
            assert_eq!(cache_key(text.as_bytes()), key.to_string());
        }
    }

    #[test]
    fn maps_are_made_once_and_read_after() {
        let dir = std::env::temp_dir().join(format!("fio-material-gen-{}", std::process::id()));
        let img = image::RgbaImage::from_raw(64, 64, picture(64, 64, 1, 0)).unwrap();
        let mut file = std::io::Cursor::new(Vec::new());
        img.write_to(&mut file, image::ImageFormat::Png).unwrap();
        let file = file.into_inner();
        let made = maps_of(&file, &dir).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let read = maps_of(&file, &dir).unwrap();
        assert!(made.normal == read.normal && made.material == read.material);
        assert!(maps_of(b"no image", &dir).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
