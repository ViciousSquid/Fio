//! Play-mode simulation support for the Fio engine.
//!
//! The currently ported modules provide the entity index, per-tick input
//! latch, deterministic trace hashing, and reversible runtime-write log.
//! They are exposed as crate modules so they are compiled and tested by the
//! workspace. The complete simulation scheduler and session orchestration
//! remain future integration work.

pub mod index;
pub mod input;
pub mod sha256;
pub mod session;
pub mod writes;

pub use session::{Eye, Held, PlaySession, Start, TICK_DT, TICK_HZ};
