//! Player movement constants (`engine/constants.py`, Quake 2's pmove rules).
//! All are Python floats, so `f64`.

pub const TILE_SIZE: f64 = 50.0;
/// Standing collision hull `(width, height, depth)`.
pub const PLAYER_HULL_SIZE: (f64, f64, f64) = (TILE_SIZE, TILE_SIZE * 2.0, TILE_SIZE);

pub const JUMP_STRENGTH: f64 = 270.0;
pub const TERMINAL_VELOCITY: f64 = -800.0;

pub const CL_FORWARDSPEED: f64 = 200.0;
pub const CL_SIDESPEED: f64 = 200.0;
pub const CL_RUN_SCALE: f64 = 2.0;

pub const PM_STOPSPEED: f64 = 100.0;
pub const PM_MAXSPEED: f64 = 300.0;
pub const PM_DUCKSPEED: f64 = 100.0;
pub const PM_ACCELERATE: f64 = 10.0;
pub const PM_AIRACCELERATE: f64 = 1.0;
pub const PM_FRICTION: f64 = 6.0;
pub const PM_GROUND_NORMAL: f64 = 0.7;

pub const PM_LAND_SPEED: f64 = -200.0;
pub const PM_HARD_LAND_SPEED: f64 = -400.0;
pub const PM_LAND_TIME: f64 = 18.0 * 0.008;
pub const PM_HARD_LAND_TIME: f64 = 25.0 * 0.008;

pub const PM_DUCK_HEIGHT_FRACTION: f64 = 28.0 / 56.0;
pub const PM_DUCK_EYE_FRACTION: f64 = 22.0 / 46.0;
pub const PM_SPRINT_SCALE: f64 = PM_MAXSPEED / CL_FORWARDSPEED;

pub const WATER_SWIM_SPEED_MULT: f64 = 0.55;
pub const WATER_VERTICAL_SPEED_MULT: f64 = 0.85;
pub const WATER_DRAG: f64 = 5.5;
pub const WATER_WADE_SPEED_MULT: f64 = 0.75;
pub const WATER_MAX_SINK_SPEED: f64 = -240.0;
pub const WATERJUMP_MAX_CLIMB: f64 = 120.0;
pub const WATERJUMP_EDGE_ABOVE_SURFACE: f64 = 48.0;
pub const WATERJUMP_MAX_BOOST: f64 = 360.0;

/// `engine/player.py` zero-g constants.
pub const ZERO_G_THRUST: f64 = 260.0;
pub const ZERO_G_PUSH: f64 = 900.0;
pub const ZERO_G_MAX_SPEED: f64 = 420.0;
pub const ZERO_G_DRAG: f64 = 0.35;
