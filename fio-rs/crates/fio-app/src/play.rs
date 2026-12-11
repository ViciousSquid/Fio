//! First-person Play on the live world, driven by the existing
//! `fio_physics::Player` and `SpatialGrid` (no second physics system).
//!
//! Python references:
//! * spawn — `engine/qt_game_view.py::toggle_play_mode`:
//!   `Player(x, z, radians(90 - angle) + pi)`, then `pos.y = start.y`;
//! * which start — `engine/player_starts.py::pick_start` (the primary,
//!   else the earliest-created);
//! * input — `engine/logic_player.py::update_primary`: mouse 0.002 rad/px
//!   applied per tick, pitch clamped to ±1.5, W/S → `move_dir.z`, A/D →
//!   `move_dir.x` (+1 is A), Space jump, C crouch, Shift sprint;
//! * void exit — `LogicPlayer.kill_height` / `_place_void_exit`: the lowest
//!   collision brush minus `KILL_MARGIN` (1024), respawn at the start;
//! * fixed tick — the logic thread steps at 60 Hz.

use std::f64::consts::PI;

use fio_geometry::GeoCache;
use fio_json::Value;
use fio_physics::{MoveInput, Player, Scene, SpatialGrid, Still};
use fio_world::{Handle, Mode, World};

pub const TICK_HZ: f64 = 60.0;
pub const TICK_DT: f64 = 1.0 / TICK_HZ;
/// At most this many ticks per frame; a longer stall drops time instead of
/// spiralling (the simulation slows rather than freezing the window).
pub const MAX_TICKS_PER_FRAME: u32 = 8;
/// `engine/logic_player.py::update_primary`.
pub const MOUSE_SENSITIVITY: f64 = 0.002;
pub const PITCH_LIMIT: f64 = 1.5;
/// `LogicPlayer.KILL_MARGIN`.
pub const KILL_MARGIN: f64 = 1024.0;

/// A PlayerStart as Play reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub pos: [f64; 3],
    /// Authored editor angle in degrees (0 = east).
    pub angle: f64,
    pub row: usize,
}

fn creation_key(row_pos: usize, props: &fio_json::Map) -> (u8, i64, usize) {
    match props.get("creation_index") {
        Some(Value::Int(i)) => (0, *i, row_pos),
        _ => (1, 0, row_pos),
    }
}

/// `pick_start(starts)` without a name: the earliest-created primary, else
/// the earliest-created start.
pub fn pick_start(world: &World) -> Option<Start> {
    let t = &world.things;
    let starts: Vec<usize> = (0..t.len()).filter(|&r| &*t.kind[r] == "playerstart").collect();
    let primaries: Vec<usize> =
        starts.iter().copied().filter(|&r| matches!(t.props[r].get("primary"), Some(Value::Bool(true)))).collect();
    let pool = if primaries.is_empty() { &starts } else { &primaries };
    let (pos_in_list, row) = pool
        .iter()
        .map(|&r| (starts.iter().position(|&s| s == r).unwrap(), r))
        .min_by_key(|&(i, r)| creation_key(i, &t.props[r]))?;
    let _ = pos_in_list;
    let angle = t.props[row].get("angle").and_then(Value::as_f64).unwrap_or(0.0);
    Some(Start { pos: t.pos[row].to_array(), angle, row })
}

/// The game angle for an authored PlayerStart angle.
pub fn game_angle(authored_deg: f64) -> f64 {
    (90.0 - authored_deg).to_radians() + PI
}

/// `Player(x, z, angle)` then `pos.y = start.y`.
pub fn spawn(start: &Start) -> Player {
    let mut p = Player::new(start.pos[0], start.pos[2], game_angle(start.angle), true);
    p.pos.y = start.pos[1] as f32;
    p.respawn_point = Some(start.pos);
    p
}

/// Held keys for one tick (`logic_player` key set).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub crouch: bool,
    pub sprint: bool,
}

impl Held {
    /// `move_dir` and the flags, exactly as `update_primary` builds them.
    pub fn to_move(self) -> MoveInput {
        let mut m = MoveInput::default();
        if self.forward {
            m.z += 1.0;
        }
        if self.back {
            m.z -= 1.0;
        }
        if self.left {
            m.x += 1.0;
        }
        if self.right {
            m.x -= 1.0;
        }
        m.jump = self.jump;
        m.crouch = self.crouch;
        m.sprint = self.sprint;
        m
    }
}

/// A first-person camera: eye position and look direction (Y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub pos: [f64; 3],
    /// Game angle (radians; direction `(sin a, cos a)` on XZ).
    pub angle: f64,
    pub pitch: f64,
}

impl Eye {
    /// `get_view_matrix`'s direction: `(sin a·cos p, sin p, cos a·cos p)`.
    pub fn dir(&self) -> [f64; 3] {
        [self.angle.sin() * self.pitch.cos(), self.pitch.sin(), self.angle.cos() * self.pitch.cos()]
    }
}

/// One Play session over the app's world. Holds the collision grid built
/// from that world (subscribed to its brush journal) — not a copy of it.
pub struct PlaySession {
    pub player: Player,
    pub grid: SpatialGrid,
    solver: GeoCache,
    movers: Vec<Handle>,
    doors: Vec<Handle>,
    pub start: Start,
    pub kill_height: f64,
    accumulator: f64,
    pub ticks: u64,
    /// Mouse motion since the last tick (pixels), consumed by the next tick.
    pending_mouse: (f64, f64),
    /// Eye before and after the latest tick, for render interpolation.
    prev_eye_pos: [f64; 3],
}

impl PlaySession {
    /// Enter Play: file the world's brushes into the grid, spawn at the
    /// start. `None` when the map has no PlayerStart.
    pub fn start(world: &mut World) -> Option<PlaySession> {
        let start = pick_start(world)?;
        let solver = GeoCache::new();
        let mut grid = SpatialGrid::new();
        grid.populate(world, &Still, &solver);
        let store = &world.brushes;
        let flag = |r: usize, k: &str| store.records[r].get(k).is_some_and(Value::truthy);
        let movers = (0..store.len()).filter(|&r| flag(r, "is_mover")).map(|r| store.handle(r)).collect();
        let doors = (0..store.len()).filter(|&r| flag(r, "is_door")).map(|r| store.handle(r)).collect();
        let kill_height = kill_height(&grid, start.pos[1]);
        let mut player = spawn(&start);
        player.kill_height = kill_height;
        world.mode = Mode::Play;
        let mut s = PlaySession {
            player,
            grid,
            solver,
            movers,
            doors,
            start,
            kill_height,
            accumulator: 0.0,
            ticks: 0,
            pending_mouse: (0.0, 0.0),
            prev_eye_pos: [0.0; 3],
        };
        s.prev_eye_pos = s.eye_now().pos;
        Some(s)
    }

    /// Leave Play (the world goes back to Edit; nothing was written to it).
    pub fn stop(self, world: &mut World) {
        world.mode = Mode::Edit;
    }

    pub fn add_mouse(&mut self, dx: f64, dy: f64) {
        self.pending_mouse.0 += dx;
        self.pending_mouse.1 += dy;
    }

    /// One fixed tick: look from the consumed mouse delta, then physics.
    pub fn tick(&mut self, world: &World, held: Held) {
        let (dx, dy) = std::mem::take(&mut self.pending_mouse);
        let p = &mut self.player;
        p.angle -= dx * MOUSE_SENSITIVITY;
        p.pitch = (p.pitch - dy * MOUSE_SENSITIVITY).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        p.kill_height = self.kill_height;
        p.respawn_point = Some(self.start.pos);
        self.prev_eye_pos = self.eye_now().pos;
        let scene = Scene {
            world,
            grid: Some(&self.grid),
            movers: &self.movers,
            doors: &self.doors,
            runtime: &Still,
            terrain: None,
            solver: &self.solver,
            gravity: None,
            zero_g: false,
        };
        self.player.update(TICK_DT, held.to_move(), &scene);
        self.ticks += 1;
    }

    /// Advance by `elapsed` real seconds at a fixed 60 Hz; returns the
    /// number of ticks run. Frame rate never changes the trajectory: the
    /// same total time gives the same ticks.
    pub fn advance(&mut self, world: &World, elapsed: f64, held: Held) -> u32 {
        self.accumulator += elapsed.max(0.0);
        let mut n = 0;
        while self.accumulator >= TICK_DT {
            if n == MAX_TICKS_PER_FRAME {
                self.accumulator = 0.0;
                break;
            }
            self.accumulator -= TICK_DT;
            self.tick(world, held);
            n += 1;
        }
        n
    }

    /// The eye exactly at the latest tick.
    pub fn eye_now(&self) -> Eye {
        let p = &self.player;
        let pos = [p.pos.x as f64, p.pos.y as f64 + p.view_height(), p.pos.z as f64];
        Eye { pos, angle: p.angle, pitch: p.pitch }
    }

    /// The eye to render: position interpolated between the last two ticks
    /// by the unspent fraction of a tick, look including mouse motion not
    /// yet consumed (the next tick applies exactly this), so looking is
    /// immediate at any frame rate while movement stays on the fixed tick.
    pub fn render_eye(&self) -> Eye {
        let now = self.eye_now();
        let t = (self.accumulator / TICK_DT).clamp(0.0, 1.0);
        let mut pos = [0.0; 3];
        for k in 0..3 {
            pos[k] = self.prev_eye_pos[k] + (now.pos[k] - self.prev_eye_pos[k]) * t;
        }
        let angle = now.angle - self.pending_mouse.0 * MOUSE_SENSITIVITY;
        let pitch = (now.pitch - self.pending_mouse.1 * MOUSE_SENSITIVITY).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        Eye { pos, angle, pitch }
    }

    /// Feet height (bottom of the hull).
    pub fn feet(&self) -> f64 {
        self.player.pos.y as f64 - self.player.half.y as f64
    }

    /// How deep the hull is inside any box it collides with as a box (0
    /// when clear).
    pub fn penetration(&self) -> f64 {
        let p = &self.player;
        let (lo, hi) = (p.pos - p.half, p.pos + p.half);
        let mut worst = 0.0f64;
        for r in self.grid.get_potential_colliders(lo, hi) {
            let c = self.grid.collider(r);
            if !c.blocks_player || c.shape.is_some() {
                continue;
            }
            let b = c.aabb;
            let d = [
                hi.x as f64 - b[0],
                b[3] - lo.x as f64,
                hi.y as f64 - b[1],
                b[4] - lo.y as f64,
                hi.z as f64 - b[2],
                b[5] - lo.z as f64,
            ];
            worst = worst.max(d.iter().copied().fold(f64::INFINITY, f64::min));
        }
        worst
    }
}

/// `LogicPlayer.kill_height`: the lowest point of the collision brushes and
/// the start, minus `KILL_MARGIN`.
pub fn kill_height(grid: &SpatialGrid, start_y: f64) -> f64 {
    let low = (0..grid.len() as u32).map(|r| grid.row_bounds(r)[1]).filter(|v| v.is_finite()).fold(start_y, f64::min);
    low - KILL_MARGIN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_angle_matches_python() {
        // radians(90 - 0) + pi = 3pi/2 (faces -x).
        assert!((game_angle(0.0) - 1.5 * PI).abs() < 1e-12);
        assert!((game_angle(90.0) - PI).abs() < 1e-12);
    }

    #[test]
    fn held_keys_build_move_dir() {
        let m = Held { forward: true, left: true, ..Default::default() }.to_move();
        assert_eq!((m.x, m.z), (1.0, 1.0));
        let m = Held { back: true, right: true, sprint: true, ..Default::default() }.to_move();
        assert_eq!((m.x, m.z, m.sprint), (-1.0, -1.0, true));
        let m = Held { forward: true, back: true, ..Default::default() }.to_move();
        assert_eq!(m.z, 0.0);
    }

    #[test]
    fn eye_dir_is_view_matrix_dir() {
        let e = Eye { pos: [0.0; 3], angle: 0.0, pitch: 0.0 };
        let d = e.dir();
        assert!((d[2] - 1.0).abs() < 1e-12 && d[0].abs() < 1e-12);
    }
}
