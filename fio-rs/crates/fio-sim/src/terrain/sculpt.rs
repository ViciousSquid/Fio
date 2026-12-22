//! Sculpt saved as tiles (`sculpt_tiles`): `Terrain._decode_sculpt_tile`.
//!
//! A record is `{'tile': [tx, tz], 'data': base64(zlib(...))}`: the tile's
//! cells' `uint16` indices (`lx << SHIFT | lz`), then their `float64`
//! offsets byte plane by byte plane, little-endian.
//!
//! And the brushes that make it: `apply_sculpt_at`, `smooth_sculpt_at`,
//! `flatten_sculpt_at` ([`dab`]), and a record's sculpt written back, only
//! the tiles a stroke touched packed again ([`write`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use fio_json::{Map, Value};

/// A terrain's sculpt: the offset of each cell that has one.
pub type Cells = HashMap<(i64, i64), f64>;

/// `Terrain.SCULPT_TILE_SHIFT`.
pub const SHIFT: u32 = 5;
/// `Terrain.MAX_SCULPT_CELL`.
pub const MAX_SCULPT_CELL: i64 = 1 << 46;

/// `_decode_sculpt_tile(entry)`: the cells `(gx, gz, offset)` of a saved
/// tile, or `None` when it is damaged. (Non-finite offsets are the caller's
/// to drop.)
///
/// Python inflates with `decompressobj`, which hands back what a truncated
/// stream held so far; here a truncated stream is damaged.
pub fn decode_tile(entry: &Value) -> Option<Vec<(i64, i64, f64)>> {
    let entry = entry.as_object()?;
    let limit = MAX_SCULPT_CELL >> SHIFT;
    let tile = entry.get("tile")?.as_array()?;
    if tile.len() != 2 {
        return None;
    }
    // `isinstance(t, int) and not isinstance(t, bool)`; a JSON integer too
    // large for i64 is past the limit anyway.
    let mut t = [0i64; 2];
    for (k, v) in tile.iter().enumerate() {
        match v {
            Value::Int(i) if i.abs() < limit => t[k] = *i,
            _ => return None,
        }
    }
    let payload = match entry.get("data") {
        Some(Value::Str(s)) if !s.is_empty() => s,
        _ => return None,
    };
    if !payload.is_ascii() {
        return None;
    }
    let cells = 1usize << (2 * SHIFT);
    let packed = fio_format::gltf::base64_decode(payload).ok()?;
    let raw =
        miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&packed, 10 * cells + 1).ok()?;
    let n = raw.len() / 10;
    if raw.len() != 10 * n || n > cells {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let local = u16::from_le_bytes([raw[2 * i], raw[2 * i + 1]]) as i64;
        if local as usize >= cells {
            return None;
        }
        let mut b = [0u8; 8];
        for (j, byte) in b.iter_mut().enumerate() {
            *byte = raw[2 * n + j * n + i];
        }
        let gx = (t[0] << SHIFT) + (local >> SHIFT);
        let gz = (t[1] << SHIFT) + (local & ((1 << SHIFT) - 1));
        out.push((gx, gz, f64::from_le_bytes(b)));
    }
    Some(out)
}

/// The sculpt tools (`terrain_brush.SCULPT_TOOLS`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Raise,
    Lower,
    Flatten,
    Smooth,
}

/// One dab of a sculpt brush at `(x, z)` on cells `res` apart: `strength`
/// is world units for Raise and Lower, a share (0..=1) for the others. The
/// cells it reached, `[x0, x1, z0, z1]`.
pub fn dab(
    cells: &mut Cells,
    res: f64,
    tool: Tool,
    [x, z]: [f64; 2],
    radius: f64,
    strength: f64,
) -> [i64; 4] {
    let reach = (radius / res).ceil() as i64 + 1;
    let (cx, cz) = ((x / res).floor() as i64, (z / res).floor() as i64);
    let mut out = Vec::new();
    for gx in cx - reach..=cx + reach {
        for gz in cz - reach..=cz + reach {
            let (dx, dz) = (gx as f64 * res - x, gz as f64 * res - z);
            let dist = (dx * dx + dz * dz).sqrt();
            if dist > radius {
                continue;
            }
            let falloff = 1.0 - dist / radius;
            let at = |k: (i64, i64)| cells.get(&k).copied().unwrap_or(0.0);
            let key = (gx, gz);
            match tool {
                Tool::Raise | Tool::Lower => {
                    let s = if tool == Tool::Raise {
                        strength
                    } else {
                        -strength
                    };
                    out.push((key, Some(at(key) + s * (falloff * falloff))));
                }
                Tool::Smooth => {
                    // Every cell from its neighbours as they were.
                    let near = [(gx - 1, gz), (gx + 1, gz), (gx, gz - 1), (gx, gz + 1), key];
                    let avg = near.into_iter().fold(0.0, |s, k| s + at(k)) / 5.0;
                    let now = at(key);
                    out.push((key, Some(now + (avg - now) * strength * falloff)));
                }
                Tool::Flatten => {
                    if let Some(now) = cells.get(&key) {
                        let v = now * (1.0 - strength * falloff);
                        // Near-zero cells go.
                        out.push((key, (v.abs() >= 0.01).then_some(v)));
                    }
                }
            }
        }
    }
    for (key, v) in out {
        match v {
            Some(v) => cells.insert(key, v),
            None => cells.remove(&key),
        };
    }
    [cx - reach, cx + reach, cz - reach, cz + reach]
}

/// A brush drawn over the ground, the button held.
///
/// Where it is pressed it does what a click does ([`dab`]). Dragged, Raise
/// and Lower lay a ridge as high as the click's peak along the way, however
/// fast it went: a cell takes the highest the brush was over it since the
/// brush came to it. Flatten and Smooth work the ground again every quarter
/// of the radius.
pub struct Stroke {
    tool: Tool,
    res: f64,
    radius: f64,
    strength: f64,
    last: Option<[f64; 2]>,
    /// Cells under the brush: as they were when it came, and the most of
    /// it they have had.
    under: HashMap<(i64, i64), (f64, f64)>,
    pub touched: BTreeSet<(i64, i64)>,
}

impl Stroke {
    pub fn new(tool: Tool, res: f64, radius: f64, strength: f64) -> Stroke {
        Stroke {
            tool,
            res,
            radius,
            strength,
            last: None,
            under: HashMap::new(),
            touched: BTreeSet::new(),
        }
    }

    /// The brush moved to `to`; the world rectangles `[x0, x1, z0, z1]`
    /// whose ground it changed.
    pub fn to(&mut self, cells: &mut Cells, to: [f64; 2]) -> Vec<[f64; 4]> {
        let ridge = matches!(self.tool, Tool::Raise | Tool::Lower);
        let step = self.radius * if ridge { 0.125 } else { 0.25 };
        let mut places = Vec::new();
        match self.last {
            None => {
                places.push(to);
                self.last = Some(to);
            }
            // Whole steps: what is left of the way waits for the next move.
            Some([x, z]) => {
                let (dx, dz) = (to[0] - x, to[1] - z);
                let far = (dx * dx + dz * dz).sqrt();
                let n = (far / step).floor().min(4096.0);
                for i in 1..=n as i64 {
                    let t = i as f64 * step / far;
                    places.push([x + dx * t, z + dz * t]);
                }
                if let Some(&p) = places.last() {
                    self.last = Some(p);
                }
            }
        }
        let mut rects = Vec::new();
        for at in places {
            let r = if ridge {
                self.ridge(cells, at)
            } else {
                dab(cells, self.res, self.tool, at, self.radius, self.strength)
            };
            self.touched.extend(tiles_of(r));
            // A cell reaches the samples a cell either side of it.
            let at = |v: i64| v as f64 * self.res;
            rects.push([at(r[0] - 1), at(r[1] + 1), at(r[2] - 1), at(r[3] + 1)]);
        }
        rects
    }

    fn ridge(&mut self, cells: &mut Cells, [x, z]: [f64; 2]) -> [i64; 4] {
        let (res, radius) = (self.res, self.radius);
        let reach = (radius / res).ceil() as i64 + 1;
        let (cx, cz) = ((x / res).floor() as i64, (z / res).floor() as i64);
        let strength = if self.tool == Tool::Raise {
            self.strength
        } else {
            -self.strength
        };
        let mut under = HashMap::with_capacity(self.under.len());
        for gx in cx - reach..=cx + reach {
            for gz in cz - reach..=cz + reach {
                let (dx, dz) = (gx as f64 * res - x, gz as f64 * res - z);
                let dist = (dx * dx + dz * dz).sqrt();
                if dist > radius {
                    continue;
                }
                let falloff = 1.0 - dist / radius;
                let share = falloff * falloff;
                let key = (gx, gz);
                let (base, most) = match self.under.get(&key) {
                    Some(&held) => held,
                    None => (cells.get(&key).copied().unwrap_or(0.0), -1.0),
                };
                if share > most {
                    cells.insert(key, base + strength * share);
                }
                under.insert(key, (base, share.max(most)));
            }
        }
        self.under = under;
        [cx - reach, cx + reach, cz - reach, cz + reach]
    }
}

/// The tiles cells `[x0, x1, z0, z1]` lie in.
pub fn tiles_of(r: [i64; 4]) -> impl Iterator<Item = (i64, i64)> {
    let z = (r[2] >> SHIFT)..=(r[3] >> SHIFT);
    ((r[0] >> SHIFT)..=(r[1] >> SHIFT)).flat_map(move |x| z.clone().map(move |z| (x, z)))
}

/// `_encode_sculpt_tile` of tile `(tx, tz)`; `None` when no cell of it is
/// sculpted.
pub fn encode_tile(cells: &Cells, (tx, tz): (i64, i64)) -> Option<Value> {
    let side = 1i64 << SHIFT;
    let found: Vec<(u16, f64)> = (0..side * side)
        .filter_map(|local| {
            let key = (
                (tx << SHIFT) + (local >> SHIFT),
                (tz << SHIFT) + (local & (side - 1)),
            );
            Some((local as u16, *cells.get(&key)?))
        })
        .collect();
    if found.is_empty() {
        return None;
    }
    let mut raw: Vec<u8> = Vec::with_capacity(found.len() * 10);
    raw.extend(found.iter().flat_map(|c| c.0.to_le_bytes()));
    for plane in 0..8 {
        raw.extend(found.iter().map(|c| c.1.to_le_bytes()[plane]));
    }
    let mut m = Map::new();
    m.insert("tile", Value::Array(vec![Value::Int(tx), Value::Int(tz)]));
    m.insert("data", Value::Str(super::stamps::pack(&raw)));
    Some(Value::Object(m))
}

/// Put `cells` into `rec`, the tiles `touched` packed again and the others
/// left as they are (a record from before tiles is packed whole).
pub fn write(rec: &mut Map, cells: &Cells, res: f64, touched: &BTreeSet<(i64, i64)>) {
    let mut tiles: BTreeMap<(i64, i64), Value> = BTreeMap::new();
    let mut sound = !rec.contains_key("sculpt_offsets");
    for entry in rec
        .get("sculpt_tiles")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let tile = entry.get("tile").and_then(Value::as_array);
        let at = tile.and_then(|t| Some((t.first()?.as_i64()?, t.get(1)?.as_i64()?)));
        match at {
            Some(at) if !tiles.contains_key(&at) => {
                tiles.insert(at, entry.clone());
            }
            _ => sound = false,
        }
    }
    let again: BTreeSet<(i64, i64)> = if sound {
        touched.clone()
    } else {
        tiles.clear();
        cells
            .keys()
            .map(|k| (k.0 >> SHIFT, k.1 >> SHIFT))
            .collect()
    };
    let again: Vec<(i64, i64)> = again.into_iter().collect();
    let packed = fio_par::map(&again, 4, |&t| encode_tile(cells, t));
    for (at, entry) in again.into_iter().zip(packed) {
        match entry {
            Some(e) => tiles.insert(at, e),
            None => tiles.remove(&at),
        };
    }
    super::edit::clear_sculpt(rec);
    if tiles.is_empty() {
        return;
    }
    let tiles = tiles.into_values().collect();
    rec.insert("sculpt_tiles", Value::Array(tiles));
    rec.insert("sculpt_grid_resolution", Value::Float(res));
    super::edit::settle(rec);
}
