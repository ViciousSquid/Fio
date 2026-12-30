//! Play-mode simulation support for the Fio engine.
//!
//! The session owns the authoritative Play lifecycle, fixed 60 Hz player
//! scheduler, entity index, input latch and reversible runtime-write log.
//! Gameplay systems (I/O dispatch, movers, triggers, monster updates and
//! render-table publication) are integrated in later milestones.

mod approach;
pub mod assets;
mod base64;
pub mod body_transit;
pub mod brush_bodies;
pub mod brush_table;
pub mod carried_over;
pub mod character;
pub mod colour_fades;
pub mod cutscene;
pub mod cutscene_images;
pub mod debug_tables;
pub mod decal_text;
pub mod dolly_zoom;
pub mod effect_render;
pub mod entity_rows;
pub mod entity_table;
pub mod game_host;
pub mod game_keys;
pub mod gameplay;
pub mod goals;
pub mod groups;
pub mod gui;
pub mod gui_edit;
pub mod gui_models;
pub mod hurt_numbers;
pub mod gui_on_screen;
pub mod gui_runtime;
pub mod hd_sky;
pub mod hits;
pub mod hud;
pub mod index;
pub mod input;
pub mod interact;
pub mod io_host;
mod io_sounds;
pub mod io_world_inputs;
#[cfg(test)]
mod kept_lists;
pub mod light_paths;
pub mod how_light;
mod live_values;
#[cfg(test)]
mod loop_cost;
pub mod map_edits;
pub mod model_bounds;
pub mod model_cache;
pub mod model_collision;
pub mod model_file;
pub mod model_rotate;
pub mod monster_arms;
pub mod monster_physics;
pub mod monsters;
pub mod motion;
pub mod movers;
pub mod nav;
pub mod obj_bounds;
pub mod parenting;
pub mod phys_console;
pub mod pick;
pub mod placed_cache;
pub mod play_camera;
pub mod players;
pub mod plugin_events;
pub mod portals;
pub mod props;
pub mod publish;
pub mod reach;
pub mod receptacles;
pub mod ride_spin;
pub mod runner;
pub mod savegame;
pub mod savegame_bodies;
pub mod sections;
pub mod session;
pub use fio_format::sha256;
pub mod pil_resize;
pub mod sky_cycle;
pub mod sounds;
pub mod splitflap;
pub mod swallow;
pub mod swaps;
pub mod texture_light;
mod unseen;
pub mod variations;
pub mod views;
pub mod watch;
pub mod writes;

pub use session::{Eye, Held, PlaySession, Start, TICK_DT, TICK_HZ};
pub mod combat;
pub mod explosions;
pub mod items;
pub mod pickups;
pub mod pictures;
pub mod streaming;
mod targets;
pub mod sight_fade;
pub mod terrain;
pub mod ahead;
pub mod together;
pub mod together_link;
