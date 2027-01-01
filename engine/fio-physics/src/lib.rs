//! Fio's collision spatial grid and player movement.
//!
//! Python reference: `engine/spatial_grid.py` ([`grid`]), `engine/player.py`
//! ([`player`]), `engine/constants.py` ([`constants`]),
//! `engine/physics/rules.py`, `setting.py`, `brush_body.py`
//! ([`rules`], [`setting`], [`brush_body`]).
//!
//! # Inputs the simulation supplies
//!
//! * [`MoverRuntime`] -- where each mover and door is now (its runtime
//!   transform) and a generation stamp;
//! * [`Terrain`] -- the solid terrain's height;
//! * the world itself (`fio_world::World`), whose change journal keeps the
//!   grid's rows current ([`SpatialGrid::sync`]).
//!
//! # Precision
//!
//! The Python player keeps `pos`, `velocity` and `_half` in PyGLM `vec3`s,
//! which store **`f32`**. Reading a component yields a Python float (the
//! exact `f32` value), and arithmetic on components is **`f64`** until the
//! result is stored back into the vector, where it is rounded to `f32`.
//! Whole-vector operations (`pos - half`, `forward * s`, `glm.length`) are
//! `f32`, with any Python-float scalar converted to `f32` first. Angles,
//! pitch, timers, gravity, `delta`, the hull sizes and the eye heights are
//! Python floats (`f64`). Brush boxes come in two precisions:
//! `brush_aabb_bounds` (what the player's AABB passes and line of sight
//! test) is computed through `glm.vec3` and so holds `f32` values;
//! `world_bounds` (the grid's batched and AI queries, step-up tops, water)
//! is `f64`. Convex planes, frames and capsule arithmetic are `f64` on
//! `f32` inputs. [`num`] has the helpers; [`Player`] applies them value by
//! value, so its trajectory is bitwise the Python one given the same libm
//! (`sin`/`cos`) and a correctly rounded `math.hypot` (CPython >= 3.10).
//! The one platform caveat: PyGLM's compiled `f32` code must not contract
//! `a*b+c` into an FMA; GLM's dot product multiplies into a temporary
//! first, which prevents it.

pub mod brush_body;
pub mod classify;
pub mod collision_file;
pub mod collision_simplify;
pub mod constants;
pub mod gravity_frame;
pub mod gravity_volumes;
pub mod grid;
pub mod grid_prep;
pub mod inputs;
pub mod mesh;
pub mod mesh_columns;
pub mod model_mesh;
pub mod num;
pub mod obj;
pub mod player;
pub mod portal_holes;
pub mod rigid;
pub mod rules;
pub mod setting;
pub mod smoke;
pub mod soma;
pub mod travel;

pub use gravity_frame::{frame_for, GravityFrame};
pub use gravity_volumes::{GravityState, GravityVolumes};
pub use grid::{Collider, GridOptions, Shape, SpatialGrid};
pub use inputs::{FlatTerrain, MoverRuntime, RuntimeTable, Still, Terrain, WallPush};
pub use mesh::{MeshProxy, MeshWorld};
pub use player::{Extras, Ground, MoveInput, Moving, Player, Reach, Scene};
pub use portal_holes::PortalHole;
