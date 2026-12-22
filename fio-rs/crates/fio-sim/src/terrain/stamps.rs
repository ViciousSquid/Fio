//! The Terrain Editor's paint: placed stamps (`paint_stamps`) and what they
//! bake into a terrain's painted tiles (`Terrain._bake_texture_rect`,
//! `add_paint_stamp`, `move_paint_stamps`, `merge_paint_stamps`,
//! `_compose_paint_chunk`, `_serialize_texture_paint`).
//!
//! A tile's paint is the base (what no stamp made) and every stamp over it,
//! in the order they were placed. A new stamp goes on top, so it is baked
//! onto the paint as it is; a stamp that moves or goes has its tiles
//! composed again. A texel depends on its own place alone, so tiles bake on
//! every core and come out the same on any number of them.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use fio_json::{Map, Value};
use fio_math::det;

use super::paint::{Paint, Tile, SIDE};
use super::{finite_number, Terrain};

/// `Terrain.STAMP_TILE_UNITS_PER_PIXEL`.
const UNITS_PER_PIXEL: f64 = 0.5;

/// A texture to paint with: RGBA8, `h` rows of `w`.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

/// The textures stamps name, by path.
pub type Images = HashMap<String, Option<Arc<Image>>>;

/// A placed stamp (`make_paint_stamp`).
#[derive(Clone, Debug, PartialEq)]
pub struct Stamp {
    pub id: String,
    pub texture: String,
    pub x: f64,
    pub z: f64,
    pub radius: f64,
    pub angle: f64,
    pub feather: f64,
    pub opacity: f64,
    pub tiled: bool,
}

impl Stamp {
    /// A new stamp of `texture`; `None` when it cannot be placed.
    pub fn new(
        id: String,
        texture: &str,
        [x, z]: [f64; 2],
        radius: f64,
        feather: f64,
        opacity: f64,
    ) -> Option<Stamp> {
        Stamp {
            id,
            texture: texture.replace('\\', "/").trim().to_string(),
            x,
            z,
            radius: radius.abs(),
            angle: 0.0,
            feather: feather.clamp(0.0, 1.0),
            opacity: opacity.clamp(0.0, 1.0),
            tiled: true,
        }
        .sound()
    }

    fn sound(self) -> Option<Stamp> {
        let n = [
            self.x,
            self.z,
            self.radius,
            self.angle,
            self.feather,
            self.opacity,
        ];
        let ok = !self.texture.is_empty() && self.radius > 0.0 && n.iter().all(|v| v.is_finite());
        ok.then_some(self)
    }

    /// A saved stamp record; one without an id gets `id`.
    pub fn from_value(v: &Value, id: impl FnOnce() -> String) -> Option<Stamp> {
        let m = v.as_object()?;
        let number = |key: &str, default: Option<f64>| match m.get(key) {
            None => default,
            Some(v) => fio_format::pycompat::py_float(v).ok(),
        };
        let held = match m.get("id") {
            Some(Value::Str(s)) if !s.is_empty() => Some(s.clone()),
            Some(Value::Int(i)) if *i != 0 => Some(i.to_string()),
            _ => None,
        };
        Stamp {
            id: held.unwrap_or_else(id),
            texture: m
                .get("texture")?
                .as_str()?
                .replace('\\', "/")
                .trim()
                .to_string(),
            x: number("x", None)?,
            z: number("z", None)?,
            radius: number("radius", None)?.abs(),
            angle: number("angle", Some(0.0))?,
            feather: number("feather", Some(0.25))?.clamp(0.0, 1.0),
            opacity: number("opacity", Some(1.0))?.clamp(0.0, 1.0),
            tiled: m.get("tiled").is_none_or(Value::truthy),
        }
        .sound()
    }

    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("id", Value::Str(self.id.clone()));
        m.insert("texture", Value::Str(self.texture.clone()));
        for (key, v) in [
            ("x", self.x),
            ("z", self.z),
            ("radius", self.radius),
            ("angle", self.angle),
            ("feather", self.feather),
            ("opacity", self.opacity),
        ] {
            m.insert(key, Value::Float(v));
        }
        m.insert("tiled", Value::Bool(self.tiled));
        Value::Object(m)
    }
}

/// Where a terrain's painted tiles lie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub chunk_size: f64,
    pub offset: [f64; 2],
}

impl Layout {
    pub fn of(t: &Terrain) -> Layout {
        Layout {
            chunk_size: t.chunk_size,
            offset: [t.offset_x, t.offset_z],
        }
    }

    /// `_stamp_range`: the tiles a stamp covers, `[x0, x1, z0, z1]`.
    fn range(&self, s: &Stamp) -> [i64; 4] {
        let at = |v: f64, axis: usize| ((v - self.offset[axis]) / self.chunk_size).floor() as i64;
        [
            at(s.x - s.radius, 0),
            at(s.x + s.radius, 0),
            at(s.z - s.radius, 1),
            at(s.z + s.radius, 1),
        ]
    }

    /// The tiles a stamp covers; none for one too large to bake.
    pub fn tiles(&self, s: &Stamp) -> Vec<(i64, i64)> {
        let [x0, x1, z0, z1] = self.range(s);
        let span = (x1 as i128 - x0 as i128 + 1) * (z1 as i128 - z0 as i128 + 1);
        if span > super::MAX_BOUNDED_CHUNKS as i128 {
            return Vec::new();
        }
        (x0..=x1)
            .flat_map(|x| (z0..=z1).map(move |z| (x, z)))
            .collect()
    }

    fn covers(&self, s: &Stamp, (x, z): (i64, i64)) -> bool {
        let r = self.range(s);
        r[0] <= x && x <= r[1] && r[2] <= z && z <= r[3]
    }
}

/// `_tile_image`: a texture reduced (a whole-number box) until it has no
/// more pixels a unit than the paint has texels, and its pixels a unit.
fn tile_image(image: &Image, chunk_size: f64) -> (Image, f64) {
    let per_unit = 1.0 / UNITS_PER_PIXEL;
    let texels = SIDE as f64 / chunk_size;
    let factor = (per_unit / texels.max(1e-6)).round_ties_even().max(1.0) as usize;
    let factor = factor.min(image.h).min(image.w).max(1);
    if factor == 1 {
        return (image.clone(), per_unit);
    }
    let (w, h) = (image.w / factor, image.h / factor);
    let mut rgba = Vec::with_capacity(w * h * 4);
    let n = (factor * factor) as f32;
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let mut sum = 0u32;
                for j in 0..factor {
                    for i in 0..factor {
                        let at = (y * factor + j) * image.w + x * factor + i;
                        sum += image.rgba[at * 4 + c] as u32;
                    }
                }
                rgba.push((sum as f32 / n + 0.5).clamp(0.0, 255.0) as u8);
            }
        }
    }
    (Image { w, h, rgba }, per_unit / factor as f64)
}

/// A stamp ready to bake.
struct Brush<'a> {
    stamp: &'a Stamp,
    image: Arc<Image>,
    per_unit: f64,
}

/// Each stamp's image as its tiles take it, made once per texture.
struct Brushes<'a> {
    images: &'a Images,
    chunk_size: f64,
    made: HashMap<(&'a str, bool), Option<(Arc<Image>, f64)>>,
}

impl<'a> Brushes<'a> {
    fn new(images: &'a Images, chunk_size: f64) -> Self {
        Brushes {
            images,
            chunk_size,
            made: HashMap::new(),
        }
    }

    fn get(&mut self, stamp: &'a Stamp) -> Option<Brush<'a>> {
        let (images, size) = (self.images, self.chunk_size);
        let made = self
            .made
            .entry((&stamp.texture, stamp.tiled))
            .or_insert_with(|| {
                let image = images.get(&stamp.texture)?.as_ref()?;
                if image.w == 0 || image.h == 0 {
                    return None;
                }
                Some(if stamp.tiled {
                    let (image, per_unit) = tile_image(image, size);
                    (Arc::new(image), per_unit)
                } else {
                    (image.clone(), 1.0)
                })
            });
        let (image, per_unit) = made.clone()?;
        Some(Brush {
            stamp,
            image,
            per_unit,
        })
    }
}

fn mixed(image: &Image, at: [(usize, usize); 4], fx: f32, fy: f32) -> [f32; 4] {
    let px = |(y, x): (usize, usize), c: usize| image.rgba[(y * image.w + x) * 4 + c] as f32;
    std::array::from_fn(|c| {
        let top = px(at[0], c) * (1.0 - fx) + px(at[1], c) * fx;
        let bottom = px(at[2], c) * (1.0 - fx) + px(at[3], c) * fx;
        top * (1.0 - fy) + bottom * fy
    })
}

/// `_sample_paint_image`: one copy of the image over the stamp, 0..255.
fn sample_once(image: &Image, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (image.w - 1, image.h - 1);
    let px = u.clamp(0.0, 1.0) * w as f32;
    let py = (1.0 - v.clamp(0.0, 1.0)) * h as f32;
    let (x0, y0) = (px.floor(), py.floor());
    let (x, y) = (x0 as usize, y0 as usize);
    let (x1, y1) = ((x + 1).min(w), (y + 1).min(h));
    let at = [(y, x), (y, x1), (y1, x), (y1, x1)];
    mixed(image, at, px - x0, py - y0).map(|c| c / 255.0 * 255.0)
}

/// `_sample_tiled_image`: the image repeating, at pixel `(px, py)`.
fn sample_tiled(image: &Image, px: f32, py: f32) -> [f32; 4] {
    let (px, py) = (px - 0.5, py - 0.5);
    let (x0, y0) = (px.floor(), py.floor());
    let x = (x0 as i64).rem_euclid(image.w as i64) as usize;
    let y = (y0 as i64).rem_euclid(image.h as i64) as usize;
    let (x1, y1) = ((x + 1) % image.w, (y + 1) % image.h);
    let at = [(y, x), (y, x1), (y1, x), (y1, x1)];
    mixed(image, at, px - x0, py - y0).map(|c| c / 255.0 * 255.0)
}

/// `_sample_tiled_grid`'s picks along one axis: the pixel, the next, and how
/// far between; and whether every one sits on its pixel.
fn grid_axis(at: impl Iterator<Item = f32>, n: usize) -> (Vec<(usize, usize, f32)>, bool) {
    let picks: Vec<(usize, usize, f32)> = at
        .map(|p| {
            let p = p as f64 - 0.5;
            let f0 = (p + 1e-4).floor();
            let i = (f0 as i64).rem_euclid(n as i64) as usize;
            (i, (i + 1) % n, (p - f0) as f32)
        })
        .collect();
    let on = picks.iter().all(|p| p.2.abs() < 1e-3);
    (picks, on)
}

/// `_bake_texture_rect` of one stamp into one tile's texels (`[ix][iz]`,
/// [`SIDE`] a side). Whether anything was painted.
fn bake(rgba: &mut [u8], at: &Layout, (cx, cz): (i64, i64), b: &Brush) -> bool {
    let s = b.stamp;
    let cell = at.chunk_size / SIDE as f64;
    let min = [s.x - s.radius, s.z - s.radius];
    let max = [s.x + s.radius, s.z + s.radius];
    let corner = [
        at.offset[0] + cx as f64 * at.chunk_size,
        at.offset[1] + cz as f64 * at.chunk_size,
    ];
    let span = |k: usize| {
        let a = ((min[k] - corner[k]) / cell).floor() as i64 - 1;
        let b = ((max[k] - corner[k]) / cell).floor() as i64 + 1;
        (a.max(0), b.min(SIDE as i64 - 1))
    };
    let ((ix0, ix1), (iz0, iz1)) = (span(0), span(1));
    if ix1 < ix0 || iz1 < iz0 {
        return false;
    }
    let place = |k: usize, i: i64| corner[k] as f32 + (i as f32 + 0.5) * cell as f32;
    let centre = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5];
    let half = [
        ((max[0] - min[0]) * 0.5).max(1e-6),
        ((max[1] - min[1]) * 0.5).max(1e-6),
    ];
    let feather = (s.radius * s.feather).max(0.0);
    let inner = (1.0 - feather / half[0].min(half[1]).max(1e-6)).clamp(0.0, 1.0);
    let ramp = (1.0 / (1.0 - inner).max(1e-6)) as f32;
    let opacity = s.opacity.clamp(0.0, 1.0) as f32;
    let turned = s.angle.abs() > 1e-6;
    let (ca, sa) = (det::cos(s.angle) as f32, det::sin(s.angle) as f32);
    let per_unit = b.per_unit as f32;
    // An unturned stamp samples its image on a grid of rows and columns.
    let grid = (s.tiled && !turned).then(|| {
        let xs = grid_axis((ix0..=ix1).map(|i| place(0, i) * per_unit), b.image.w);
        let ys = grid_axis((iz0..=iz1).map(|i| -place(1, i) * per_unit), b.image.h);
        (xs.0, ys.0, xs.1 && ys.1)
    });
    let mut painted = false;
    for ix in ix0..=ix1 {
        for iz in iz0..=iz1 {
            let (wx, wz) = (place(0, ix), place(1, iz));
            let dx = (wx - centre[0] as f32) / half[0] as f32;
            let dz = (wz - centre[1] as f32) / half[1] as f32;
            let (qx, qz) = if turned {
                (dx * ca + dz * sa, -dx * sa + dz * ca)
            } else {
                (dx, dz)
            };
            let r2 = qx * qx + qz * qz;
            if r2 > 1.0 {
                continue;
            }
            let mut amount = 1.0f32;
            if feather > 0.0 {
                let edge = 1.0 - ((r2.sqrt() - inner as f32) * ramp).clamp(0.0, 1.0);
                amount = edge * edge * (3.0 - 2.0 * edge);
            }
            if opacity != 1.0 {
                amount *= opacity;
            }
            let (source, bytes) = match &grid {
                Some((xs, ys, true)) => {
                    let (x, y) = (xs[(ix - ix0) as usize].0, ys[(iz - iz0) as usize].0);
                    let t = &b.image.rgba[(y * b.image.w + x) * 4..][..4];
                    let bytes = [t[0], t[1], t[2], t[3]];
                    (bytes.map(f32::from), Some(bytes))
                }
                Some((xs, ys, false)) => {
                    let (x, x1, fx) = xs[(ix - ix0) as usize];
                    let (y, y1, fy) = ys[(iz - iz0) as usize];
                    let at = [(y, x), (y, x1), (y1, x), (y1, x1)];
                    (mixed(&b.image, at, fx, fy), None)
                }
                None if s.tiled => {
                    let tx = wx * ca + wz * sa;
                    let tz = -wx * sa + wz * ca;
                    (
                        sample_tiled(&b.image, tx * per_unit, -tz * per_unit),
                        None,
                    )
                }
                None => (
                    sample_once(&b.image, 0.5 + qx * 0.5, 0.5 + qz * 0.5),
                    None,
                ),
            };
            let alpha = source[3] * amount * (1.0f32 / 255.0);
            if alpha <= 1e-6 || alpha.is_nan() {
                continue;
            }
            painted = true;
            let i = (ix as usize * SIDE + iz as usize) * 4;
            let texel = &mut rgba[i..i + 4];
            if alpha >= 0.9999 {
                // Solid: the texture itself.
                let out = bytes.unwrap_or_else(|| {
                    let mut o = source.map(|c| (c + 0.5).clamp(0.0, 255.0) as u8);
                    o[3] = 255;
                    o
                });
                texel.copy_from_slice(&out);
                continue;
            }
            let under = texel[3] as f32 * (1.0f32 / 255.0) * (1.0 - alpha);
            let out_a = alpha + under;
            let mut out = [0u8; 4];
            for c in 0..3 {
                let v = (texel[c] as f32 * under + source[c] * alpha) / out_a.max(1e-6);
                out[c] = (v + 0.5).clamp(0.0, 255.0) as u8;
            }
            out[3] = (out_a * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            // Alpha that rounds to nothing carries no colour.
            texel.copy_from_slice(&if out[3] == 0 { [0; 4] } else { out });
        }
    }
    painted
}

/// A terrain's paint while it is edited.
pub struct PaintEdit {
    pub at: Layout,
    pub stamps: Vec<Stamp>,
    /// What is painted now: each tile the terrain's stamps and base make.
    pub paint: Paint,
    /// `texture_paint_base`, read from the record when it is first needed.
    base: Option<Paint>,
    /// Tiles whose paint is to be saved again.
    touched: BTreeSet<(i64, i64)>,
    /// The base is to be saved again (it was the paint itself).
    fresh_base: bool,
    /// From before [`SIDE`] was the resolution, or before stamps tiled:
    /// every tile is saved again.
    convert: bool,
}

impl PaintEdit {
    /// The paint of `rec`, `held` being what the view has of it decoded.
    /// `new_id` names stamps saved without an id.
    pub fn open(
        rec: &Map,
        t: &Terrain,
        held: Option<&Paint>,
        new_id: &mut dyn FnMut() -> String,
    ) -> PaintEdit {
        let at = Layout::of(t);
        let list = rec.get("paint_stamps").and_then(Value::as_array);
        let list = list.map(Vec::as_slice).unwrap_or_default();
        let stamps: Vec<Stamp> = list
            .iter()
            .filter_map(|v| Stamp::from_value(v, &mut *new_id))
            .filter(|s| !at.tiles(s).is_empty())
            .collect();
        let side = finite_number(rec.get("texture_paint_resolution"), 128.0, 1.0, 4096.0);
        let untiled = list.iter().any(|v| v.get("tiled").is_none());
        let has_paint = rec.get("texture_paint").is_some_and(Value::truthy);
        PaintEdit {
            at,
            paint: Paint::from_dict(rec, held),
            base: None,
            touched: BTreeSet::new(),
            fresh_base: stamps.is_empty() && has_paint,
            convert: (has_paint || !stamps.is_empty()) && (side != SIDE as f64 || untiled),
            stamps,
        }
    }

    /// The textures the stamps name.
    pub fn textures(&self) -> BTreeSet<String> {
        self.stamps.iter().map(|s| s.texture.clone()).collect()
    }

    fn base(&mut self, rec: &Map) {
        if self.base.is_none() {
            self.base = Some(if self.stamps.is_empty() {
                self.paint.clone()
            } else {
                Paint::entries(rec, "texture_paint_base", None)
            });
        }
    }

    /// Bring paint from before stamps tiled up to date (once): its stamps
    /// baked again from their records, the rest resampled.
    pub fn convert(&mut self, rec: &Map, images: &Images) {
        if !self.convert {
            return;
        }
        self.base(rec);
        let all: BTreeSet<_> = self.stamps.iter().flat_map(|s| self.at.tiles(s)).collect();
        self.compose(&all, images);
        self.touched.extend(self.paint.tiles.keys());
        self.fresh_base = true;
    }

    /// `add_paint_stamp`: baked on top of what is there. Whether it left a
    /// mark. The record's own base is what it was: `rec`'s paint, when this
    /// is its first stamp.
    pub fn add(&mut self, rec: &Map, stamp: Stamp, images: &Images) -> bool {
        self.base(rec);
        let tiles = self.at.tiles(&stamp);
        let mut brushes = Brushes::new(images, self.at.chunk_size);
        let Some(brush) = brushes.get(&stamp) else {
            return false;
        };
        let made = fio_par::map(&tiles, 1, |&key| {
            let mut rgba = self.texels(key);
            bake(&mut rgba, &self.at, key, &brush).then(|| Tile::live(rgba))
        });
        let mut any = false;
        for (key, tile) in tiles.into_iter().zip(made) {
            if let Some(tile) = tile {
                self.paint.tiles.insert(key, Arc::new(tile));
                self.touched.insert(key);
                any = true;
            }
        }
        if any {
            self.stamps.push(stamp);
        }
        any
    }

    fn texels(&self, key: (i64, i64)) -> Vec<u8> {
        let held = self.paint.tiles.get(&key);
        held.map_or_else(
            || vec![0; SIDE * SIDE * 4],
            |t| t.rgba[..SIDE * SIDE * 4].to_vec(),
        )
    }

    /// `_recompose_paint`: tiles made again from the base and the stamps.
    fn compose(&mut self, keys: &BTreeSet<(i64, i64)>, images: &Images) {
        let keys: Vec<(i64, i64)> = keys.iter().copied().collect();
        let mut brushes = Brushes::new(images, self.at.chunk_size);
        let brushes: Vec<Brush> = self.stamps.iter().filter_map(|s| brushes.get(s)).collect();
        let base = self.base.as_ref();
        let made = fio_par::map(&keys, 1, |&key| {
            let held = base.and_then(|b| b.tiles.get(&key));
            let mut rgba = held.map_or_else(
                || vec![0; SIDE * SIDE * 4],
                |t| t.rgba[..SIDE * SIDE * 4].to_vec(),
            );
            for b in brushes.iter().filter(|b| self.at.covers(b.stamp, key)) {
                bake(&mut rgba, &self.at, key, b);
            }
            let any = rgba.chunks_exact(4).any(|t| t[3] != 0);
            any.then(|| Tile::live(rgba))
        });
        for (key, tile) in keys.into_iter().zip(made) {
            match tile {
                Some(t) => self.paint.tiles.insert(key, Arc::new(t)),
                None => self.paint.tiles.remove(&key),
            };
            self.touched.insert(key);
        }
    }

    /// `move_paint_stamps`: each of `to` (a stamp's id and its new centre)
    /// moved, the tiles left and entered composed again. Whether any moved.
    pub fn place(&mut self, rec: &Map, to: &[(String, [f64; 2])], images: &Images) -> bool {
        self.base(rec);
        let mut keys = BTreeSet::new();
        for (id, [x, z]) in to {
            if let Some(s) = self.stamps.iter_mut().find(|s| s.id == *id) {
                if (s.x, s.z) == (*x, *z) {
                    continue;
                }
                keys.extend(self.at.tiles(s));
                (s.x, s.z) = (*x, *z);
                keys.extend(self.at.tiles(s));
            }
        }
        self.compose(&keys, images);
        !keys.is_empty()
    }

    /// Take stamps away.
    pub fn remove(&mut self, rec: &Map, ids: &[String], images: &Images) {
        self.base(rec);
        let mut keys = BTreeSet::new();
        for s in self.stamps.iter().filter(|s| ids.contains(&s.id)) {
            keys.extend(self.at.tiles(s));
        }
        self.stamps.retain(|s| !ids.contains(&s.id));
        self.compose(&keys, images);
    }

    /// `merge_paint_stamps`: stamps added, or changed under their own id;
    /// how many. The same records again change nothing.
    pub fn merge(&mut self, rec: &Map, list: Vec<Stamp>, images: &Images) -> usize {
        self.base(rec);
        let mut keys = BTreeSet::new();
        let mut changed = 0;
        for s in list {
            if self.at.tiles(&s).is_empty() {
                continue;
            }
            let held = self.stamps.iter().position(|h| h.id == s.id);
            match held {
                Some(i) if self.stamps[i] == s => continue,
                Some(i) => {
                    keys.extend(self.at.tiles(&self.stamps[i]));
                    keys.extend(self.at.tiles(&s));
                    self.stamps[i] = s;
                }
                None => {
                    keys.extend(self.at.tiles(&s));
                    self.stamps.push(s);
                }
            }
            changed += 1;
        }
        self.compose(&keys, images);
        changed
    }

    /// `paint_stamp_at`: the topmost stamp over a point.
    pub fn stamp_at(&self, x: f64, z: f64) -> Option<&Stamp> {
        let mut top = self.stamps.iter().rev();
        top.find(|s| det::hypot(x - s.x, z - s.z) <= s.radius)
    }

    /// Whether a save would write anything.
    pub fn is_changed(&self) -> bool {
        !self.touched.is_empty()
    }

    /// Write the paint into `rec`: only the tiles that changed are packed.
    pub fn write(&mut self, rec: &mut Map) {
        let saved = |key: &str| -> BTreeMap<(i64, i64), Value> {
            let list = rec.get(key).and_then(Value::as_array);
            let at = |e: &Value| {
                let c = e.get("coord")?.as_array()?;
                Some((c.first()?.as_i64()?, c.get(1)?.as_i64()?))
            };
            list.into_iter()
                .flatten()
                .filter_map(|e| Some((at(e)?, e.clone())))
                .collect()
        };
        let mut out = saved("texture_paint");
        let mut base = if !self.fresh_base {
            saved("texture_paint_base")
        } else if self.convert {
            BTreeMap::new()
        } else {
            out.clone()
        };
        if self.convert {
            out.clear();
            let held = self.base.as_ref().map(|b| pack_tiles(b, b.tiles.keys()));
            base.extend(held.into_iter().flatten());
            out.extend(pack_tiles(&self.paint, self.paint.tiles.keys()));
        } else {
            for key in &self.touched {
                out.remove(key);
            }
            out.extend(pack_tiles(&self.paint, &self.touched));
        }
        self.touched.clear();
        self.fresh_base = false;
        self.convert = false;
        // Stamps from before they were records: not this port's to drop.
        let old = rec.get("texture_stamps").cloned();
        super::edit::clear_paint(rec);
        super::edit::set_value(rec, "texture_stamps", old);
        if !out.is_empty() {
            rec.insert("texture_paint_resolution", Value::Int(SIDE as i64));
            let out = out.into_values().collect();
            rec.insert("texture_paint", Value::Array(out));
        }
        if !self.stamps.is_empty() {
            let list = self.stamps.iter().map(Stamp::to_value).collect();
            rec.insert("paint_stamps", Value::Array(list));
            if !base.is_empty() {
                let base = base.into_values().collect();
                rec.insert("texture_paint_base", Value::Array(base));
            }
        }
        super::edit::settle(rec);
    }
}

/// The saved entries of `keys`' tiles, packed on every core.
fn pack_tiles<'a>(
    paint: &Paint,
    keys: impl IntoIterator<Item = &'a (i64, i64)>,
) -> Vec<((i64, i64), Value)> {
    let live: Vec<(&(i64, i64), &Arc<Tile>)> = keys
        .into_iter()
        .filter_map(|k| Some((k, paint.tiles.get(k)?)))
        .collect();
    fio_par::map(&live, 2, |(&(x, z), tile)| {
        let texels = &tile.rgba[..SIDE * SIDE * 4];
        if texels.chunks_exact(4).all(|t| t[3] == 0) {
            return None;
        }
        let text = pack(texels);
        tile.saved_as(&text);
        let mut m = Map::new();
        m.insert("coord", Value::Array(vec![Value::Int(x), Value::Int(z)]));
        m.insert("data", Value::Str(text));
        Some(((x, z), Value::Object(m)))
    })
    .into_iter()
    .flatten()
    .collect()
}

/// Bytes as the map keeps them: base64 of their zlib stream, level 1.
pub(super) fn pack(raw: &[u8]) -> String {
    base64(&miniz_oxide::deflate::compress_to_vec_zlib(raw, 1))
}

pub(super) fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let b = |i: usize| c.get(i).copied().unwrap_or(0) as u32;
        let n = b(0) << 16 | b(1) << 8 | b(2);
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
