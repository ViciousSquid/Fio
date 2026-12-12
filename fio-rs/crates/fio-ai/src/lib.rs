//! Monster AI systems for the Fio engine.
//!
//! These modules are the Rust ports of the corresponding Python monster
//! systems. They are exposed here so the workspace build and test suite
//! compile the implementation instead of silently leaving source files
//! outside the crate.

pub mod constants;
pub mod facing;
pub mod host;
pub mod projectile;
pub mod props;
pub mod rng;
pub mod state;
pub mod table;
