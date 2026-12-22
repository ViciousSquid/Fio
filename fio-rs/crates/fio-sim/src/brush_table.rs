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
//! key moved is re-resolved from its record and its 65 bytes are patched in
//! place in the frame's columns, and the dynamic rows (movers, doors,
//! physics brushes) have their centre and spin re-read only when the runtime
//! generation moves, from their cached authored centre (no shape is solved
//! again). A frame in which nothing changed allocates nothing and writes
//! nothing. The bytes are those of a full rebuild ([`rows`]), which the unit
//! tests check.
//!
//! `tools/trace_play.py::_digest` hashes `table.<column>[:table.count]` as
//! C-contiguous little-endian bytes; [`publish`] keeps exactly those bytes
//! under `brush_bounds`, `brush_rot` and `brush_hidden`.

use crate::publish::Frame;
use fio_geometry::brush::Solver;
use fio_geometry::placement::{self, Runtime};
use fio_geometry::GeoCache;
use fio_json::{Map, Value};
use fio_physics::MoverRuntime;
use fio_world::{Handle, World};

const BOUNDS_ROW: usize = 6 * 8;
const ROT_ROW: usize = 4 * 4;

/// One brush's row of the three warm columns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    /// `(cx, cy, cz, hx, hy, hz)`.
    pub bounds: [f64; 6],
    /// `(ax, ay, az, angle_degrees)`; all zeros when the brush is not turned.
    pub rot: [f32; 4],
    pub hidden: bool,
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

/// `RenderTable._resolve_warm_rows` for one brush. `runtime` is the brush's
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
            resolve_row(rec, solver, rt.as_ref())
        })
        .collect()
}

/// The three columns as `ndarray.tobytes()` gives them.
pub fn column_bytes(rows: &[Row]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut bounds = vec![0u8; rows.len() * BOUNDS_ROW];
    let mut rot = vec![0u8; rows.len() * ROT_ROW];
    let mut hidden = vec![0u8; rows.len()];
    for (r, row) in rows.iter().enumerate() {
        write_centre(
            &mut bounds,
            r,
            [row.bounds[0], row.bounds[1], row.bounds[2]],
        );
        write_half(
            &mut bounds,
            r,
            [row.bounds[3], row.bounds[4], row.bounds[5]],
        );
        write_rot(&mut rot, r, row.rot);
        hidden[r] = row.hidden as u8;
    }
    (bounds, rot, hidden)
}

#[inline]
fn write_f64x3(column: &mut [u8], at: usize, v: [f64; 3]) {
    for (k, x) in v.iter().enumerate() {
        column[at + k * 8..at + k * 8 + 8].copy_from_slice(&x.to_le_bytes());
    }
}

#[inline]
fn write_centre(bounds: &mut [u8], row: usize, v: [f64; 3]) {
    write_f64x3(bounds, row * BOUNDS_ROW, v);
}

#[inline]
fn write_half(bounds: &mut [u8], row: usize, v: [f64; 3]) {
    write_f64x3(bounds, row * BOUNDS_ROW + 24, v);
}

#[inline]
fn write_rot(rot: &mut [u8], row: usize, v: [f32; 4]) {
    let at = row * ROT_ROW;
    for (k, x) in v.iter().enumerate() {
        rot[at + k * 4..at + k * 4 + 4].copy_from_slice(&x.to_le_bytes());
    }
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

/// What the published brush columns currently hold, so the next frame
/// rewrites only what changed. Lives on the [`Frame`] whose columns it
/// describes (`Frame::brush_table`); a fresh one rebuilds every row.
#[derive(Clone, Debug, Default)]
pub struct BrushTable {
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
    /// Rows re-resolved from their records by the last [`BrushTable::sync`]
    /// (for tests and profiling).
    pub rows_resolved: usize,
    /// Dynamic rows re-read from the runtime source by the last sync.
    pub rows_moved: usize,
}

impl BrushTable {
    /// Bring the three column buffers into line with `world` and `runtime`.
    /// `playing` tells one runtime source from another across Play start and
    /// stop (their generations are unrelated counters).
    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        world: &World,
        solver: &dyn Solver,
        runtime: &dyn MoverRuntime,
        playing: bool,
        bounds: &mut Vec<u8>,
        rot: &mut Vec<u8>,
        hidden: &mut Vec<u8>,
    ) {
        let store = &world.brushes;
        let n = store.len();
        self.rows_resolved = 0;
        self.rows_moved = 0;
        let mut membership = false;
        // A buffer that is not the one this table described (a fresh frame,
        // a column someone replaced) is rebuilt whole.
        if bounds.len() != self.keys.len() * BOUNDS_ROW
            || rot.len() != self.keys.len() * ROT_ROW
            || hidden.len() != self.keys.len()
        {
            self.keys.clear();
        }
        if self.keys.len() != n {
            membership = true;
            self.keys.resize(n, NO_ROW);
            self.home.resize(n, [0.0; 3]);
            self.is_dynamic.resize(n, false);
            bounds.resize(n * BOUNDS_ROW, 0);
            rot.resize(n * ROT_ROW, 0);
            hidden.resize(n, 0);
        }
        let stamp = (playing, runtime.generation());
        let moved = self.runtime_seen != Some(stamp);
        self.runtime_seen = Some(stamp);

        for r in 0..n {
            let key = (store.handle(r), store.revision[r]);
            if self.keys[r] == key {
                continue;
            }
            if store.is_away(r) {
                // Parked and on the disk (disk streaming): only its being
                // hidden can have changed. A table that never saw the
                // record has its stated box until it is back.
                if self.keys[r].0 != key.0 {
                    let (p, s) = (store.pos[r], store.size[r]);
                    self.home[r] = [p.x, p.y, p.z];
                    membership |= std::mem::take(&mut self.is_dynamic[r]);
                    write_centre(bounds, r, self.home[r]);
                    write_half(bounds, r, [s.x / 2.0, s.y / 2.0, s.z / 2.0]);
                    write_rot(rot, r, [0.0; 4]);
                } else if self.keys[r].1 != UNSEEN {
                    self.keys[r] = key;
                }
                if self.keys[r] != key {
                    self.keys[r] = (key.0, UNSEEN);
                }
                hidden[r] = 1;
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
            write_half(bounds, r, [bx[3], bx[4], bx[5]]);
            hidden[r] = rec.get("hidden").is_some_and(Value::truthy) as u8;
            if !dynamic || !moved {
                // A dynamic row is placed below when the runtime moved.
                let rt = if dynamic {
                    runtime.runtime(key.0)
                } else {
                    None
                };
                let (centre, spin) = placed(home, rt.as_ref());
                write_centre(bounds, r, centre);
                write_rot(rot, r, spin);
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
                write_centre(bounds, r, centre);
                write_rot(rot, r, spin);
            }
            self.rows_moved = self.dynamic.len();
        }
    }

    /// Published rows.
    pub fn count(&self) -> usize {
        self.keys.len()
    }
}

/// Publish the brush table into `frame`: `brush_count` and the three
/// digested columns, patched in place from what the frame already holds.
/// `solver` is the session's shape cache in Play; the editor's frame (no
/// session) solves with a cache of its own.
pub fn publish(
    world: &World,
    solver: Option<&dyn Solver>,
    runtime: &dyn MoverRuntime,
    frame: &mut Frame,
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
    // The buffers are moved out and back, never copied.
    let mut table = std::mem::take(&mut frame.brush_table);
    let mut bounds = std::mem::take(frame.column_mut("brush_bounds"));
    let mut rot = std::mem::take(frame.column_mut("brush_rot"));
    let mut hidden = std::mem::take(frame.column_mut("brush_hidden"));
    table.sync(
        world,
        solver,
        runtime,
        playing,
        &mut bounds,
        &mut rot,
        &mut hidden,
    );
    frame.brush_count = table.count();
    frame.set("brush_bounds", bounds);
    frame.set("brush_rot", rot);
    frame.set("brush_hidden", hidden);
    frame.brush_table = table;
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

    #[test]
    fn bytes_are_numpy_tobytes() {
        let w = world(r#"[{"id":"a","pos":[1,2,3],"size":[2,4,6],"hidden":true}]"#);
        let mut frame = Frame::default();
        publish(&w, None, &Still, &mut frame);
        assert_eq!(frame.brush_count, 1);
        let want: Vec<u8> = [1.0f64, 2.0, 3.0, 1.0, 2.0, 3.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(frame.get("brush_bounds"), Some(&want[..]));
        assert_eq!(frame.get("brush_rot"), Some(&[0u8; 16][..]));
        assert_eq!(frame.get("brush_hidden"), Some(&[1u8][..]));
    }

    /// The frame's columns against a full rebuild.
    fn assert_full(w: &World, runtime: &dyn MoverRuntime, frame: &Frame) {
        let (b, r, h) = column_bytes(&rows(w, &Solve, runtime));
        assert_eq!(frame.brush_count, w.brushes.len());
        assert_eq!(frame.get("brush_bounds"), Some(&b[..]));
        assert_eq!(frame.get("brush_rot"), Some(&r[..]));
        assert_eq!(frame.get("brush_hidden"), Some(&h[..]));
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
        let mut frame = Frame::default();
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_eq!(frame.brush_table.rows_resolved, 3);
        assert_full(&w, &table, &frame);

        // Nothing changed: nothing is read or written.
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_eq!(frame.brush_table.rows_resolved, 0);
        assert_eq!(frame.brush_table.rows_moved, 0);

        // The mover moves: only the dynamic row is re-read.
        let m = w.brushes.handle(1);
        table.set(m, Runtime::spun([1.0, 5.0, 3.0], [0.0, 1.0, 0.0], 30.0));
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_eq!(frame.brush_table.rows_resolved, 0);
        assert_eq!(frame.brush_table.rows_moved, 1);
        assert_full(&w, &table, &frame);

        // A journalled write (I/O Hide, Big World parking) re-resolves its row.
        let c = w.brushes.handle(2);
        w.set_brush_field(c, "hidden", Value::Bool(true));
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_eq!(frame.brush_table.rows_resolved, 1);
        assert_eq!(frame.brush_table.rows_moved, 0);
        assert_full(&w, &table, &frame);

        // An edited mover keeps its runtime centre and takes its new extent.
        w.set_brush_field(m, "size", fio_json::parse("[2,2,2]").unwrap());
        publish(&w, Some(&Solve), &table, &mut frame);
        assert_eq!(frame.brush_table.rows_resolved, 1);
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
}
