//! Monster AI systems for the Fio engine.
//!
//! These modules are the Rust ports of the corresponding Python monster
//! systems. They are exposed here so the workspace build and test suite
//! compile the implementation instead of silently leaving source files
//! outside the crate.

pub mod ai;
pub mod alert;
pub mod blow;
pub mod constants;
pub mod crowd;
pub mod debug;
pub mod doors;
pub mod facing;
pub mod gravity;
pub mod host;
pub mod inventory;
pub mod jump;
pub mod leap;
pub mod mindful;
pub mod nav;
pub mod nearest;
mod nodes;
pub mod pace;
pub mod patrol;
pub mod portal_sight;
pub mod portals;
pub mod projectile;
pub mod props;
mod rest;
pub mod rng;
pub mod roll;
pub mod saved;
#[cfg(test)]
mod standing_tests;
pub mod state;
pub mod supplies;
pub mod table;
mod terrain;
mod walk;

pub use ai::{Cx, MonsterAi};
