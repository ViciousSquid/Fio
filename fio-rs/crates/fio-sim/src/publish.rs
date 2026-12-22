//! The published frame: what the renderer borrows after a tick.
//!
//! Python publishes two struct-of-arrays tables per frame
//! (`engine/render_table.py::RenderTable` for brushes,
//! `engine/entity_table.py::EntityTable` for things) through
//! `engine/threaded_game_state.py`. `tools/trace_play.py` folds a fixed set
//! of their columns into its digest, as raw little-endian bytes
//! (`ndarray.tobytes()` of the first `count` rows).
//!
//! [`Frame`] holds those columns by name, as exactly those bytes, so parity
//! is a byte comparison and the systems that publish them stay independent:
//! each publisher writes its own columns with [`Frame::set`].
//!
//! Column names (the trace fixture's `hash` keys):
//!
//! | name | Python | dtype, row shape |
//! |---|---|---|
//! | `brush_bounds` | `RenderTable.bounds[:count]` | f64 x6 |
//! | `brush_rot` | `RenderTable.rot[:count]` | f32 x4 |
//! | `brush_hidden` | `RenderTable.hidden[:count]` | bool |
//! | `pos` … `model_recipe_id` | `EntityTable.<name>[:count]` | see `entity_table.py::_COLUMNS` |
//! | `visible` | `state.visible_thing_slots` as `<i8` | i64 |

/// Brush-table columns `trace_play` digests, in digest order.
pub const BRUSH_COLUMNS: [&str; 3] = ["brush_bounds", "brush_rot", "brush_hidden"];

/// Entity-table columns `trace_play` digests (`tools/trace_play.py::COLUMNS`),
/// in digest order, followed by the visible thing slots.
pub const ENTITY_COLUMNS: [&str; 11] = [
    "pos",
    "hidden",
    "class_bits",
    "sprite_key_id",
    "sprite_size",
    "monster_angle",
    "model_base_matrix",
    "render_alpha",
    "sprite_fixed_yaw",
    "model_recipe_id",
    "visible",
];

/// One published frame's digested columns.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    /// `RenderTable.count`: published brush rows.
    pub brush_count: usize,
    /// `EntityTable.count`: published entity rows.
    pub entity_count: usize,
    /// The persistent entity table the entity columns are published from.
    pub entity_table: crate::entity_table::EntityTable,
    columns: Vec<(&'static str, Vec<u8>)>,
    /// What the brush publisher remembers between frames (which rows the
    /// brush columns hold), so it rewrites only the rows that changed.
    pub brush_table: crate::brush_table::BrushTable,
}

impl Frame {
    /// Replace a column's bytes.
    pub fn set(&mut self, name: &'static str, bytes: Vec<u8>) {
        match self.columns.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = bytes,
            None => self.columns.push((name, bytes)),
        }
    }

    /// A column's buffer for in-place rewriting (created empty when absent),
    /// so an incremental publisher patches rows without reallocating.
    pub fn column_mut(&mut self, name: &'static str) -> &mut Vec<u8> {
        let i = match self.columns.iter().position(|(n, _)| *n == name) {
            Some(i) => i,
            None => {
                self.columns.push((name, Vec::new()));
                self.columns.len() - 1
            }
        };
        &mut self.columns[i].1
    }

    /// The columns published, in the order they first were.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.columns.iter().map(|(n, _)| *n)
    }

    /// A column's bytes, if a publisher wrote it.
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.columns
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, b)| b.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_replaces_and_get_reads() {
        let mut f = Frame::default();
        assert!(f.get("pos").is_none());
        f.set("pos", vec![1, 2]);
        f.set("pos", vec![3]);
        assert_eq!(f.get("pos"), Some(&[3u8][..]));
    }
}
