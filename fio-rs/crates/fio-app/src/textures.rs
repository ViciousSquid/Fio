//! Brush textures for the renderer: a face's texture name to a layer of one
//! texture array, decoded once per name per session.
//!
//! Every texture becomes one `LAYER` x `LAYER` RGBA8 layer with its own
//! mip chain, so the whole world draws in one call (the vertex carries the
//! layer). A texture keeps its own pixel size for the UV maths (natural
//! scale), so a non-square or larger texture only loses detail, never
//! placement. Names resolve as Python's `_resolve_face_texture` does, under
//! `assets/textures` (loose files or `.fiopak` archives). A name that does
//! not load draws the missing-texture layer.
//!
//! The table is append-only and journalled by `uploaded`: the renderer
//! uploads only the layers added since the last frame.

use std::collections::HashMap;

/// Side of one layer, in pixels.
pub const LAYER: u32 = 512;
/// Mip levels of a layer (512 .. 1).
pub const MIPS: u32 = 10;
/// Layers the array holds; a map using more draws the rest as missing.
pub const MAX_LAYERS: u32 = 256;

/// One decoded texture.
pub struct Layer {
    /// Each mip level's RGBA8 pixels, level 0 first.
    pub mips: Vec<Vec<u8>>,
}

pub struct Textures {
    assets: fio_sim::assets::Assets,
    /// Texture name (as the face names it) -> layer.
    by_name: HashMap<String, u32>,
    /// Each layer's source pixel size (`_texture_pixel_size`).
    pub sizes: Vec<(u32, u32)>,
    pub layers: Vec<Layer>,
    /// Layers `..uploaded` are on the GPU.
    pub uploaded: usize,
}

/// Layer 0: white. Python draws a texture that does not load white (its
/// 1 x 1 fallback), and an untextured brush is its colour on white.
pub const MISSING: u32 = 0;

impl Textures {
    pub fn new(root: &std::path::Path) -> Textures {
        let mut t = Textures {
            assets: fio_sim::assets::Assets::new(root),
            by_name: HashMap::new(),
            sizes: Vec::new(),
            layers: Vec::new(),
            uploaded: 0,
        };
        t.push(vec![255; (LAYER * LAYER * 4) as usize], crate::mapview::UNLOADED_SIZE);
        t
    }

    /// `(layer, source pixel size)` of texture `name`, loading it on first
    /// use.
    pub fn resolve(&mut self, name: &str) -> (u32, (u32, u32)) {
        let l = self.layer(name);
        (l, self.size(l))
    }

    /// The layer of texture `name`, loading it on first use.
    pub fn layer(&mut self, name: &str) -> u32 {
        if let Some(&l) = self.by_name.get(name) {
            return l;
        }
        let l = match self.load(name) {
            Some((rgba, size)) if (self.layers.len() as u32) < MAX_LAYERS => self.push(rgba, size),
            _ => MISSING,
        };
        self.by_name.insert(name.to_string(), l);
        l
    }

    /// The source pixel size of `layer`.
    pub fn size(&self, layer: u32) -> (u32, u32) {
        self.sizes[layer as usize]
    }

    fn push(&mut self, rgba: Vec<u8>, size: (u32, u32)) -> u32 {
        self.layers.push(Layer { mips: mip_chain(rgba) });
        self.sizes.push(size);
        (self.layers.len() - 1) as u32
    }

    /// Decode `name` and scale it to one layer.
    fn load(&mut self, name: &str) -> Option<(Vec<u8>, (u32, u32))> {
        let rel = asset_path(name)?;
        let bytes = self.assets.bytes(&rel)?;
        let img = image::load_from_memory(&bytes).ok()?.into_rgba8();
        let size = img.dimensions();
        let img = if size == (LAYER, LAYER) {
            img
        } else {
            image::imageops::resize(&img, LAYER, LAYER, image::imageops::FilterType::Triangle)
        };
        Some((img.into_raw(), size))
    }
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

/// Level 0 and each box-filtered half below it, down to 1 x 1.
fn mip_chain(level0: Vec<u8>) -> Vec<Vec<u8>> {
    let mut out = vec![level0];
    let mut side = LAYER;
    while side > 1 {
        let prev = out.last().unwrap();
        let half = side / 2;
        let mut next = vec![0u8; (half * half * 4) as usize];
        for y in 0..half {
            for x in 0..half {
                for c in 0..4 {
                    let at = |xx: u32, yy: u32| prev[((yy * side + xx) * 4 + c) as usize] as u32;
                    let s = at(2 * x, 2 * y) + at(2 * x + 1, 2 * y) + at(2 * x, 2 * y + 1) + at(2 * x + 1, 2 * y + 1);
                    next[((y * half + x) * 4 + c) as usize] = ((s + 2) / 4) as u8;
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
        let m = mip_chain(vec![255; (LAYER * LAYER * 4) as usize]);
        assert_eq!(m.len() as u32, MIPS);
        assert_eq!(m.last().unwrap(), &vec![255; 4]);
    }
}
