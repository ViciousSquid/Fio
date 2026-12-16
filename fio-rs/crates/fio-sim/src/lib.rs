//! Play-mode simulation support for the Fio engine.
//!
//! The session owns the authoritative Play lifecycle, fixed 60 Hz player
//! scheduler, entity index, input latch and reversible runtime-write log.
//! Gameplay systems (I/O dispatch, movers, triggers, monster updates and
//! render-table publication) are integrated in later milestones.

pub mod assets;
pub mod body_transit;
pub mod brush_bodies;
pub mod brush_table;
pub mod cutscene;
pub mod debug_tables;
pub mod entity_rows;
pub mod effect_render;
pub mod entity_table;
pub mod gameplay;
pub mod groups;
pub mod hd_sky;
pub mod hud;
pub mod gui;
pub mod gui_models;
pub mod gui_runtime;
pub mod index;
pub mod input;
pub mod interact;
pub mod io_host;
pub mod io_world_inputs;
mod io_sounds;
pub mod model_bounds;
pub mod model_collision;
pub mod model_rotate;
pub mod monsters;
pub mod monster_physics;
pub mod movers;
pub mod obj_bounds;
pub mod phys_console;
pub mod pick;
pub mod ride_spin;
pub mod savegame_bodies;
pub mod plugin_events;
pub mod portals;
pub mod props;
pub mod publish;
pub mod runner;
pub mod session;
pub mod sky_cycle;
pub mod sounds;
pub mod sha256;
pub mod writes;

pub use session::{Eye, Held, PlaySession, Start, TICK_DT, TICK_HZ};
pub mod combat;
pub mod explosions;
pub mod items;
pub mod pickups;
pub mod streaming;
pub mod terrain;
