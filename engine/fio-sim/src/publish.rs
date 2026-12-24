//! The published tables of a frame: every brush's row and every thing's, as
//! the simulation has them after a tick.
//!
//! Python publishes two struct-of-arrays tables per frame
//! (`engine/render_table.py::RenderTable` for brushes,
//! `engine/entity_table.py::EntityTable` for things) through
//! `engine/threaded_game_state.py`. Here they are typed rows. The renderer
//! keeps an [`EntityTable`] of its own and draws from it; a [`Frame`] is for
//! who looks at both tables at once: the Debug Tables window and the parity
//! harness, which alone turns them into the bytes Python's trace hashes
//! (`fio_diff::numpy`).

use crate::brush_table::BrushTable;
use crate::entity_table::EntityTable;

/// Both tables, kept from frame to frame so that only what changed is read
/// again ([`crate::PlaySession::publish`]).
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub brushes: BrushTable,
    pub entities: EntityTable,
}
