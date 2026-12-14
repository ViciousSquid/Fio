//! Play-mode simulation support for the Fio engine.
//!
//! The session owns the authoritative Play lifecycle, fixed 60 Hz player
//! scheduler, entity index, input latch and reversible runtime-write log.
//! Gameplay systems (I/O dispatch, movers, triggers, monster updates and
//! render-table publication) are integrated in later milestones.

pub mod brush_table;
pub mod gameplay;
pub mod index;
pub mod input;
pub mod interact;
pub mod io_host;
pub mod movers;
pub mod publish;
pub mod session;
pub mod sha256;
pub mod writes;

pub use session::{Eye, Held, PlaySession, Start, TICK_DT, TICK_HZ};
