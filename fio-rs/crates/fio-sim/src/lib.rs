//! Play-mode simulation support for the Fio engine.
//!
//! The session owns the authoritative Play lifecycle, fixed 60 Hz player
//! scheduler, entity index, input latch and reversible runtime-write log.
//! Gameplay systems (I/O dispatch, movers, triggers, monster updates and
//! render-table publication) are integrated in later milestones.

pub mod index;
pub mod input;
pub mod monsters;
pub mod publish;
pub mod session;
pub mod sha256;
pub mod writes;

pub use session::{Eye, Held, PlaySession, Start, TICK_DT, TICK_HZ};
