//! The brush render table's published transform columns.
//!
//! Python reference: `engine/render_table.py::RenderTable` — one row per
//! brush of `EditorState.brushes`, in list order (`_reconcile`: `slot` is the
//! brush's index, `count = len(brushes)`), and its three *warm* columns:
//!
//! | column | dtype | Python writer |
//! |---|---|---|
//! | `bounds` | f64 x6 | `_resolve_warm_rows`: `brush_placement.placed_box` (centre, half-extents) |
//! | `rot` | f32 x4 | `brush_placement.runtime_spin`: `(axis, angle°)`, zeros when not turned |
//! | `hidden` | bool | `bool(brush.get('hidden', False))` |
//!
//! In Play, `engine/logic_render.py::prepare_render_state` runs
//! `table.begin_frame(...)` and then `MoverTable.publish(logic, table)`
//! (`engine/mover_table.py`), which stores every mover's and door's centre
//! now into `bounds[:, :3]` and its spin into `rot` (`(axis, angle)` where
//! the angle is non-zero, all zeros otherwise; a swinging door turns about
//! `+Y`). Those are the values of the brush's runtime transform
//! (`brush_placement.runtime_of`: "the mover table hands over its position
//! column as it is"), so this module resolves both paths through one
//! [`MoverRuntime`]: the half-extents always come from the authored shape and
//! a dynamic brush's centre and spin from its runtime transform when the
//! source has one.
//!
//! **Incremental publication.** Like Python's table (journal-driven
//! `refresh_rows` / `refresh_transforms`, movers written by
//! `MoverTable.publish`), a frame rewrites only what changed. [`BrushTable`]
//! remembers, per row, the brush's `(handle, revision)` — the store bumps a
//! brush's revision on every write — plus the runtime source's generation.
//! A frame is then one pass of integer compares over the rows; a row whose
//! key moved is re-resolved from its record in place, and the dynamic rows
//! (movers, doors, physics brushes) have their centre and spin re-read only
//! when the runtime generation moves, from their cached authored centre (no
//! shape is solved again). A frame in which nothing changed allocates nothing
//! and writes nothing. The rows are those of a full rebuild ([`rows`]), which
//! the unit tests check.
//!
//! The fields of a [`Row`] are always written and read together, so a row is
//! one struct, not a column for each; what the oracle hashes is made of them
//! by the parity harness (`fio_diff::numpy`).

use fio_geometry::brush::Solver;
use fio_geometry::placement::{self, Runtime};
use fio_geometry::GeoCache;
use fio_json::{Map, Value};
use fio_physics::MoverRuntime;
use fio_world::{Handle, World};

/// One brush's row: Python's three warm columns.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    /// `(cx, cy, cz, hx, hy, hz)`.
    pub bounds: [f64; 6],
    /// `(ax, ay, az, angle_degrees)`; all zeros when the brush is not turned.
    pub rot: [f32; 4],
    pub hidden: bool,
}

impl Row {
    #[inline]
    fn place(&mut self, centre: [f64; 3], rot: [f32; 4]) {
        self.bounds[..3].copy_from_slice(&centre);
        self.rot = rot;
    }

    #[inline]
    fn set_half(&mut self, half: [f64; 3]) {
        self.bounds[3..].copy_from_slice(&half);
    }
}

fn seq3(rec: &Map, key: &str, default: [f64; 3]) -> [f64; 3] {
    // Python: `brush.get(key) or default`.
    rec.get(key)
        .filter(|v| v.truthy())
        .and_then(Value::as_vec3)
        .unwrap_or(default)
}

/// The brush's authored box as `_resolve_warm_rows` takes it (before any
/// runtime transform), and whether the brush is dynamic.
fn authored(rec: &Map, solver: &dyn Solver) -> ([f64; 6], bool) {
    let dynamic = placement::is_dynamic(rec);
    if dynamic || rec.contains_key("geometry") {
        return (placement::authored_box(rec, solver), dynamic);
    }
    // "brush_placement's box rule, inline": a box that is neither a mover
    // nor a door has no runtime transform (and is never read as a mesh
    // proxy).
    let pos = seq3(rec, "pos", placement::DEFAULT_POS);
    let size = seq3(rec, "size", placement::DEFAULT_SIZE);
    let half = [size[0] * 0.5, size[1] * 0.5, size[2] * 0.5];
    ([pos[0], pos[1], pos[2], half[0], half[1], half[2]], false)
}

/// `placed_box`'s centre and `runtime_spin` as the float32 `rot` row: the
/// runtime centre (else `home`), and `(axis, angle)` while the angle is
/// non-zero.
#[inline]
fn placed(home: [f64; 3], runtime: Option<&Runtime>) -> ([f64; 3], [f32; 4]) {
    match runtime {
        None => (home, [0.0; 4]),
        Some(r) => {
            let rot = match placement::runtime_spin(Some(r)) {
                // A float64 tuple stored into the float32 column.
                Some((axis, angle)) => {
                    [axis[0] as f32, axis[1] as f32, axis[2] as f32, angle as f32]
                }
                // A swinging leaf shut on its negative side: the mover
                // table's publication writes the angle's signed zero.
                None => [
                    0.0,
                    0.0,
                    0.0,
                    if r.angle == 0.0 { r.angle as f32 } else { 0.0 },
                ],
            };
            (r.centre, rot)
        }
    }
}

/// `RenderTable._resolve_warm_rows` for one brush, by its record. `runtime` is the brush's
/// runtime transform as its source reports it; it is only read for a dynamic
/// brush (`is_mover` / `is_door` / `is_physics`), as `runtime_of` does.
pub fn resolve_row(rec: &Map, solver: &dyn Solver, runtime: Option<&Runtime>) -> Row {
    let (bx, dynamic) = authored(rec, solver);
    let (centre, rot) = placed([bx[0], bx[1], bx[2]], runtime.filter(|_| dynamic));
    Row {
        bounds: [centre[0], centre[1], centre[2], bx[3], bx[4], bx[5]],
        rot,
        hidden: rec.get("hidden").is_some_and(Value::truthy),
    }
}

/// Every brush's row, in table (= store) order: the full rebuild the
/// incremental [`BrushTable`] must always equal.
pub fn rows(world: &World, solver: &dyn Solver, runtime: &dyn MoverRuntime) -> Vec<Row> {
    let store = &world.brushes;
    (0..store.len())
        .map(|r| {
            let rec = &store.records[r];
            let rt = if placement::is_dynamic(rec) {
                runtime.runtime(store.handle(r))
            } else {
                None
            };
            Row {
                hidden: store.hidden(r),
                ..resolve_row(rec, solver, rt.as_ref())
            }
        })
        .collect()
}

const NO_ROW: (Handle, u32) = (
    Handle {
        slot: u32::MAX,
        gen: u32::MAX,
    },
    0,
);

/// The revision of a row written while its record was away.
const UNSEEN: u32 = u32::MAX;

/// The brushes' rows and what they were read from, so the next frame
/// rewrites only what changed; a fresh one reads every brush.
#[derive(Clone, Debug, Default)]
pub struct BrushTable {
    rows: Vec<Row>,
    /// Per row: the brush published there and its revision at the time.
    keys: Vec<(Handle, u32)>,
    /// Per row: the authored centre (where a dynamic brush stands when its
    /// runtime source has nothing for it).
    home: Vec<[f64; 3]>,
    /// Per row: `is_mover` / `is_door` / `is_physics`.
    is_dynamic: Vec<bool>,
    /// The dynamic rows, ascending.
    dynamic: Vec<u32>,
    /// The runtime source the dynamic rows were last read from: whether a
    /// Play session supplied it, and its generation.
    runtime_seen: Option<(bool, u64)>,
    /// The world the rows were read from (`World::identity`).
    world: u64,
    /// Rows re-resolved from their records by the last [`BrushTable::sync`]
    /// (for tests and profiling).
    pub rows_resolved: usize,
    /// Dynamic rows re-read from the runtime source by the last sync.
    pub rows_moved: usize,
}

impl BrushTable {
    /// Bring the rows into line with `world` and `runtime`.
    /// `playing` tells one runtime source from another across Play start and
    /// stop (their generations are unrelated counters).
    pub fn sync(
        &mut self,
        world: &World,
        solver: &dyn Solver,
        runtime: &dyn MoverRuntime,
        playing: bool,
    ) {
        let store = &world.brushes;
        let n = store.len();
        self.rows_resolved = 0;
        self.rows_moved = 0;
        let mut membership = false;
        if self.keys.len() != n {
            membership = true;
            self.keys.resize(n, NO_ROW);
            self.home.resize(n, [0.0; 3]);
            self.is_dynamic.resize(n, false);
            self.rows.resize(n, Row::default());
        }
        let stamp = (playing, runtime.generation());
        let moved = self.runtime_seen != Some(stamp);
        self.runtime_seen = Some(stamp);

        if self.world != world.identity() {
            self.world = world.identity();
            self.keys.fill(NO_ROW);
        }

        for r in 0..n {
            // (Not its record's alone to say: it may be parked.)
            self.rows[r].hidden = store.hidden(r);
            let key = (store.handle(r), store.revision[r]);
            if self.keys[r] == key {
                continue;
            }
            if store.is_away(r) {
                // Parked and on the disk (disk streaming): as it was. A
                // table that never saw the record has its stated box until
                // it is back.
                if self.keys[r].0 != key.0 {
                    let (p, s) = (store.pos[r], store.size[r]);
                    self.home[r] = [p.x, p.y, p.z];
                    membership |= std::mem::take(&mut self.is_dynamic[r]);
                    self.rows[r].place(self.home[r], [0.0; 4]);
                    self.rows[r].set_half([s.x / 2.0, s.y / 2.0, s.z / 2.0]);
                }
                self.keys[r] = (key.0, UNSEEN);
                continue;
            }
            self.keys[r] = key;
            self.rows_resolved += 1;
            let rec = &store.records[r];
            let (bx, dynamic) = authored(rec, solver);
            let home = [bx[0], bx[1], bx[2]];
            self.home[r] = home;
            if self.is_dynamic[r] != dynamic {
                self.is_dynamic[r] = dynamic;
                membership = true;
            }
            self.rows[r].set_half([bx[3], bx[4], bx[5]]);
            if !dynamic || !moved {
                // A dynamic row is placed below when the runtime moved.
                let rt = if dynamic {
                    runtime.runtime(key.0)
                } else {
                    None
                };
                let (centre, spin) = placed(home, rt.as_ref());
                self.rows[r].place(centre, spin);
            }
        }
        if membership {
            self.dynamic.clear();
            let flags = &self.is_dynamic;
            self.dynamic
                .extend((0..n as u32).filter(|&r| flags[r as usize]));
        }
        if moved {
            for &r in &self.dynamic {
                let r = r as usize;
                let rt = runtime.runtime(self.keys[r].0);
                let (centre, spin) = placed(self.home[r], rt.as_ref());
                self.rows[r].place(centre, spin);
            }
            self.rows_moved = self.dynamic.len();
        }
    }

    /// How many brushes there are.
    pub fn count(&self) -> usize {
        self.rows.len()
    }

    /// Every brush's row, in store order.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }
}

/// Bring `table` into line with the frame just simulated (or the editor's).
/// `solver` is the session's shape cache in Play; the editor's frame (no
/// session) solves with a cache of its own.
pub fn publish(
    world: &World,
    solver: Option<&dyn Solver>,
    runtime: &dyn MoverRuntime,
    table: &mut BrushTable,
) {
    let own;
    let playing = solver.is_some();
    let solver = match solver {
        Some(s) => s,
        None => {
            own = GeoCache::new();
            &own
        }
    };
    table.sync(world, solver, runtime, playing);
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_geometry::brush::Solve;
    use fio_physics::{RuntimeTable, Still};

    fn world(brushes: &str) -> World {
        let doc = fio_json::parse(&format!(
            r#"{{"version":5,"brushes":{brushes},"things":[]}}"#
        ))
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    #[test]
    fn a_box_is_pos_and_half_size() {
        // tests/test_render_table.py: a box row's bounds are pos, size / 2.
        let w = world(r#"[{"id":"a","pos":[1,2,3],"size":[10,20,31]},{"id":"b","hidden":true}]"#);
        let rows = rows(&w, &Solve, &Still);
        assert_eq!(rows[0].bounds, [1.0, 2.0, 3.0, 5.0, 10.0, 15.5]);
        assert_eq!(rows[0].rot, [0.0; 4]);
        assert!(!rows[0].hidden);
        // No pos, no size: brush_placement's defaults.
        assert_eq!(rows[1].bounds, [0.0, 0.0, 0.0, 32.0, 32.0, 32.0]);
        assert!(rows[1].hidden);
    }

    #[test]
    fn a_mover_takes_its_runtime_centre_and_spin() {
        // MoverTable.publish: centre from the pose, half-extents authored,
        // rot = (axis, angle) only while the angle is non-zero.
        let w = world(
            r#"[{"id":"m","pos":[0,0,0],"size":[8,8,8],"is_mover":true},{"id":"s","pos":[5,0,0],"size":[2,2,2]}]"#,
        );
        let mut table = RuntimeTable::default();
        table.set(
            w.brushes.handle(0),
            Runtime::spun([1.0, 2.0, 3.0], [0.0, 1.0, 0.0], 45.0),
        );
        // A static brush is never asked about, whatever the source says.
        table.set(w.brushes.handle(1), Runtime::moved([9.0, 9.0, 9.0]));
        let got = rows(&w, &Solve, &table);
        assert_eq!(got[0].bounds, [1.0, 2.0, 3.0, 4.0, 4.0, 4.0]);
        assert_eq!(got[0].rot, [0.0, 1.0, 0.0, 45.0]);
        assert_eq!(got[1].bounds, [5.0, 0.0, 0.0, 1.0, 1.0, 1.0]);

        table.set(w.brushes.handle(0), Runtime::moved([1.0, 2.0, 3.0]));
        let got = rows(&w, &Solve, &table);
        assert_eq!(got[0].rot, [0.0; 4]);
    }

    /// The table against a full rebuild, to the bit (`{:?}` tells `-0.0`).
    fn assert_full(w: &World, runtime: &dyn MoverRuntime, table: &BrushTable) {
        assert_eq!(table.count(), w.brushes.len());
        assert_eq!(
            format!("{:?}", table.rows()),
            format!("{:?}", rows(w, &Solve, runtime))
        );
    }

    #[test]
    fn incremental_frames_equal_a_full_rebuild() {
        // tests/test_render_table.py (journalled refresh, reconcile on
        // add/remove) and tests/test_mover_table.py (publish writes movers).
        let mut w = world(
            r#"[{"id":"a","pos":[1,2,3],"size":[2,4,6]},
                {"id":"m","pos":[0,0,0],"size":[8,8,8],"is_mover":true},
                {"id":"c","pos":[7,0,0],"size":[2,2,2]}]"#,
        );
        let mut table = RuntimeTable::default();
        let mut frame = BrushTable::default();
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_eq!(frame.rows_resolved, 3);
        assert_full(&w, &table, &frame);

        // Nothing changed: nothing is read or written.
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_eq!(frame.rows_resolved, 0);
        assert_eq!(frame.rows_moved, 0);

        // The mover moves: only the dynamic row is re-read.
        let m = w.brushes.handle(1);
        table.set(m, Runtime::spun([1.0, 5.0, 3.0], [0.0, 1.0, 0.0], 30.0));
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_eq!(frame.rows_resolved, 0);
        assert_eq!(frame.rows_moved, 1);
        assert_full(&w, &table, &frame);

        // A journalled write (I/O Hide, Big World parking) re-resolves its row.
        let c = w.brushes.handle(2);
        w.set_brush_field(c, "hidden", Value::Bool(true));
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_eq!(frame.rows_resolved, 1);
        assert_eq!(frame.rows_moved, 0);
        assert_full(&w, &table, &frame);

        // An edited mover keeps its runtime centre and takes its new extent.
        w.set_brush_field(m, "size", fio_json::parse("[2,2,2]").unwrap());
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_eq!(frame.rows_resolved, 1);
        assert_full(&w, &table, &frame);

        // A brush becomes dynamic, one is removed, one is appended.
        w.set_brush_field(c, "is_door", Value::Bool(true));
        table.set(c, Runtime::moved([0.5, 0.5, 0.5]));
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_full(&w, &table, &frame);
        let a = w.brushes.handle(0);
        w.remove_brush(a);
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_full(&w, &table, &frame);
        let rec = fio_json::parse(r#"{"id":"z","pos":[9,9,9],"size":[4,4,4]}"#).unwrap();
        w.add_brush(rec.as_object().unwrap().clone());
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_full(&w, &table, &frame);

        // Stop: the editor's frame, with no runtime source, is authored again.
        publish(&w, None, &Still, &mut frame);
        assert_full(&w, &Still, &frame);
    }

    /// Two worlds give their first brush one handle and one revision.
    #[test]
    fn another_worlds_brush_is_not_taken_for_the_last_ones() {
        let (one, two) = (
            world(r#"[{"id":"a","pos":[1,2,3],"size":[2,2,2]}]"#),
            world(r#"[{"id":"b","pos":[9,9,9],"size":[4,4,4]}]"#),
        );
        assert_eq!(one.brushes.handle(0), two.brushes.handle(0));
        let mut table = BrushTable::default();
        for w in [&one, &two, &one] {
            table.sync(w, &GeoCache::new(), &Still, false);
            assert_eq!(table.rows(), rows(w, &GeoCache::new(), &Still));
        }
    }
}
