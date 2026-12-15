//! Brush textures for the renderer: a face's texture name to a layer of a
//! texture array, decoded once per name per session.
//!
//! Textures are grouped by size: each goes into the array of its size class
//! ([`BUCKETS`], 64 to 2048 pixels square, the power of two nearest its
//! larger side), so a 1024 px texture keeps its detail and a 128 px one
//! costs a 128 px layer. Most shipped textures are already a power-of-two
//! square and are stored as they are. A texture keeps its own pixel size
//! for the UV maths (natural scale), so the square layer never moves its
//! placement. The world still draws in one call: the vertex carries the
//! texture id (bucket in the high bits, layer in the low 16) and the shader
//! picks the array.
//!
//! Names resolve as Python's `load_texture` does, under `assets/textures`
//! (loose files or `.fiopak` archives). A name that does not load is white,
//! as Python's 1 x 1 fallback.
//!
//! A map's textures are decoded together before its brushes are built
//! ([`Textures::preload`]): read in turn, then inflated, decoded, scaled
//! and mip-mapped on every core. Later ones (an edit naming a new texture) load
//! on first use. The table is append-only and journalled by `uploaded`: the
//! renderer uploads only the layers added since the last frame.

use std::collections::{BTreeSet, HashMap};

/// The size classes, in pixels (one texture array each).
pub const BUCKETS: [u32; 6] = [64, 128, 256, 512, 1024, 2048];
/// Layers one bucket's array may hold (wgpu's default array-layer limit).
pub const MAX_LAYERS: u32 = 256;

/// The texture id of `layer` in `bucket`.
pub fn texture_id(bucket: usize, layer: u32) -> u32 {
    ((bucket as u32) << 16) | layer
}

/// Mip levels of a `side` x `side` layer (down to 1 x 1).
pub fn mips_of(side: u32) -> u32 {
    32 - side.leading_zeros()
}

/// One decoded texture.
pub struct Layer {
    pub bucket: usize,
    /// Its layer in its bucket's array.
    pub index: u32,
    /// Each mip level's RGBA8 pixels, level 0 first (emptied once uploaded).
    pub mips: Vec<Vec<u8>>,
}

pub struct Textures {
    assets: fio_sim::assets::Assets,
    /// Texture name (as the face names it) -> texture id.
    by_name: HashMap<String, u32>,
    /// Project-relative image path (a sprite's) -> texture id, or None when
    /// it does not load.
    by_path: HashMap<String, Option<u32>>,
    /// Texture id -> source pixel size (`_texture_pixel_size`).
    sizes: HashMap<u32, (u32, u32)>,
    /// Layers per bucket so far.
    counts: [u32; BUCKETS.len()],
    /// Every layer, in the order added.
    pub layers: Vec<Layer>,
    /// Layers `..uploaded` are on the GPU.
    pub uploaded: usize,
}

/// The white layer (id 0). Python draws a texture that does not load white
/// (its 1 x 1 fallback), and an untextured brush is its colour on white.
pub const MISSING: u32 = 0;

/// A decoded texture before it has a layer.
struct Decoded {
    bucket: usize,
    mips: Vec<Vec<u8>>,
    size: (u32, u32),
}

impl Textures {
    pub fn new(root: &std::path::Path) -> Textures {
        let mut t = Textures {
            assets: fio_sim::assets::Assets::new(root),
            by_name: HashMap::new(),
            by_path: HashMap::new(),
            sizes: HashMap::new(),
            counts: [0; BUCKETS.len()],
            layers: Vec::new(),
            uploaded: 0,
        };
        let side = BUCKETS[0];
        let white = Decoded { bucket: 0, mips: mip_chain(vec![255; (side * side * 4) as usize], side), size: crate::mapview::UNLOADED_SIZE };
        t.push(white);
        t
    }

    /// `(texture id, source pixel size)` of texture `name`, loading it on
    /// first use.
    pub fn resolve(&mut self, name: &str) -> (u32, (u32, u32)) {
        let id = match self.by_name.get(name) {
            Some(&id) => id,
            None => {
                let decoded = self.read(name).and_then(|b| decode(&b));
                self.add(name, decoded)
            }
        };
        (id, self.sizes[&id])
    }

    /// The texture of the image at project-relative `path` (a sprite's,
    /// `assets/sprites/light.png`), loading it on first use; None when it
    /// does not load (Python draws such a sprite nowhere, not white).
    pub fn resolve_path(&mut self, path: &str) -> Option<u32> {
        if let Some(&id) = self.by_path.get(path) {
            return id;
        }
        let id = match self.assets.bytes(path).and_then(|b| decode(&b)) {
            Some(d) if self.counts[d.bucket] < MAX_LAYERS => Some(self.push(d)),
            _ => None,
        };
        self.by_path.insert(path.to_string(), id);
        id
    }

    /// Decode every one of `names` not loaded yet, on every core.
    pub fn preload<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        let todo: Vec<&str> = names
            .into_iter()
            .filter(|n| !self.by_name.contains_key(*n))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if todo.is_empty() {
            return;
        }
        // Reading shares the open archives (in turn); inflating, checking
        // and decoding are independent (on every core).
        let raw: Vec<_> = todo
            .iter()
            .map(|n| asset_path(n).and_then(|p| self.assets.bytes_deferred(&p)))
            .collect();
        let decoded = decode_all(raw);
        for (name, d) in todo.into_iter().zip(decoded) {
            self.add(name, d);
        }
    }

    /// [`Textures::resolve_path`] for many images at once (a map's sprites),
    /// decoded on every core; later calls for them are lookups.
    pub fn preload_paths<'a>(&mut self, paths: impl IntoIterator<Item = &'a str>) {
        let todo: Vec<&str> = paths
            .into_iter()
            .filter(|p| !self.by_path.contains_key(*p))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if todo.is_empty() {
            return;
        }
        let raw: Vec<_> = todo.iter().map(|p| self.assets.bytes_deferred(p)).collect();
        let decoded = decode_all(raw);
        for (path, d) in todo.into_iter().zip(decoded) {
            let id = match d {
                Some(d) if self.counts[d.bucket] < MAX_LAYERS => Some(self.push(d)),
                _ => None,
            };
            self.by_path.insert(path.to_string(), id);
        }
    }

    /// The texture of a name already loaded (`resolve` without loading):
    /// what the brushes look up once [`Textures::preload`] has run.
    pub fn lookup(&self, name: &str) -> Option<(u32, (u32, u32))> {
        let id = *self.by_name.get(name)?;
        Some((id, self.sizes[&id]))
    }

    fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        self.assets.bytes(&asset_path(name)?)
    }

    fn add(&mut self, name: &str, d: Option<Decoded>) -> u32 {
        let id = match d {
            Some(d) if self.counts[d.bucket] < MAX_LAYERS => self.push(d),
            _ => MISSING,
        };
        self.by_name.insert(name.to_string(), id);
        id
    }

    fn push(&mut self, d: Decoded) -> u32 {
        let index = self.counts[d.bucket];
        self.counts[d.bucket] += 1;
        let id = texture_id(d.bucket, index);
        self.layers.push(Layer { bucket: d.bucket, index, mips: d.mips });
        self.sizes.insert(id, d.size);
        id
    }
}

/// Inflate and decode `raw` (None stays None) on every core, in order.
fn decode_all(raw: Vec<Option<fio_sim::assets::Deferred>>) -> Vec<Option<Decoded>> {
    crate::par::map_owned(raw, 2, |r| r.and_then(|r| r.finish()).and_then(|b| decode(&b)))
}

/// The bucket of a `w` x `h` texture: the power of two nearest its larger
/// side, within [`BUCKETS`].
pub fn bucket_of(w: u32, h: u32) -> usize {
    let side = w.max(h).max(1) as f64;
    let exp = side.log2().round() as i32;
    let first = BUCKETS[0].trailing_zeros() as i32;
    (exp - first).clamp(0, BUCKETS.len() as i32 - 1) as usize
}

/// Decode one image into its bucket's square, with mips.
fn decode(bytes: &[u8]) -> Option<Decoded> {
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let size = img.dimensions();
    let bucket = bucket_of(size.0, size.1);
    let side = BUCKETS[bucket];
    let img = if size == (side, side) {
        img
    } else {
        image::imageops::resize(&img, side, side, image::imageops::FilterType::Triangle)
    };
    Some(Decoded { bucket, mips: mip_chain(img.into_raw(), side), size })
}

/// `assets/textures/<name>` for a face's texture name (leading `/`, `./`,
/// `assets/` and `textures/` dropped, backslashes as slashes).
pub fn asset_path(name: &str) -> Option<String> {
    let mut n = name.replace('\\', "/");
    loop {
        let lower = n.to_lowercase();
        let Some(p) = ["/", "./", "assets/", "textures/"].iter().find(|p| lower.starts_with(**p)) else {
            break;
        };
        n = n[p.len()..].to_string();
    }
    (!n.is_empty()).then(|| format!("assets/textures/{n}"))
}

/// Level 0 (`side` square) and each box-filtered half below it, down to
/// 1 x 1.
fn mip_chain(level0: Vec<u8>, side: u32) -> Vec<Vec<u8>> {
    let mut out = vec![level0];
    let mut side = side as usize;
    while side > 1 {
        let prev = out.last().unwrap();
        let half = side / 2;
        let mut next = vec![0u8; half * half * 4];
        for (y, row) in next.chunks_exact_mut(half * 4).enumerate() {
            let a = &prev[2 * y * side * 4..(2 * y + 1) * side * 4];
            let b = &prev[(2 * y + 1) * side * 4..(2 * y + 2) * side * 4];
            for (x, px) in row.chunks_exact_mut(4).enumerate() {
                let i = 2 * x * 4;
                for c in 0..4 {
                    let s = a[i + c] as u32 + a[i + 4 + c] as u32 + b[i + c] as u32 + b[i + 4 + c] as u32;
                    px[c] = ((s + 2) / 4) as u8;
                }
            }
        }
        out.push(next);
        side = half;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_paths() {
        assert_eq!(asset_path("Dev/256.jpg").unwrap(), "assets/textures/Dev/256.jpg");
        assert_eq!(asset_path("/assets/textures/tools/nodraw.jpg").unwrap(), "assets/textures/tools/nodraw.jpg");
        assert_eq!(asset_path("textures\\default.png").unwrap(), "assets/textures/default.png");
        assert!(asset_path("").is_none());
    }

    #[test]
    fn mips_reach_one_pixel() {
        let m = mip_chain(vec![255; 512 * 512 * 4], 512);
        assert_eq!(m.len() as u32, mips_of(512));
        assert_eq!(mips_of(512), 10);
        assert_eq!(m.last().unwrap(), &vec![255; 4]);
        // A 2 x 2 checker averages to grey.
        let m = mip_chain(vec![0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 0], 2);
        assert_eq!(m[1], vec![128, 128, 128, 128]);
    }

    #[test]
    fn buckets_are_the_nearest_power_of_two() {
        assert_eq!(BUCKETS[bucket_of(512, 512)], 512);
        assert_eq!(BUCKETS[bucket_of(384, 576)], 512);
        assert_eq!(BUCKETS[bucket_of(1254, 1254)], 1024);
        assert_eq!(BUCKETS[bucket_of(100, 96)], 128);
        assert_eq!(BUCKETS[bucket_of(1, 1)], 64);
        assert_eq!(BUCKETS[bucket_of(8192, 8192)], 2048);
        assert_eq!(texture_id(3, 7), 3 << 16 | 7);
    }

    #[test]
    fn preload_matches_lazy_loading() {
        let root = std::path::PathBuf::from(format!("{}/../../..", env!("CARGO_MANIFEST_DIR")));
        let names = ["Dev/256.jpg", "tools/nodraw.jpg", "default.png", "no/such.png", "Dev/256.jpg"];
        let mut a = Textures::new(&root);
        a.preload(names);
        let mut b = Textures::new(&root);
        for n in names {
            let (ia, sa) = a.resolve(n);
            let (ib, sb) = b.resolve(n);
            assert_eq!(sa, sb, "{n}");
            assert_eq!(ia == MISSING, ib == MISSING, "{n}");
        }
        assert_eq!(a.resolve("no/such.png"), (MISSING, crate::mapview::UNLOADED_SIZE));
        assert_eq!(a.resolve("Dev/256.jpg").1, (256, 256));
        assert_eq!(a.layers.len(), b.layers.len());
    }
}
