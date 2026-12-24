//! What the collision grid derives from each brush record on its own,
//! kept between populations, edits and Play sessions.
//!
//! [`SpatialGrid::populate`](crate::grid::SpatialGrid::populate) files
//! every brush: it classifies the record (water? a trigger? a mover?),
//! reads its pass mask, and works out its collider (boxes, the solved
//! convex shape) and, for an angled brush, the triangles it is baked to at
//! Play start. All of that depends on the brush's record alone, so it is
//! worked out once per version of each record and kept here. A population
//! then only files what is kept: the grid's rows, cells and line-of-sight
//! lists are built in authored order from it, exactly as from the records.
//!
//! The kept data is current by the world's brush journal: every write to a
//! brush record goes through the [`World`] and is journalled (the grid's
//! own [`sync`](crate::grid::SpatialGrid::sync) relies on the same
//! contract). [`BrushPrep::refresh`] drains the journal, forgets the
//! brushes that changed (or were added or removed) and works out the
//! missing ones on every core. A journal that overflowed, or another world,
//! forgets everything. Each brush's entry is a pure function of its record,
//! so the cores it is worked out on, and the order, cannot change it.
//!
//! The editor keeps one `BrushPrep` for its world and hands it to Play
//! (F5), which takes it back at Stop: the grid of a Play session is filed
//! from it, and what Play writes is re-derived for those brushes only.
//!
//! Rust-only: Python's `SpatialGrid.populate` re-reads every brush dict on
//! every population.

use std::sync::Arc;

use fio_geometry::brush::{brush_has_geometry, get_convex, GeoCache, Solver};
use fio_geometry::kinds;
use fio_geometry::placement::{self, Bounds};
use fio_json::{Map, Value};
use fio_world::fasthash::FastMap as HashMap;
use fio_world::journal::{Cursor, Drained, ALL, VISIBILITY};
use fio_world::{Handle, World};

use crate::classify::{self, Filing};
use crate::grid::{angled_brush_is_solid, collider_from_record, water_tint, Collider};
use crate::mesh_columns::MeshColumns;

/// Brushes from which [`BrushPrep::refresh`] works on every core.
pub const PREP_PARALLEL_MIN: usize = 256;

/// One brush's filing, as its record gives it.
#[derive(Clone, Debug)]
pub(crate) struct Prepared {
    /// The handle generation it was worked out for.
    pub gen: u32,
    /// The record's revision it was worked out from.
    pub revision: u32,
    /// `classify::filing(rec, physics_bodies)` for `physics_bodies` false
    /// and true.
    pub filing: [Filing; 2],
    /// A body of Soma's by its record: no row, where there are any.
    pub body: bool,
    /// `kinds::passes_mask(rec)`.
    pub passes: u32,
    /// `classify::shots(rec)`.
    pub shots: u8,
    /// What the filing (with `physics_bodies` false) files.
    pub data: Data,
    /// `bake_angled`'s triangles: `None` when the brush is not baked,
    /// `Some(None)` when it is but no triangle is usable.
    pub baked: Option<Option<Arc<MeshColumns>>>,
}

#[derive(Clone, Debug)]
pub(crate) enum Data {
    /// Skipped, or a mover or door (filed where its runtime puts it).
    None,
    /// A solid that never moves: its collider.
    Static(Collider),
    /// A gravity volume: its `world_bounds`.
    Gravity(Bounds),
    /// Water. `bounds` is `None` when it moves (read with its runtime).
    Water {
        bounds: Option<Bounds>,
        hidden: bool,
        tint: Option<Vec<f64>>,
    },
}

/// More renewed entries than this are not told apart from all of them.
const MOST_RENEWED: usize = 1024;

/// The grid's per-brush data for one world (module docs).
#[derive(Default)]
pub struct BrushPrep {
    cursor: Option<Cursor>,
    /// By slot.
    rows: HashMap<u32, Prepared>,
    /// Solves the brushes' shapes (content-keyed, so a shape shared by many
    /// brushes is solved once).
    solver: GeoCache,
    /// `World::brush_epoch` at the last refresh.
    epoch: u64,
    /// The slots of the entries made anew since [`take_renewed`]
    /// (Self::take_renewed); `None`: all may be.
    renewed: Option<Vec<u32>>,
    /// Entries worked out since this prep was made (tests, measurements).
    pub made: u64,
}

impl std::fmt::Debug for BrushPrep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrushPrep")
            .field("rows", &self.rows.len())
            .field("made", &self.made)
            .finish()
    }
}

impl BrushPrep {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bring every brush of `world` up to date: drain the journal, forget
    /// what changed, work out what is missing (on every core).
    pub fn refresh(&mut self, world: &mut World) {
        let mut lost: Vec<u32> = Vec::new();
        match self.cursor.filter(|&c| world.owns_brush_cursor(c)) {
            None => {
                // First use, or another world: start over on this one.
                self.rows.clear();
                self.renewed = None;
                self.cursor = Some(world.subscribe_brushes(ALL & !VISIBILITY));
            }
            Some(c) => match world.drain_brushes(c) {
                // A brush whose record is away has not changed since its
                // entry was settled ([`BrushPrep::settle`]).
                Drained::Overflow => {
                    self.rows.retain(|&slot, _| away(world, slot));
                    self.renewed = None;
                }
                Drained::Rows(rows) => {
                    for (slot, _) in rows {
                        if !away(world, slot) {
                            self.rows.remove(&slot);
                            lost.push(slot);
                        }
                    }
                }
            },
        }
        let store = &world.brushes;
        // The same brushes as there were: what is missing is what changed.
        let same = self.epoch == world.brush_epoch();
        self.epoch = world.brush_epoch();
        if let Some(renewed) = &mut self.renewed {
            renewed.extend(&lost);
        }
        if self
            .renewed
            .as_ref()
            .is_some_and(|r| r.len() > MOST_RENEWED)
        {
            self.renewed = None;
        }
        if self.rows.len() == store.len() {
            return;
        }
        let absent = |r: &usize| !self.rows.contains_key(&store.handle(*r).slot);
        let missing: Vec<usize> = if same && self.renewed.is_some() {
            let rows = lost.iter().filter_map(|&slot| store.slot_row(slot));
            rows.filter(absent).collect()
        } else {
            (0..store.len()).filter(absent).collect()
        };
        let solver = &self.solver;
        let made = fio_par::map(&missing, PREP_PARALLEL_MIN, |&r| {
            let h = store.handle(r);
            (
                h.slot,
                prepare(h, &store.records[r], store.revision[r], solver),
            )
        });
        self.made += made.len() as u64;
        self.rows.extend(made);
    }

    /// Bring brush `h`'s entry up to its record as it is now, whatever the
    /// journal still holds of it: the record is about to go away
    /// (`World::page_out_brush`), and until it is back the entry stands for
    /// it. One made from the record at this `revision` does already.
    pub(crate) fn settle(&mut self, h: Handle, rec: &Map, revision: u32) {
        let made = |p: &Prepared| (p.gen, p.revision) == (h.gen, revision);
        if !self.rows.get(&h.slot).is_some_and(made) {
            self.rows
                .insert(h.slot, prepare(h, rec, revision, &self.solver));
            if let Some(renewed) = &mut self.renewed {
                renewed.push(h.slot);
            }
        }
    }

    /// The slots whose entries were made anew since this was last asked, each
    /// once (`None`: all may be): who files from the entries need look at no
    /// others.
    pub(crate) fn take_renewed(&mut self) -> Option<Vec<u32>> {
        let mut renewed = self.renewed.replace(Vec::new())?;
        renewed.sort_unstable();
        renewed.dedup();
        Some(renewed)
    }

    /// Whether every brush's entry is current: refreshed, and nothing
    /// written since.
    pub fn is_current(&self, world: &World) -> bool {
        self.cursor.is_some_and(|c| world.brush_cursor_caught_up(c))
            && self.rows.len() == world.brushes.len()
    }

    /// The entry of brush `h`, when it is current.
    pub(crate) fn get(&self, h: Handle) -> Option<&Prepared> {
        self.rows.get(&h.slot).filter(|p| p.gen == h.gen)
    }

    /// Stop listening to the world's journal (the prep is dropped).
    pub fn detach(&mut self, world: &mut World) {
        if let Some(c) = self.cursor.take() {
            world.unsubscribe_brushes(c);
        }
        self.renewed = None;
        self.rows.clear();
    }
}

fn away(world: &World, slot: u32) -> bool {
    world
        .brushes
        .slot_row(slot)
        .is_some_and(|r| world.brushes.is_away(r))
}

fn filings(rec: &Map) -> [Filing; 2] {
    [classify::filing(rec, false), classify::filing(rec, true)]
}

/// Brush `h`'s entry, from its record alone.
pub(crate) fn prepare(h: Handle, rec: &Map, revision: u32, solver: &dyn Solver) -> Prepared {
    let filing = filings(rec);
    let passes = kinds::passes_mask(rec);
    let data = match filing[0] {
        Filing::Skip | Filing::Moving => Data::None,
        Filing::Static => Data::Static(collider_from_record(h, rec, solver, None, passes)),
        Filing::Gravity => Data::Gravity(placement::world_bounds(rec, solver, None)),
        Filing::Water => Data::Water {
            bounds: (!placement::is_dynamic(rec))
                .then(|| placement::world_bounds(rec, solver, None)),
            hidden: rec.get("hidden").is_some_and(Value::truthy),
            tint: water_tint(rec),
        },
    };
    Prepared {
        gen: h.gen,
        revision,
        filing,
        body: classify::is_body(rec),
        passes,
        shots: classify::shots(rec),
        data,
        baked: baked(rec, solver),
    }
}

/// `bake_angled`'s answer for one brush.
pub(crate) fn baked(rec: &Map, solver: &dyn Solver) -> Option<Option<Arc<MeshColumns>>> {
    if !brush_has_geometry(rec) || !angled_brush_is_solid(rec) {
        return None;
    }
    let convex = get_convex(rec, solver).filter(|c| c.is_valid())?;
    let tris = convex.collision_triangles();
    let corners: Vec<[[f64; 3]; 3]> = tris
        .iter()
        .map(|(v, _)| [v[0].to_array(), v[1].to_array(), v[2].to_array()])
        .collect();
    Some(MeshColumns::prepare(corners.iter()).map(Arc::new))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A brush written to since its entry was made has another when its
    /// record goes; one only parked keeps its own.
    #[test]
    fn a_brush_hidden_before_its_record_goes_is_settled_as_hidden() {
        let doc = r#"{"things":[],"brushes":[
            {"id":"a","pos":[0,0,0],"size":[64,64,64]},
            {"id":"b","pos":[0,0,0],"size":[64,64,64],"hidden":true},
            {"id":"c","pos":[0,0,0],"size":[64,64,64],"is_water":true},
            {"id":"d","pos":[0,0,0],"size":[64,64,64],"is_gravity_volume":true}]}"#;
        for edit in [Some(true), Some(false), None] {
            let mut w = World::from_level(&fio_json::parse(doc).unwrap()).unwrap();
            let mut prep = BrushPrep::new();
            prep.refresh(&mut w);
            let made = prep.made;
            for r in 0..w.brushes.len() {
                let h = w.brushes.handle(r);
                if let Some(hidden) = edit {
                    w.set_brush_field(h, "hidden", Value::Bool(hidden));
                }
                w.park_brushes([r], true);
                let (rec, revision) = (&w.brushes.records[r], w.brushes.revision[r]);
                prep.settle(h, rec, revision);
                let fresh = prepare(h, rec, revision, &GeoCache::default());
                assert_eq!(
                    format!("{:?}", prep.get(h).unwrap()),
                    format!("{fresh:?}"),
                    "{edit:?}"
                );
            }
            if edit.is_none() {
                prep.refresh(&mut w);
                assert_eq!(prep.made, made, "parking is no write");
            }
        }
    }
}
