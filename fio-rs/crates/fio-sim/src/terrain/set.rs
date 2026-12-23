//! A map's terrains as collision asks them (`engine/terrain_set.py`, the
//! live half): `build_terrains`, `weld_terrains`, `touching_side`,
//! `collision_terrain` / `TerrainSet`, and what Big World's terrain fill
//! does to them (`plugins/bigworld/runtime.py`, `_setup_terrain`).

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use fio_format::terrain_set::{record_chunks, MAX_TERRAINS, MAX_TOTAL_CHUNKS};
use fio_json::{Map, Value};
use fio_world::World;

use super::style::TerraceMode;
use super::weld::{Group, Weld};
use super::Terrain;

/// The map's terrains, in order: what `world_runtime.terrain` is (Python's
/// `collision_terrain`: the terrain itself for one, a `TerrainSet` for
/// several; the two answer alike, so one type serves both).
#[derive(Clone, Debug)]
pub struct TerrainSet {
    pub terrains: Vec<Terrain>,
    /// The walls round each, once asked for.
    pub(super) sides: OnceLock<Vec<Option<super::stack::Side>>>,
}

impl TerrainSet {
    /// One terrain on its own.
    pub fn single(terrain: Terrain) -> TerrainSet {
        TerrainSet {
            terrains: vec![terrain],
            sides: OnceLock::new(),
        }
    }

    /// The terrains of `world` as the editor's Play builds them
    /// (`build_terrains(level_terrains(level))` once `terrain_data` is
    /// there), welded; `None` for a map without terrain, or with a record
    /// this port cannot read (see the module docs of `terrain`).
    pub fn from_level(world: &World) -> Option<TerrainSet> {
        let records = records(world);
        if records.is_empty() {
            return None;
        }
        TerrainSet::build(&records)
    }

    /// [`TerrainSet::from_level`], made once for a map's terrain data and
    /// shared by all who hold it: the editor's view and Play (F5 parses
    /// nothing the view has).
    pub fn shared(world: &World) -> Option<Arc<TerrainSet>> {
        static HELD: Mutex<Vec<(u64, Weak<TerrainSet>)>> = Mutex::new(Vec::new());
        let stamp = world.terrain_stamp();
        if stamp == 0 {
            return None;
        }
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        held.retain(|(_, set)| set.strong_count() > 0);
        let one = held.iter().find(|h| h.0 == stamp);
        if let Some(set) = one.and_then(|h| h.1.upgrade()) {
            return Some(set);
        }
        let set = Arc::new(TerrainSet::from_level(world)?);
        held.push((stamp, Arc::downgrade(&set)));
        Some(set)
    }

    /// `build_terrains(records, Terrain)`: each record's terrain (records
    /// past the chunk budget left out), ids made unique, then welded.
    /// `None` when there is none, or one this port cannot read.
    ///
    /// A record without a usable id gets a fresh `uuid4` in Python, so its
    /// weld jitter differs from run to run; here it gets a fixed one.
    pub fn build(records: &[&Map]) -> Option<TerrainSet> {
        let mut terrains: Vec<Terrain> = Vec::new();
        for record in kept(records) {
            terrains.push(Terrain::from_dict(record)?);
        }
        if terrains.is_empty() {
            return None;
        }
        let mut seen = HashSet::new();
        for (i, t) in terrains.iter_mut().enumerate() {
            if t.id.is_empty() || seen.contains(&t.id) {
                let mut id = format!("{:032x}", 0xf10_0000_u64 + i as u64);
                while seen.contains(&id) {
                    id.push('0');
                }
                t.id = id;
            }
            seen.insert(t.id.clone());
        }
        let mut set = TerrainSet { terrains, sides: OnceLock::new() };
        set.weld();
        Some(set)
    }

    /// These terrains with terrain `i` sculpted as `cells`: a stroke's
    /// ground while it is made, before the map's record holds it.
    pub fn sculpted(&self, i: usize, cells: Arc<super::sculpt::Cells>) -> TerrainSet {
        let mut set = self.clone();
        set.sides = OnceLock::new();
        if let Some(t) = set.terrains.get_mut(i) {
            t.sculpt_dense = super::dense_sculpt(&cells);
            t.sculpt_offsets = cells;
            if t.weld.is_some() {
                set.weld();
            }
        }
        set
    }

    /// The first terrain (`terrain`, the one Big World fills).
    pub fn first(&self) -> Option<&Terrain> {
        self.terrains.first()
    }

    /// `weld_terrains(terrains)`: every group of terrains that touch, edge
    /// to edge or one in a hole of another (directly or through others),
    /// is welded into one surface. A terrain that is off or built as blocks
    /// is welded to none, nor is one on top of others.
    pub fn weld(&mut self) {
        self.sides = OnceLock::new();
        let n = self.terrains.len();
        let live: Vec<usize> = (0..n)
            .filter(|&i| {
                let t = &self.terrains[i];
                t.enabled && !t.stacked && t.shape.mode != TerraceMode::Blocks
            })
            .collect();
        let mut parent: Vec<usize> = (0..n).collect();
        // Side `side` of terrain `a` along what `b` shares with it.
        let mut joins: Vec<Vec<(u8, f64, f64)>> = vec![Vec::new(); n];
        fn root(parent: &mut [usize], mut i: usize) -> usize {
            while parent[i] != i {
                parent[i] = parent[parent[i]];
                i = parent[i];
            }
            i
        }
        for (k, &a) in live.iter().enumerate() {
            for &b in &live[k + 1..] {
                let (ta, tb) = (&self.terrains[a], &self.terrains[b]);
                let side = touching_side(ta, tb);
                let held = side.is_none() && (in_hole_of(tb, ta) || in_hole_of(ta, tb));
                if side.is_some() || held {
                    let (ra, rb) = (ta.rect(), tb.rect());
                    let along = |side: u8| {
                        let k = if side < 2 { 2 } else { 0 };
                        (side, py_max(ra[k], rb[k]), py_min(ra[k + 1], rb[k + 1]))
                    };
                    if held {
                        // Every edge of the one inside joins the other.
                        let inner = if in_hole_of(tb, ta) { b } else { a };
                        joins[inner].extend((0..4).map(along));
                    } else {
                        joins[a].extend(side.map(|s| along(side_index(s))));
                        joins[b].extend(touching_side(tb, ta).map(|s| along(side_index(s))));
                    }
                    let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                    parent[ra.max(rb)] = ra.min(rb);
                }
            }
        }
        let roots: Vec<usize> = (0..n).map(|i| root(&mut parent, i)).collect();
        let mut welds: Vec<Option<Weld>> = vec![None; n];
        for r in 0..n {
            let members: Vec<usize> = (0..n)
                .filter(|&i| roots[i] == r && live.contains(&i))
                .collect();
            if members.len() < 2 {
                continue;
            }
            let group = Arc::new(Group::new(
                members
                    .iter()
                    .map(|&i| {
                        let mut t = self.terrains[i].clone();
                        t.weld = None;
                        t
                    })
                    .collect(),
                members.clone(),
            ));
            for (own, &i) in members.iter().enumerate() {
                welds[i] = Some(Weld {
                    group: group.clone(),
                    own,
                });
            }
        }
        for ((t, w), mut j) in self.terrains.iter_mut().zip(welds).zip(joins) {
            t.weld = w.map(Arc::new);
            j.sort_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(a.1.total_cmp(&b.1))
                    .then(a.2.total_cmp(&b.2))
            });
            t.joins = j;
        }
    }

    /// How many terrains each is welded with, itself included (0: none):
    /// `len(_weld_members)`.
    pub fn welded_counts(&self) -> Vec<usize> {
        self.terrains
            .iter()
            .map(|t| t.weld.as_ref().map_or(0, |w| w.group.members.len()))
            .collect()
    }

    /// Big World's terrain fill (`_setup_terrain` with `terrain_fill`): the
    /// first terrain widened over the world rectangle `extent`
    /// (`set_world_extent`), every other a hole in it, welded again.
    pub fn fill_world(&mut self, extent: [f64; 4]) {
        let Some(first) = self.terrains.first_mut() else {
            return;
        };
        self.sides = OnceLock::new();
        first.set_world_extent(extent[0], extent[1], extent[2], extent[3]);
        if self.terrains.len() > 1 {
            let holes = self.terrains[1..].iter().filter(|t| !t.stacked).map(Terrain::rect).collect();
            self.terrains[0].holes = holes;
            self.weld();
        }
    }

    /// `is_solid()`: any terrain is on and solid.
    pub fn is_solid(&self) -> bool {
        self.terrains.iter().any(|t| t.enabled && t.solid)
    }

    /// `get_height_at_safe(x, z)`: the first enabled terrain whose bounds
    /// hold the point (and not a hole of it) answers; one on top of it, if
    /// that is higher.
    pub fn height_at_safe(&self, x: f64, z: f64) -> Option<f64> {
        if self.has_stacked() {
            let base = self.terrains.iter().filter(|t| !t.stacked).find_map(|t| t.height_at_safe(x, z));
            return self.topped(base, x, z, |t, x, z| t.height_at_safe(x, z));
        }
        let t = self.terrains.iter().find(|t| {
            let r = t.rect();
            t.enabled && r[0] <= x && x <= r[1] && r[2] <= z && z <= r[3] && !t.in_holes(x, z)
        })?;
        t.height_at_safe(x, z)
    }

    /// One point of `get_heights_at_safe(x, z)`: the first terrain that has
    /// the point answers; NaN off every terrain.
    pub fn height_in_batch(&self, x: f64, z: f64) -> f64 {
        if self.has_stacked() {
            let ask = |t: &Terrain, x: f64, z: f64| Some(t.height_in_batch(x, z)).filter(|h| !h.is_nan());
            let base = self.terrains.iter().filter(|t| !t.stacked).find_map(|t| ask(t, x, z));
            return self.topped(base, x, z, ask).unwrap_or(f64::NAN);
        }
        for t in &self.terrains {
            let h = t.height_in_batch(x, z);
            if !h.is_nan() {
                return h;
            }
        }
        f64::NAN
    }

    /// What `LogicPlayer.kill_height` takes from the terrain: the low end of
    /// `_layer_height_range()` (over every terrain, each on its own: a
    /// welded group's range is its members' own), `None` when nothing is
    /// solid.
    pub fn kill_low(&self) -> Option<f64> {
        if !self.is_solid() {
            return None;
        }
        let mut lows = self.terrains.iter().map(Terrain::layer_low);
        let first = lows.next()?;
        // Python's `min()`: a later value replaces only a smaller one.
        Some(lows.fold(first, |m, v| if v < m { v } else { m }))
    }
}

/// The map's terrain records (`level_terrains(level)`), none unless
/// `terrain_data` is there: `if level_data.get('terrain_data')`.
pub fn records(world: &World) -> Vec<&Map> {
    let mut records: Vec<&Map> = Vec::new();
    let Some(first) = world.level_value("terrain_data").filter(|v| v.truthy()) else {
        return records;
    };
    if let Some(first) = first.as_object().filter(|m| !m.is_empty()) {
        records.push(first);
    }
    if let Some(others) = world
        .level_value("additional_terrains")
        .and_then(Value::as_array)
    {
        records.extend(
            others
                .iter()
                .filter_map(Value::as_object)
                .filter(|m| !m.is_empty()),
        );
    }
    records.truncate(MAX_TERRAINS);
    records
}

/// Which of `records` make terrains: those past the map's chunk budget are
/// left out (`build_terrains`). A set's terrains are these, in order.
pub fn kept<'a>(records: &[&'a Map]) -> Vec<&'a Map> {
    let mut total: i128 = 0;
    let mut out = Vec::new();
    for record in records.iter().take(MAX_TERRAINS) {
        let chunks = record_chunks(record);
        if !out.is_empty() && total.saturating_add(chunks) > MAX_TOTAL_CHUNKS {
            continue;
        }
        total = total.saturating_add(chunks);
        out.push(*record);
    }
    out
}

impl fio_physics::Terrain for TerrainSet {
    fn is_solid(&self) -> bool {
        TerrainSet::is_solid(self)
    }

    fn height_at(&self, x: f64, z: f64) -> Option<f64> {
        self.height_at_safe(x, z)
    }

    fn height_in_batch(&self, x: f64, z: f64) -> f64 {
        TerrainSet::height_in_batch(self, x, z)
    }

    fn has_sides(&self) -> bool {
        self.sides().iter().any(Option::is_some)
    }

    fn side_at(&self, x: f64, foot: f64, z: f64, radius: f64, tall: f64) -> Option<fio_physics::WallPush> {
        self.side_push(x, foot, z, radius, tall)
    }

    fn side_met(&self, o: [f64; 3], d: [f64; 3], reach: f64) -> Option<f64> {
        TerrainSet::side_met(self, o, d, reach)
    }
}

/// Python's `min(a, b)` / `max(a, b)` on floats.
fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// `touching_side(a, b)`: the side of `a` (`'-x'`, `'+x'`, `'-z'`, `'+z'`)
/// that `b` touches along part of an edge.
pub fn touching_side(a: &Terrain, b: &Terrain) -> Option<&'static str> {
    let tol = 1e-4 * py_min(a.chunk_size, b.chunk_size);
    let [ax0, ax1, az0, az1] = a.rect();
    let [bx0, bx1, bz0, bz1] = b.rect();
    let overlap_z = py_min(az1, bz1) - py_max(az0, bz0) > tol;
    let overlap_x = py_min(ax1, bx1) - py_max(ax0, bx0) > tol;
    if overlap_z && (ax1 - bx0).abs() <= tol {
        Some("+x")
    } else if overlap_z && (ax0 - bx1).abs() <= tol {
        Some("-x")
    } else if overlap_x && (az1 - bz0).abs() <= tol {
        Some("+z")
    } else if overlap_x && (az0 - bz1).abs() <= tol {
        Some("-z")
    } else {
        None
    }
}

/// `_SIDE_INDEX[side]`.
fn side_index(side: &str) -> u8 {
    match side {
        "-x" => 0,
        "+x" => 1,
        "-z" => 2,
        _ => 3,
    }
}

/// `overlaps(a, b)`: two `(x0, x1, z0, z1)` rectangles share area.
pub(super) fn overlaps(a: [f64; 4], b: [f64; 4]) -> bool {
    let tol = 1e-6;
    py_min(a[1], b[1]) - py_max(a[0], b[0]) > tol && py_min(a[3], b[3]) - py_max(a[2], b[2]) > tol
}

/// `_in_hole_of(inner, outer)`.
fn in_hole_of(inner: &Terrain, outer: &Terrain) -> bool {
    let r = inner.rect();
    outer.holes.iter().any(|&h| overlaps(h, r))
}
