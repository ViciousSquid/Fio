//! A terrain's baked paint (`texture_paint`): `Terrain.
//! _decode_texture_paint`, `_resample_paint`, and the smaller levels the
//! renderer samples (`TerrainGL._paint_mip`).
//!
//! A chunk's paint is [`SIDE`] texels a side, `[ix][iz]`, RGBA8, saved as
//! base64 of its zlib stream. Stamps (`paint_stamps`) are the terrain
//! editor's (`stamps.rs`): what they baked is already in the saved paint. A
//! map from before [`SIDE`] was the resolution has its paint resampled.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use fio_json::{Map, Value};

/// `Terrain.TERRAIN_PAINT_RESOLUTION`.
pub const SIDE: usize = 256;
/// `Terrain.LEGACY_PAINT_RESOLUTION`: the side of paint that names none.
const LEGACY_SIDE: usize = 128;
/// `Terrain.MAX_PAINT_CHUNKS`.
const MAX_TILES: usize = 4096;
/// `TerrainGL.PAINT_MIP_LEVELS`: levels below the first.
pub const MIP_LEVELS: usize = 3;

/// One chunk's paint.
#[derive(Debug)]
pub struct Tile {
    /// What it was decoded from, or last saved as: the same text is the
    /// same paint. 0: painted, and not saved yet.
    source: AtomicU64,
    /// [`SIDE`]² RGBA8 texels, then each smaller level's.
    pub rgba: Vec<u8>,
}

impl PartialEq for Tile {
    fn eq(&self, other: &Tile) -> bool {
        self.rgba == other.rgba
    }
}

/// What names a tile's saved text.
fn text_hash(side: usize, text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    (side, text).hash(&mut h);
    h.finish().max(1)
}

impl Tile {
    /// A tile just painted, from its [`SIDE`]² texels.
    pub(super) fn live(texels: Vec<u8>) -> Tile {
        Tile {
            source: AtomicU64::new(0),
            rgba: with_levels(texels),
        }
    }

    /// It is in the map as `text` now: read back, it is this tile.
    pub(super) fn saved_as(&self, text: &str) {
        self.source.store(text_hash(SIDE, text), Ordering::Relaxed);
    }
}

/// A terrain's painted chunks.
#[derive(Clone, Debug, Default)]
pub struct Paint {
    pub tiles: HashMap<(i64, i64), Arc<Tile>>,
}

impl Paint {
    /// `_restore_texture_paint(data)`: the paint of a terrain's record.
    /// Tiles `held` already has (an edit leaves most as they are) are kept,
    /// not decoded again; the others decode on every core.
    pub fn from_dict(data: &Map, held: Option<&Paint>) -> Paint {
        Paint::entries(data, "texture_paint", held)
    }

    /// [`Paint::from_dict`] of the tiles kept as `key` (`texture_paint_base`
    /// is what no stamp made).
    pub(super) fn entries(data: &Map, key: &str, held: Option<&Paint>) -> Paint {
        let Some(entries) = data.get(key).and_then(Value::as_array) else {
            return Paint::default();
        };
        let side = match data.get("texture_paint_resolution") {
            None => LEGACY_SIDE,
            Some(v) => fio_format::pycompat::py_int(v)
                .ok()
                .and_then(|i| usize::try_from(i).ok())
                .filter(|s| (1..=4096).contains(s))
                .unwrap_or(LEGACY_SIDE),
        };
        let entries: Vec<((i64, i64), &str)> = entries
            .iter()
            .filter_map(Value::as_object)
            .filter_map(|e| {
                let c = e.get("coord")?.as_array().filter(|c| c.len() == 2)?;
                let at = |v: &Value| match super::chunk_index(Some(v), i64::MAX) {
                    i64::MAX => None,
                    i => Some(i),
                };
                let text = e.get("data")?.as_str().filter(|t| !t.is_empty())?;
                Some(((at(&c[0])?, at(&c[1])?), text))
            })
            .collect();
        let decoded = fio_par::map(&entries, 2, |(coord, text)| {
            let source = text_hash(side, text);
            if let Some(t) = held.and_then(|p| p.tiles.get(coord)) {
                if t.source.load(Ordering::Relaxed) == source {
                    return Some(t.clone());
                }
            }
            Some(Arc::new(Tile {
                source: AtomicU64::new(source),
                rgba: decode(text, side)?,
            }))
        });
        let mut tiles = HashMap::new();
        for ((coord, _), tile) in entries.iter().zip(decoded) {
            if !tiles.contains_key(coord) && tiles.len() >= MAX_TILES {
                break;
            }
            if let Some(tile) = tile {
                tiles.insert(*coord, tile);
            }
        }
        Paint { tiles }
    }
}

/// A saved tile's texels at [`SIDE`], with its smaller levels.
fn decode(text: &str, side: usize) -> Option<Vec<u8>> {
    let packed = fio_format::gltf::base64_decode(text).ok()?;
    let expected = side * side * 4;
    let raw =
        miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&packed, expected + 1).ok()?;
    if raw.len() != expected {
        return None;
    }
    Some(with_levels(if side == SIDE {
        raw
    } else {
        resample(&raw, side)
    }))
}

/// A tile's texels with its smaller levels after them.
fn with_levels(mut rgba: Vec<u8>) -> Vec<u8> {
    let mut from = 0;
    let mut n = SIDE;
    for _ in 0..MIP_LEVELS {
        let next = mip(&rgba[from..], n);
        from = rgba.len();
        rgba.extend(next);
        n /= 2;
    }
    rgba
}

/// `_resample_paint(paint, SIDE)`: bilinear, colour weighted by alpha.
fn resample(src: &[u8], n: usize) -> Vec<u8> {
    let at: Vec<(usize, usize, f32)> = (0..SIDE)
        .map(|i| {
            let a = (i as f32 + 0.5) * (n as f64 / SIDE as f64) as f32 - 0.5;
            let i0 = (a.floor() as i64).clamp(0, n as i64 - 1) as usize;
            // Python takes `a`'s own fraction here, which half fades the
            // outermost texels of a tile.
            (i0, (i0 + 1).min(n - 1), (a - i0 as f32).clamp(0.0, 1.0))
        })
        .collect();
    let texel = |i: usize, k: usize| -> [f32; 4] {
        let t = &src[(i * n + k) * 4..][..4];
        let a = t[3] as f32;
        let c = |v: u8| v as f32 * (a / 255.0);
        [c(t[0]), c(t[1]), c(t[2]), a]
    };
    let mut out = vec![0u8; SIDE * SIDE * 4];
    for (i, &(i0, i1, fi)) in at.iter().enumerate() {
        for (k, &(k0, k1, fk)) in at.iter().enumerate() {
            let row = |k: usize| {
                let (a, b) = (texel(i0, k), texel(i1, k));
                std::array::from_fn::<f32, 4, _>(|c| a[c] * (1.0 - fi) + b[c] * fi)
            };
            let (a, b) = (row(k0), row(k1));
            let mut t: [f32; 4] = std::array::from_fn(|c| a[c] * (1.0 - fk) + b[c] * fk);
            if t[3] > 1e-3 {
                for c in 0..3 {
                    t[c] = t[c] * 255.0 / t[3];
                }
            }
            let mut b = t.map(|v| (v + 0.5).clamp(0.0, 255.0) as u8);
            if b[3] == 0 {
                b = [0; 4];
            }
            out[(i * SIDE + k) * 4..][..4].copy_from_slice(&b);
        }
    }
    out
}

/// `TerrainGL._paint_mip(paint)`: half the side, colour weighted by alpha.
fn mip(src: &[u8], side: usize) -> Vec<u8> {
    let n = side / 2;
    let mut out = vec![0u8; n * n * 4];
    for i in 0..n {
        for k in 0..n {
            let t = |di: usize, dk: usize| &src[((2 * i + di) * side + 2 * k + dk) * 4..][..4];
            let block = [t(0, 0), t(0, 1), t(1, 0), t(1, 1)];
            let weight: u32 = block.iter().map(|t| t[3] as u32).sum();
            let div = weight.max(1);
            let o = &mut out[(i * n + k) * 4..][..4];
            for c in 0..3 {
                let total: u32 = block.iter().map(|t| t[c] as u32 * t[3] as u32).sum();
                o[c] = ((2 * total + div) / (2 * div)) as u8;
            }
            o[3] = ((weight + 2) >> 2) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_takes_its_colour_from_what_is_painted() {
        // One opaque red texel of four: a quarter covered, still red.
        let mut src = vec![0u8; 16];
        src[..4].copy_from_slice(&[200, 10, 3, 255]);
        assert_eq!(mip(&src, 2), [200, 10, 3, 64]);
        assert_eq!(mip(&[0; 16], 2), [0; 4]);
    }

    #[test]
    fn older_paint_is_resampled_without_darkening_its_edge() {
        // Half painted white, half bare, 2 x 2.
        let mut src = vec![0u8; 16];
        src[..8].copy_from_slice(&[255; 8]);
        let out = resample(&src, 2);
        for t in out.chunks(4).filter(|t| t[3] > 0) {
            assert_eq!(&t[..3], [255; 3], "colour stays white where it fades");
        }
        assert_eq!(out[3], 255);
        assert_eq!(out[out.len() - 1], 0);
    }
}
