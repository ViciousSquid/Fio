//! Play-mode simulation support for the Fio engine.
//!
//! The session owns the authoritative Play lifecycle, fixed 60 Hz scheduler,
//! entity index, input latch, I/O dispatcher, trigger runtime and reversible
//! runtime-write log. The concrete I/O host borrows the live fio-world tables;
//! the application remains a presentation layer. Sliding mover/door motion is
//! session-owned; path/swing motion, combat, plugins, full renderer integration and
//! full trace parity remain later milestones.

mod host;
mod model_proxies;
pub mod index;
pub mod input;
pub mod movers;
pub mod session;
pub mod sha256;
pub mod writes;

pub use session::{Eye, Held, PlaySession, Start, TICK_DT, TICK_HZ};
