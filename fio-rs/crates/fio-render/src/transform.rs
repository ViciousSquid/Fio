//! Dense per-brush transform columns for a render frame.
//!
//! Python reference: `engine/render_table.py`'s `bounds` / `rot` columns
//! and `engine/mover_table.py::MoverTable.publish`. Authored centres are
//! captured when the table is built. Runtime publication changes only the
//! centre and optional spin; it never writes back to the World.

use std::collections::{HashMap, VecDeque};

use fio_geometry::brush::Solve;
use fio_geometry::placement::authored_box;
use fio_world::{Handle, World};

/// Python's `RenderTable.TRANSFORM_LOG`: enough history for readers to
/// catch up by changed slots, or a full refresh when they have fallen behind.
pub const TRANSFORM_LOG_CAPACITY: usize = 64;

/// Render-facing transform columns for one brush-row generation.
///
/// `bounds` is C-ordered `(rows, 6)`: centre xyz followed by half-extents xyz,
/// using f64 just like the Python render table. `rot` is C-ordered
/// `(rows, 4)`: axis xyz and angle in degrees, stored as f32.
#[derive(Clone, Debug, Default)]
pub struct TransformTable {
    pub bounds: Vec<f64>,
    pub rot: Vec<f32>,
    /// Stays true once any row has used a non-zero spin, matching Python.
    pub turning: bool,
    /// Changes when the handle-to-slot mapping is rebuilt.
    pub generation: u64,
    slots: HashMap<Handle, usize>,
    version: u64,
    log: VecDeque<(u64, Vec<usize>)>,
}

impl TransformTable {
    /// Build a transform table from authored rows in render-slot order.
    pub fn from_rows(rows: impl IntoIterator<Item = (Handle, [f64; 6])>) -> Self {
        let mut table = Self {
            generation: 1,
            ..Self::default()
        };
        for (handle, bounds) in rows {
            let slot = table.slots.len();
            table.slots.insert(handle, slot);
            table.bounds.extend_from_slice(&bounds);
            table.rot.extend_from_slice(&[0.0; 4]);
        }
        table
    }

    /// Build authored bounds and stable slots from the World brush order.
    pub fn from_world(world: &World) -> Self {
        Self::from_rows((0..world.brushes.len()).map(|row| {
            let handle = world.brushes.handle(row);
            let record = world.brushes.record(handle).expect("live brush row");
            (handle, authored_box(record, &Solve))
        }))
    }

    /// Rebuild the row mapping after the world's brush rows have changed.
    /// The generation invalidates any cached handle-to-slot projection.
    pub fn rebuild(&mut self, world: &World) {
        let generation = self.generation.wrapping_add(1).max(1);
        let turning = self.turning;
        *self = Self::from_world(world);
        self.generation = generation;
        self.turning |= turning;
    }

    /// Number of brush rows held by the frame table.
    pub fn rows(&self) -> usize {
        self.bounds.len() / 6
    }

    /// Render slot for a stable world handle.
    pub fn slot_of(&self, handle: Handle) -> Option<usize> {
        self.slots.get(&handle).copied()
    }

    /// Version of the transform columns.
    pub fn transform_version(&self) -> u64 {
        self.version
    }

    /// Slots written since `version`; `None` means the reader is too old
    /// and must refresh every row. An empty vector means no change.
    pub fn changes_since(&self, version: u64) -> Option<Vec<usize>> {
        if version >= self.version {
            return Some(Vec::new());
        }
        let first = self.log.front()?;
        if first.0 > version.saturating_add(1) {
            return None;
        }
        Some(
            self.log
                .iter()
                .filter(|(written, _)| *written > version)
                .flat_map(|(_, rows)| rows.iter().copied())
                .collect(),
        )
    }

    /// Write a mover/door transform. A missing rotation deliberately leaves
    /// the rotation column alone (the Python sliding-door writer contract).
    /// Returns true only when at least one stored value changed.
    pub fn write_transform(
        &mut self,
        handle: Handle,
        centre: [f64; 3],
        rotation: Option<[f32; 4]>,
    ) -> bool {
        let Some(&slot) = self.slots.get(&handle) else {
            return false;
        };
        let mut changed = false;
        let bounds = slot * 6;
        for axis in 0..3 {
            if self.bounds[bounds + axis] != centre[axis] {
                self.bounds[bounds + axis] = centre[axis];
                changed = true;
            }
        }
        if let Some(rotation) = rotation {
            let offset = slot * 4;
            if self.rot[offset..offset + 4] != rotation {
                self.rot[offset..offset + 4].copy_from_slice(&rotation);
                changed = true;
            }
            if rotation[3] != 0.0 {
                self.turning = true;
            }
        }
        if changed {
            self.version = self.version.wrapping_add(1);
            if self.version == 0 {
                self.version = 1;
                self.log.clear();
            }
            self.log.push_back((self.version, vec![slot]));
            if self.log.len() > TRANSFORM_LOG_CAPACITY {
                self.log.pop_front();
            }
        }
        changed
    }

    /// Refresh one row from its authored placement after an editor change.
    ///
    /// Unlike a structural rebuild this preserves every slot address. It
    /// updates centre + half extents and clears runtime spin; the Play
    /// session republishes any live mover/door pose later in the same frame.
    pub fn refresh_authored(&mut self, handle: Handle, bounds: [f64; 6]) -> bool {
        let Some(&slot) = self.slots.get(&handle) else {
            return false;
        };
        let start = slot * 6;
        let rotation = slot * 4;
        let mut changed = false;
        for (current, next) in self.bounds[start..start + 6].iter_mut().zip(bounds) {
            if *current != next {
                *current = next;
                changed = true;
            }
        }
        if self.rot[rotation..rotation + 4] != [0.0; 4] {
            self.rot[rotation..rotation + 4].fill(0.0);
            changed = true;
        }
        if changed {
            self.version = self.version.wrapping_add(1);
            if self.version == 0 {
                self.version = 1;
                self.log.clear();
            }
            self.log.push_back((self.version, vec![slot]));
            if self.log.len() > TRANSFORM_LOG_CAPACITY {
                self.log.pop_front();
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn handle(slot: u32, gen: u32) -> Handle {
        Handle { slot, gen }
    }

    #[test]
    fn writes_track_slots_and_keep_optional_rotation() {
        let mut table = TransformTable::from_rows([
            (handle(8, 2), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]),
            (handle(9, 4), [10.0, 20.0, 30.0, 40.0, 50.0, 60.0]),
        ]);
        assert_eq!(table.rows(), 2);
        assert_eq!(table.slot_of(handle(9, 4)), Some(1));
        assert_eq!(table.slot_of(handle(9, 3)), None);

        let before = table.transform_version();
        assert!(table.write_transform(
            handle(9, 4),
            [11.0, 22.0, 33.0],
            Some([0.0, 1.0, 0.0, 45.0]),
        ));
        assert_eq!(&table.bounds[6..9], &[11.0, 22.0, 33.0]);
        assert_eq!(&table.rot[4..8], &[0.0, 1.0, 0.0, 45.0]);
        assert!(table.turning);
        assert_eq!(table.changes_since(before), Some(vec![1]));

        let version = table.transform_version();
        assert!(!table.write_transform(handle(9, 4), [11.0, 22.0, 33.0], None));
        assert_eq!(table.transform_version(), version);
        assert_eq!(&table.rot[4..8], &[0.0, 1.0, 0.0, 45.0]);
    }

    #[test]
    fn authored_refresh_updates_one_row_and_clears_runtime_spin() {
        use fio_json::{parse, Value};

        let doc = parse(
            r#"{"brushes":[
                {"id":"a","pos":[0,0,0],"size":[8,8,8]},
                {"id":"b","pos":[32,0,0],"size":[16,16,16]}
            ],"things":[]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let brush = world.brushes.handle(1);
        let mut table = TransformTable::from_world(&world);
        assert!(table.write_transform(
            brush,
            [100.0, 200.0, 300.0],
            Some([0.0, 1.0, 0.0, 45.0]),
        ));
        let version = table.transform_version();

        assert!(world.set_brush_field(
            brush,
            "pos",
            Value::vec3([64.0, 12.0, -8.0]),
        ));
        assert!(world.set_brush_field(
            brush,
            "size",
            Value::vec3([20.0, 10.0, 6.0]),
        ));
        let record = world.brushes.record(brush).unwrap();
        let expected = authored_box(record, &Solve);
        assert!(table.refresh_authored(brush, expected));

        assert_eq!(&table.bounds[6..12], &expected);
        assert_eq!(&table.rot[4..8], &[0.0; 4]);
        assert_eq!(table.changes_since(version), Some(vec![1]));
        assert_eq!(table.generation, 1);
    }

    #[test]
    fn stale_readers_are_told_to_refresh_after_log_overflow() {
        let h = handle(1, 0);
        let mut table = TransformTable::from_rows([(h, [0.0; 6])]);
        for n in 1..=TRANSFORM_LOG_CAPACITY + 2 {
            table.write_transform(h, [n as f64, 0.0, 0.0], None);
        }
        assert_eq!(table.changes_since(0), None);
        assert_eq!(
            table.changes_since(table.transform_version()),
            Some(Vec::new())
        );
    }
}
