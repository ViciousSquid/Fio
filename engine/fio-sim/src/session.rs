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

use fio_ai::blow::Blow;
use fio_math::det;
use std::f64::consts::PI;

use crate::index::EntityIndex;
use crate::input::{Action, Keys, TickInput};
use crate::players::{PlayerSlot, Players, BESIDE, MAX_PLAYERS};
use crate::publish::Frame;
use crate::writes::{StopPolicy, WriteLog};
use fio_geometry::GeoCache;
use fio_json::Value;
use fio_physics::gravity_frame;
use fio_physics::gravity_volumes::AFFECTS_PLAYER;
use fio_physics::rules::SV_GRAVITY;
use fio_physics::{GravityState, MoveInput, Player, Scene, SpatialGrid, Still};
use fio_prof::tally;
use fio_world::{Handle, Mode, ObjectRef, World};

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
/// Further than this along an axis in a tick, a player was put where they
/// are: nothing is drawn between.
pub(crate) const PUT_THERE: f64 = 64.0;

/// A PlayerStart as Play reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    pub pos: [f64; 3],
    /// Authored editor angle in degrees (0 = east).
    pub angle: f64,
    /// Where the start was stored when it was picked. Later a thing before
    /// it may have left the world: ask `thing` for the row then.
    pub row: usize,
    /// The start itself, wherever it is stored now.
    pub thing: fio_world::Handle,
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
    pick_start_named(world, None)
}

/// `pick_start(starts, name)`: with a name, the earliest-created start of
/// that name, never another in its place.
pub fn pick_start_named(world: &World, name: Option<&str>) -> Option<Start> {
    let t = &world.things;
    let mut starts: Vec<usize> = (0..t.len())
        .filter(|&r| &*t.kind[r] == "playerstart")
        .collect();
    let name = name.filter(|n| !n.is_empty());
    if let Some(name) = name {
        starts.retain(|&r| t.props[r].get("name").and_then(Value::as_str) == Some(name));
    }
    let primaries: Vec<usize> = starts
        .iter()
        .copied()
        .filter(|&r| matches!(t.props[r].get("primary"), Some(Value::Bool(true))))
        .collect();
    let pool = if primaries.is_empty() || name.is_some() {
        &starts
    } else {
        &primaries
    };
    let (pos_in_list, row) = pool
        .iter()
        .map(|&r| (starts.iter().position(|&s| s == r).unwrap(), r))
        .min_by_key(|&(i, r)| creation_key(i, &t.props[r]))?;
    let _ = pos_in_list;
    let angle = t.props[row]
        .get("angle")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    Some(Start {
        pos: t.pos[row].to_array(),
        angle,
        row,
        thing: t.handle(row),
    })
}

/// How the console's `angle` turns something: so many degrees to the right,
/// or to face a spot.
#[derive(Clone, Copy, Debug)]
pub enum Turn {
    Right(f64),
    Toward([f64; 3]),
}

/// What the console's `push` goes by: a way of its own, a way from where
/// the pushed one faces (radians to the left), or a spot.
#[derive(Clone, Copy, Debug)]
pub enum Way {
    Up(f64),
    Facing(f64),
    Toward([f64; 3]),
}

impl Way {
    /// The unit vector, for one at `from` facing `faces` (radians from +Z
    /// towards +X). None when it faces nowhere, or is at the spot.
    fn vector(self, from: [f64; 3], faces: Option<f64>) -> Option<[f64; 3]> {
        match self {
            Way::Up(s) => Some([0.0, s, 0.0]),
            Way::Facing(left) => faces.map(|a| [det::sin(a + left), 0.0, det::cos(a + left)]),
            Way::Toward(to) => {
                let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
                let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                (n > 1e-6).then(|| d.map(|v| v / n))
            }
        }
    }
}

/// Where a thing keeps the way it faces: an axis of its `rotation` (a
/// portal's is yaw, pitch, roll; a model's is about x, y, z), or `angle`
/// (`None`). Nothing for one that faces nowhere.
fn faces_by(kind: &str, p: &fio_json::Map) -> Option<Option<usize>> {
    let model =
        p.contains_key("model_path") || matches!(kind, crate::pickups::PROP_PHYSICS_KIND | "prop");
    if kind == "portal" {
        Some(Some(0))
    } else if kind != "monster" && (p.contains_key("rotation") || model) {
        Some(Some(1))
    } else {
        (p.contains_key("angle") || matches!(kind, "monster" | "playerstart")).then_some(None)
    }
}

fn number(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

/// The way the thing in `row` faces, in radians from +Z towards +X.
fn facing_of(world: &World, row: usize) -> Option<f64> {
    let (kind, p) = (&*world.things.kind[row], &world.things.props[row]);
    let turn = p.get("rotation").and_then(Value::as_array);
    let degrees = match (faces_by(kind, p)?, turn) {
        (Some(axis), Some(r)) => number(r.get(axis)),
        _ => number(p.get("angle")),
    };
    Some(if kind == "playerstart" {
        game_angle(degrees)
    } else {
        degrees.to_radians()
    })
}

/// The way from `from` to `to` along the ground, in radians from +Z towards
/// +X; `None` for one straight above the other.
fn heading(from: [f64; 3], to: [f64; 3]) -> Option<f64> {
    let (x, z) = (to[0] - from[0], to[2] - from[2]);
    (x * x + z * z > 1e-12).then(|| det::atan2(x, z))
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

/// `eye`, drawn as behind the portals of `w` though it is not through them
/// yet, where it is.
fn eye_before(eye: &Eye, w: &crate::portals::Passage) -> Eye {
    let (sa, ca) = fio_math::det::sin_cos(eye.angle);
    let (sp, cp) = fio_math::det::sin_cos(eye.pitch);
    let ahead = w.direction_back([sa * cp, sp, ca * cp]);
    // (A pair that turns the view over: its up too.)
    let up = match eye.basis {
        Some([_, up]) => up,
        None => [-sa * sp, cp, -ca * sp],
    };
    let ahead = eye.basis.map_or(ahead, |[f, _]| w.direction_back(f));
    let up = w.direction_back(up);
    let level = eye.basis.is_none() && w.direction_back([0.0, 1.0, 0.0])[1] > 0.9999;
    Eye {
        pos: w.back(eye.pos),
        angle: fio_math::det::atan2(ahead[0], ahead[2]),
        pitch: fio_math::det::asin(ahead[1].clamp(-1.0, 1.0)),
        basis: (!level).then_some([ahead, up]),
    }
}

/// Where `p` looks from, and which way.
pub fn eye_of(p: &Player) -> Eye {
    if gravity_frame::has_view_basis(p) {
        let (eye, fwd, up) = gravity_frame::view_basis(p);
        return Eye {
            pos: [eye.x as f64, eye.y as f64, eye.z as f64],
            angle: p.angle,
            pitch: p.pitch,
            basis: Some([
                [fwd.x as f64, fwd.y as f64, fwd.z as f64],
                [up.x as f64, up.y as f64, up.z as f64],
            ]),
        };
    }
    let pos = [
        p.pos.x as f64,
        p.pos.y as f64 + p.view_height(),
        p.pos.z as f64,
    ];
    Eye {
        pos,
        angle: p.angle,
        pitch: p.pitch,
        basis: None,
    }
}

/// `angle` and `pitch` after a look of so many counts and `dt` seconds of a
/// turn ([`crate::input::PlayerInput`]).
pub(crate) fn turned(angle: f64, pitch: f64, look: (f64, f64), turn: (f64, f64), dt: f64) -> (f64, f64) {
    let mut angle = angle - look.0 * MOUSE_SENSITIVITY;
    let mut pitch = (pitch - look.1 * MOUSE_SENSITIVITY).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    if turn != (0.0, 0.0) {
        angle -= turn.0 * dt;
        pitch = (pitch - turn.1 * dt).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }
    (angle, pitch)
}

/// `update_water_sounds(delta)`: a splash going into and out of water
/// (heard by monsters too), and the wading splash every
/// `WATERWALK_INTERVAL` while walking through shallow water.
fn water_sounds(
    player: &mut PlayerSlot,
    sounds: &mut Vec<crate::sounds::SoundRequest>,
    noise: &mut fio_ai::host::NoiseLog,
    now: f64,
) {
    use crate::sounds::*;
    let at = player.pos();
    let p = &player.body;
    let in_water = p.in_water;
    if in_water && !player.was_in_water {
        sounds.push(SoundRequest::Play(Play::new(ENTER_WATER_SOUND, 1.0)));
        noise.emit(at, "water_enter", WATER_LOUDNESS, now);
        player.waterwalk_timer = 0.0;
    } else if !in_water && player.was_in_water {
        sounds.push(SoundRequest::Play(Play::new(EXIT_WATER_SOUND, 1.0)));
        noise.emit(at, "water_exit", WATER_LOUDNESS, now);
    }
    player.was_in_water = in_water;
    let wading = in_water && !p.swimming && p.on_ground;
    let (vx, vz) = (p.velocity.x as f64, p.velocity.z as f64);
    if wading && det::hypot(vx, vz) > 20.0 {
        player.waterwalk_timer -= TICK_DT;
        if player.waterwalk_timer <= 0.0 {
            sounds.push(SoundRequest::Play(Play::new(WATER_WALK_SOUND, 0.8)));
            player.waterwalk_timer = WATERWALK_INTERVAL;
        }
    } else {
        player.waterwalk_timer = 0.0;
    }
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
    /// The fire button: what goes on while it is down.
    pub attack: bool,
}

impl Held {
    pub fn to_keys(self) -> Keys {
        let mut keys = Keys::NONE;
        for (held, key) in [
            (self.forward, Keys::W),
            (self.back, Keys::S),
            (self.left, Keys::A),
            (self.right, Keys::D),
            (self.jump, Keys::SPACE),
            (self.crouch, Keys::C),
            (self.sprint, Keys::SHIFT),
            (self.attack, Keys::ATTACK),
        ] {
            if held {
                keys = keys | key;
            }
        }
        keys
    }
}

/// A first-person camera: eye position and look direction (Y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub pos: [f64; 3],
    /// Game angle (radians; direction `(sin a, cos a)` on XZ).
    pub angle: f64,
    pub pitch: f64,
    /// `(forward, up)` in world space when the view is not the world's
    /// (`gravity_frame.view_basis`: a gravity frame, or a roll easing
    /// back); `None` on the world's path, where angle and pitch say it all.
    pub basis: Option<[[f64; 3]; 2]>,
}

impl Eye {
    /// `get_view_matrix`'s direction: `(sin a·cos p, sin p, cos a·cos p)`,
    /// or the basis's forward.
    pub fn dir(&self) -> [f64; 3] {
        if let Some([forward, _]) = self.basis {
            return forward;
        }
        [
            det::sin(self.angle) * det::cos(self.pitch),
            det::sin(self.pitch),
            det::cos(self.angle) * det::cos(self.pitch),
        ]
    }
}

/// One Play session over the authoritative world. The app owns presentation;
/// this type owns simulation state, per-tick input, the entity index and the
/// reversible log of runtime writes. It never clones the authored world.
pub struct PlaySession {
    /// The players, in order: every one of them equal (`crate::players`).
    pub players: Players,
    pub grid: SpatialGrid,
    pub(crate) solver: GeoCache,
    pub(crate) moving: fio_physics::Moving,
    pub start: Start,
    /// Play begins: the first player is still to arrive (`Arrival`).
    pub begins: bool,
    pub kill_height: f64,
    /// The textures with holes in them, for who asks what is hidden behind a
    /// brush (`swaps::ask_sight`): the app sets it, which has read them.
    pub see_through_textures: std::collections::HashSet<String>,
    /// Session-local entity references, I/O connections and LogicState data.
    pub(crate) index: EntityIndex,
    pub(crate) accumulator: f64,
    /// This is one machine's part of a match on several (`crate::together`).
    pub together: Option<Box<crate::together::Together>>,
    /// How many ticks this frame has had.
    frame_ticks: u32,
    /// How fast the world goes by (Rust only: the console's `speed world`):
    /// the ticks are the same, and come sooner or later.
    pub world_speed: f64,
    /// Whoever plays besides is at another machine: the view is not divided.
    pub whole_view: bool,
    /// What pulled this machine's player in the last tick (none: the world's
    /// own), in a match on several.
    pub(crate) gravity_of_seat: Option<GravityState>,
    /// The game's own code, if the world has any (`crate::game_host`).
    pub game: Option<Box<dyn fio_game::Game>>,
    /// What it is to be told at the end of this tick, in order.
    pub game_events: Vec<fio_game::Event>,
    pub(crate) game_run: crate::game_host::GameRun,
    /// The UUID of the Player Start whose `game_keys` these are
    /// (`crate::game_keys`): the primary one.
    pub(crate) keys_from: String,
    pub ticks: u64,
    /// The players run, and walk with Shift held (`always_run`; Rust only).
    pub always_run: bool,
    /// What hits took, over heads (`damage_numbers`; Rust only).
    pub hurt_numbers: crate::hurt_numbers::HurtNumbers,
    /// What was breathed out into the air.
    pub smoke: crate::smoke::Clouds,
    /// Whom a sound goes along with, over and over (the console's `voice`).
    pub voices: Vec<(crate::hurt_numbers::Whose, String)>,
    /// What plays over and over, everywhere, and how loud, 1 as it is (the
    /// console's `music`; Rust only).
    pub music: Option<(String, f64)>,
    /// No ? and ! over monsters' heads (`alert_marks off`; Rust only).
    pub no_alert_marks: bool,
    /// What this Play's random numbers come from.
    pub seed: u64,
    /// `time.perf_counter()` as the gameplay reads it: see [`CLOCK_START`].
    pub clock: f64,
    pub(crate) write_log: WriteLog,
    /// Movers, doors, Entity I/O, interaction and triggers (`gameplay.rs`).
    pub gameplay: crate::gameplay::Gameplay,
    /// Monster AI, noises and projectiles (`crate::monsters`).
    pub monsters: crate::monsters::Monsters,
    /// Collectible and carried Props (`crate::pickups`).
    pub pickups: crate::pickups::Pickups,
    /// What the players' shots do and leave (`crate::combat`).
    pub gunfire: crate::combat::Gunfire,
    /// The cinematic camera (`logic.cutscene_runtime`): while one plays,
    /// the tick returns before the player and gameplay.
    pub cutscene: crate::cutscene::CutsceneRuntime,
    /// The still LogicCamera's field of view, as last placed.
    pub(crate) still_fov: Option<f64>,
    /// The physics world and its things (`session_runtime.physics_world`).
    pub props: crate::props::PropPhysics,
    /// Where bodies and monsters meet after each Soma step
    /// (`monster_ai.physics`, `crate::monster_physics`).
    pub meet: crate::monster_physics::MonsterPhysics,
    /// Scratch: the bodies that crossed a cell on the last step, and the
    /// physics Props among them.
    crossed_bodies: Vec<ObjectRef>,
    crossed: Vec<fio_world::Handle>,
    /// Scratch: the bodies the player's collision meets this tick.
    pub(crate) body_colliders: Vec<fio_physics::Collider>,
    /// The engine's plugin event stream (`_plugin_emit`) for the events
    /// Soma and the portals raise: a Play host listens and drains it.
    pub plugin_events: crate::plugin_events::PluginEvents,
    /// Scratch: Soma's drained events, the bodies through portals, rows.
    soma_events: Vec<fio_physics::soma::after::Event>,
    body_transits: Vec<crate::portals::BodyTransit>,
    body_rows: Vec<usize>,
    portal_events: Vec<crate::portals::PortalEvent>,
    portal_rows: Vec<fio_physics::soma::query::PortalCandidate>,
    /// The project folder `assets/` and `cutscenes/` are read from.
    pub(crate) root: std::path::PathBuf,
    /// The lights that follow a picture's colour, and the clock Play's
    /// animated textures show their frames by
    /// (`logic.texture_light_runtime`).
    pub texture_lights: crate::texture_light::TextureLights,
    /// Solid curves' collision meshes (`build_curve_collision_brushes`),
    /// then the Mesh / Simplified scenery models'.
    pub(crate) meshes: fio_physics::MeshWorld,
    /// The thing of each scenery proxy (`fio_physics::grid::scenery_index`
    /// of a grid row's or mesh proxy's handle).
    pub scenery: Vec<Handle>,
    /// While model collision is off (F6): what it took out of the world.
    models_off: Option<ModelsOff>,
    /// Big World: what is not made yet of what is far away.
    pub(crate) approach: Option<crate::approach::Approach>,
    /// What this session took out of the map or wired anew
    /// ([`crate::map_edits`]).
    pub(crate) map_edits: crate::map_edits::MapEdits,
    /// Where what moves is drawn between ticks. Nothing else reads it.
    pub motion: crate::motion::Motion,
    /// `LogicPortals`: holes, transit.
    pub portals: crate::portals::Portals,
    /// World streaming, when the map has a `BigWorld` entity.
    pub streaming: Option<crate::streaming::Streaming>,
    /// Why the map does not stream from the disk, until it is told.
    disk_notice: Option<String>,
    /// The map's terrain as collision sees it (`world_runtime.terrain`).
    /// Shared with the grid (`spatial_grid.set_terrain`), which answers
    /// physics' batch queries from it.
    pub terrain: Option<std::sync::Arc<crate::terrain::TerrainSet>>,
    /// The map's sky cycle (`logic.sky_cycle_runtime`): the time of day,
    /// the lights it drives and the frame a view reads.
    pub sky_cycle: crate::sky_cycle::SkyCycleRuntime,
    /// GUI screens: aim, presses, Zoom (`logic.gui_runtime`).
    pub gui: crate::gui_runtime::GuiRuntime,
    /// What each GUI screen shows now, for the renderer.
    pub gui_views: crate::gui_runtime::GuiViews,
    /// By place: the player is a flyer in Settings. It flies where the map or
    /// its game says to be as chosen there (`Player`), and is only seen as one
    /// elsewhere.
    pub flyer_in_settings: [bool; MAX_PLAYERS],
    /// Scratch for [`PlaySession::pits`].
    pub(crate) pits: Vec<crate::swallow::Pit>,
    pub(crate) pit_rows: crate::swallow::Pits,
    /// Whether the monsters have been told what hurts them.
    harm_known: bool,
    /// Explosive Props, Effect explosions and blasts
    /// (`logic.explosion_runtime`, with the Effects' rows, the shake, the
    /// sounds and the scorch marks).
    pub explosions: crate::explosions::Explosions,
    /// The map's navigation, and what is recorded into it (`crate::nav`).
    pub(crate) nav: crate::nav::NavPlay,
}

/// The scenery models' collision, kept while it is off
/// ([`PlaySession::toggle_model_collision`]): their boxes, their triangles'
/// proxies (the tail of the session's meshes) and the carried ones.
struct ModelsOff {
    boxes: Vec<fio_physics::Collider>,
    meshes: Vec<fio_physics::mesh::MeshProxy>,
    carried: Vec<crate::groups::CarriedModel>,
}

/// Where the session clock starts. The oracle's sessions pin
/// `time.perf_counter` to a base that differs per run (`perf_counter() +
/// 1000`) and add a sixtieth of a second to it per tick, in floating point;
/// cooldowns, noise ages and mark fades are differences of that sum. An age
/// of exactly a whole number of ticks (a 1 s cooldown at tick +60, a 3 s
/// noise at +180) therefore compares either way depending on the base's
/// binade: a sixtieth rounds down in most (the boundary is "not yet") and
/// up in [2048, 4096), [32768, 65536) and every fourth one after. This
/// clock is one such run exactly -- base 1024, the same repeated addition
/// -- so every comparison is the one a Python session started within 17
/// minutes of boot makes (or between 52 minutes and 8.8 hours after it).
pub const CLOCK_START: f64 = 1024.0;

/// The session's fields the GUI borrows for one phase.
macro_rules! gui_cx {
    ($s:expr, $world:expr) => {
        crate::gui_runtime::Cx {
            world: &mut *$world,
            index: &mut $s.index,
            writes: &mut $s.write_log,
            players: &mut $s.players,
            solver: &$s.solver,
            cutscene: &mut $s.cutscene,
            root: &$s.root,
            gameplay: &mut $s.gameplay,
            portals: &$s.portals,
            meshes: &$s.meshes,
            grid: &$s.grid,
            scenery: &$s.scenery,
            physics: &$s.props,
            now: $s.clock,
        }
    };
}

/// The session's fields the explosions borrow for one call, at `$now`.
macro_rules! blast_cx {
    ($s:expr, $world:expr, $now:expr) => {
        crate::explosions::Cx {
            parts: parts!($s, $world),
            gameplay: &mut $s.gameplay,
            monsters: &mut $s.monsters,
            grid: &$s.grid,
            physics: &mut $s.props,
            pickups: &mut $s.pickups,
            kill_height: $s.kill_height,
            now: $now,
        }
    };
}

/// `$body` with the session's game at hand to be asked about its hits.
macro_rules! judged {
    ($s:expr, $body:expr) => {{
        let lent = $s.gameplay.state.hits.lend(&mut $s.game);
        let out = $body;
        if lent {
            $s.gameplay.state.hits.give_back(&mut $s.game);
        }
        out
    }};
}

/// The session's fields the gameplay systems borrow for one phase.
macro_rules! parts {
    ($s:expr, $world:expr) => {
        crate::io_host::Parts {
            world: &mut *$world,
            index: &mut $s.index,
            writes: &mut $s.write_log,
            players: &mut $s.players,
            solver: &$s.solver,
            cutscene: &mut $s.cutscene,
            root: &$s.root,
            grid: &$s.grid,
        }
    };
}
pub(crate) use parts;

/// The session's fields the players' weapons borrow for one phase.
macro_rules! combat_cx {
    ($s:expr, $world:expr, $now:expr) => {
        crate::combat::Cx {
            parts: parts!($s, $world),
            gameplay: &mut $s.gameplay,
            monsters: &mut $s.monsters,
            grid: &$s.grid,
            meshes: &$s.meshes,
            now: $now,
            explosions: &mut $s.explosions,
            pickups: &mut $s.pickups,
            physics: &mut $s.props,
            portals: &mut $s.portals,
            kill_height: $s.kill_height,
        }
    };
}

/// The random numbers of a Play, from `seed` on.
fn begin_random(
    monsters: &mut crate::monsters::Monsters,
    gameplay: &mut crate::gameplay::Gameplay,
    seed: u64,
) {
    monsters.combat.rng = fio_ai::rng::PyRandom::new(i128::from(seed));
    gameplay.io.random = fio_dice::Random::stream(seed, "logic");
}

impl PlaySession {
    /// `damage_numbers`: from now on, against the health everybody has now.
    pub fn show_hurt(&mut self, world: &World, on: bool) {
        self.hurt_numbers = Default::default();
        self.hurt_numbers.on = on;
        let players = self.players.iter().map(|p| p.vitals.health);
        let monsters = self.monsters.handles();
        self.hurt_numbers.tick(world, monsters, players, 0.0);
    }

    /// From here on its random numbers are those of `seed`.
    pub fn reseed(&mut self, seed: u64) {
        self.seed = seed;
        begin_random(&mut self.monsters, &mut self.gameplay, seed);
    }

    /// Enter Play: file the world's brushes into the grid, spawn at the
    /// start. `None` when the map has no PlayerStart.
    pub fn start(world: &mut World) -> Option<PlaySession> {
        Self::start_in(world, &crate::assets::default_project_root())
    }

    /// [`PlaySession::start`] with the project folder given (Python's
    /// working directory: where `assets/` and `cutscenes/` are).
    pub fn start_in(world: &mut World, root: &std::path::Path) -> Option<PlaySession> {
        Self::start_prepared(world, root, &mut fio_physics::grid_prep::BrushPrep::new())
    }

    /// [`PlaySession::start_in`] with the editor's kept per-brush grid data
    /// (`fio_physics::grid_prep`): the session's grid is filed from it and
    /// keeps it current while playing; [`PlaySession::stop`] gives it back.
    /// Left in `prep` when Play does not start.
    pub fn start_prepared(
        world: &mut World,
        root: &std::path::Path,
        prep: &mut fio_physics::grid_prep::BrushPrep,
    ) -> Option<PlaySession> {
        Self::start_prepared_at(world, root, prep, None)
    }

    /// [`PlaySession::start_prepared`] at the PlayerStart named `at` (a
    /// LevelChanger's `destination_spawn`; None: the map's primary).
    pub fn start_prepared_at(
        world: &mut World,
        root: &std::path::Path,
        prep: &mut fio_physics::grid_prep::BrushPrep,
        at: Option<&str>,
    ) -> Option<PlaySession> {
        Self::start_with_stores(world, root, prep, at, &Default::default())
    }

    /// [`PlaySession::start_prepared_at`] with the LogicState values an
    /// earlier session left ([`PlaySession::kept_stores`]). They are there
    /// before the first output fires and before a game's own code runs.
    pub fn start_with_stores(
        world: &mut World,
        root: &std::path::Path,
        prep: &mut fio_physics::grid_prep::BrushPrep,
        at: Option<&str>,
        stores: &crate::index::KeptStores,
    ) -> Option<PlaySession> {
        // A World may have at most one active session. This also prevents a
        // second session from replacing the first session's runtime state.
        if world.mode != Mode::Edit {
            return None;
        }
        let start = pick_start_named(world, at)?;
        fio_prof::scope!("play start");
        // What the editor's sections hide is Play's to say.
        world.unpark_sections();
        let stage = fio_prof::Scope::new("groups attach");
        let solver = GeoCache::new();
        // `_init_movers` -> `groups.attach()`: grouped brushes that do not
        // move are entered as movers before anything reads the brushes
        // (the physics brushes, the grid, the mover rows).
        let mut write_log = WriteLog::default();
        crate::variations::start(world, &mut write_log);
        crate::swaps::start(world, &mut write_log, stores);
        let groups = crate::groups::Groups::attach(world, &mut write_log, &solver);
        write_log.flush(world);
        drop(stage);
        // Big World: everything filed in its cell first. What is made below
        // is made for what is to be live; the rest waits (`crate::approach`).
        let stage = fio_prof::Scope::new("streaming plan");
        let mut plan = crate::streaming::Streaming::plan(world, &solver, &[start.pos]);
        drop(stage);
        let stage = fio_prof::Scope::new("grid");
        let mut grid = SpatialGrid::new();
        grid.adopt_prep(std::mem::take(prep));
        // `prepare_physics_brushes`: the brushes made prop_physics are
        // Soma's, out of the static world (crate::brush_bodies).
        grid.set_physics_bodies(crate::brush_bodies::session_bodies(world));
        // `prepare_angled_brush_collision` runs before the grid is filled:
        // the solid angled brushes collide as Mesh from here on.
        grid.populate(world, &Still, &solver);
        grid.bake_angled(world, &solver);
        let store = &world.brushes;
        let flag = |r: usize, k: &str| store.records[r].get(k).is_some_and(Value::truthy);
        let all = |key: &str| -> Vec<Handle> {
            let rows = (0..store.len()).filter(|&r| flag(r, key));
            rows.map(|r| store.handle(r)).collect()
        };
        let moving = fio_physics::Moving::new(&all("is_mover"), &all("is_door"));
        let kill_height = kill_height(&grid, start.pos[1]);
        let mut player = spawn(&start);
        player.kill_height = kill_height;
        drop(stage);
        let stage = fio_prof::Scope::new("entity index");
        let mut index = EntityIndex::default();
        index.rebuild(world);
        index.init_logic_states(world, stores);
        index.reset_connections();
        drop(stage);
        let stage = fio_prof::Scope::new("gameplay start");
        let mut gameplay = crate::gameplay::Gameplay::start(world, &index, &solver);
        gameplay.state.groups = groups;
        gameplay.state.start = Some(start.thing);
        // `_init_parented_lights()`, `_init_parented_decals()`,
        // `light_path_runtime.start()`.
        let state = &mut gameplay.state;
        state.parenting =
            crate::parenting::Parenting::start(world, &state.movers, &solver, &mut state.watch);
        state.light_paths = crate::light_paths::LightPaths::start(world, &index);
        for light in state.light_paths.lights() {
            state.watch.add(crate::watch::TRAVELS, light);
        }
        let mut assets = crate::assets::Assets::new(root).holding();
        gameplay.state.rotations = crate::model_rotate::Rotations::start(world, &mut assets);
        for item in gameplay.state.rotations.items() {
            gameplay.state.watch.add(crate::watch::TURNS, item.handle);
        }
        // `logic_session`: after the movers, parented lights and light
        // paths, the sky cycle reads the lights' authored values and shows
        // its first moment (`sky_cycle_runtime.start()`).
        let texture_lights = crate::texture_light::TextureLights::start(world, root);
        let mut sky_cycle = crate::sky_cycle::SkyCycleRuntime::default();
        sky_cycle.tinting = texture_lights.things().collect();
        sky_cycle.start(world, &mut write_log, Some(start.row));
        // `logic_session`: collection is reset, the weapons, then the monsters.
        let later = |w: &World, r: usize| {
            let far =
                |p: &crate::streaming::Streaming| !p.cells.is_thing_active(w.things.handle(r).slot);
            // (Those `PropPhysics::start_with` leaves waiting, below.)
            let has_body = !w.physics_off && crate::props::is_body(&w.things.props[r]);
            plan.as_ref().is_some_and(far) && has_body
        };
        let mut pickups = crate::pickups::Pickups::start(world, &mut write_log, &later);
        pickups.start_goals(world, &mut write_log);
        let arms = crate::combat::Arms::start(world, start.row);
        let mut monsters = crate::monsters::Monsters::start(world, &mut write_log);
        // (Nothing has drawn from either yet.)
        let seed = world.seeding.seed(crate::hd_sky::map_seed(world));
        begin_random(&mut monsters, &mut gameplay, seed);
        let mut s = PlaySession {
            seed,
            players: Players::new(PlayerSlot::new(player, start.pos, arms)),
            grid,
            solver,
            moving,
            start,
            begins: false,
            kill_height,
            index,
            accumulator: 0.0,
            together: None,
            frame_ticks: 0,
            world_speed: 1.0,
            whole_view: false,
            gravity_of_seat: None,
            game: None,
            game_events: Vec::new(),
            game_run: Default::default(),
            keys_from: crate::game_keys::giver(world),
            ticks: 0,
            always_run: false,
            hurt_numbers: Default::default(),
            smoke: Default::default(),
            voices: Vec::new(),
            music: None,
            no_alert_marks: false,
            clock: CLOCK_START,
            write_log,
            gameplay,
            monsters,
            pickups,
            gunfire: Default::default(),
            cutscene: Default::default(),
            still_fov: None,
            props: Default::default(),
            meet: Default::default(),
            crossed_bodies: Vec::new(),
            crossed: Vec::new(),
            body_colliders: Vec::new(),
            plugin_events: Default::default(),
            soma_events: Vec::new(),
            see_through_textures: Default::default(),
            body_transits: Vec::new(),
            body_rows: Vec::new(),
            portal_events: Vec::new(),
            portal_rows: Vec::new(),
            root: root.to_path_buf(),
            texture_lights,
            meshes: fio_physics::MeshWorld::default(),
            scenery: Vec::new(),
            models_off: None,
            approach: None,
            map_edits: Default::default(),
            motion: Default::default(),
            portals: crate::portals::Portals::default(),
            streaming: None,
            disk_notice: None,
            terrain: crate::terrain::TerrainSet::shared(world),
            sky_cycle,
            gui: crate::gui_runtime::GuiRuntime::new(root),
            gui_views: Default::default(),
            flyer_in_settings: Default::default(),
            pits: Vec::new(),
            pit_rows: Default::default(),
            harm_known: false,
            explosions: Default::default(),
            nav: Default::default(),
        };
        // `effect_store.begin_session(things)`, `explosion_runtime.start()`,
        // `shake_runtime.stop()`: each Effect's row afresh (one draw of
        // `random` each, in thing order).
        s.explosions.start(world, &mut s.monsters.combat.rng);
        s.explosions.physics_enabled = !world.physics_off;
        drop(stage);
        let stage = fio_prof::Scope::new("curves, gravity, portals");
        s.meshes = fio_physics::MeshWorld::from_curves(world, s.grid.cell_size);
        // The solid curves' proxies are rows of Python's grid (`curves`):
        // physics meets them triangle by triangle.
        s.grid.set_curves(Some(std::sync::Arc::new(
            fio_physics::rigid::curves::CurveRows::from_meshes(&s.meshes),
        )));
        // `spatial_grid.set_terrain(lambda: world_runtime.terrain)`, before
        // the physics world is built (bodies settle onto it).
        s.share_terrain();
        // The volumes the grid filed, live from here on: spawn I/O (below)
        // finds them playing (`gravity_runtime.sync(spatial_grid)`).
        s.gameplay.state.gravity.sync(&s.grid, world, &s.solver);
        // The load-time step of `EditorState` (`normalize_portal_groups`):
        // idempotent, so running it as Play starts gives the loaded state.
        crate::portals::normalize_portal_groups(world);
        s.portals.start(world);
        // `logic_session`: the physics world is built (bodies settled onto
        // their floors), then the spawn outputs fire (a start cutscene),
        // then `prepare_first_tick`.
        drop(stage);
        let stage = fio_prof::Scope::new("scenery");
        // Every model the scenery and the bodies will read, read now on
        // every core into the process's model cache -- none at all when the
        // editor read them ahead (`model_cache::warm`) or an earlier
        // session did. (In a Big World, those of what is near, below.)
        if plan.is_none() {
            crate::model_cache::prefetch(&mut assets, &crate::model_cache::Want::of_world(world));
        }
        // `build_model_collision_brushes()`: the solid scenery models, in
        // the grid (their boxes) and the mesh proxies (their triangles)
        // after the brushes and curves, before the bodies settle on them.
        let mut bounds = crate::obj_bounds::ModelBounds::default();
        let mut models = crate::model_collision::ModelCollision::default();
        let cells = plan.as_ref().map(|p| &p.cells);
        let near = |h: Handle| {
            let place = |r: usize| world.things.pos[r].to_array();
            cells.is_none_or(|c| {
                let at = world.things.row(h).map(place);
                at.is_some_and(|at| crate::approach::scenery_near(c, h, at))
            })
        };
        let led = s.gameplay.state.groups.carried_things();
        let moves = |h: Handle, p: &fio_json::Map| led.contains(&h) || crate::groups::turns(p);
        let mut scenery = crate::model_collision::scenery_near(
            world,
            &mut assets,
            &mut bounds,
            &mut models,
            &s.solver,
            s.grid.cell_size,
            &near,
            &moves,
        );
        let meshes: Vec<_> = scenery
            .meshes
            .iter()
            .map(|m| (m.source, m.shape.clone()))
            .collect();
        s.meshes.extend(std::mem::take(&mut scenery.meshes));
        // `carry_moving_models()`: the proxies of carried or turning models
        // become movers, before the grid files them.
        s.gameplay
            .state
            .groups
            .carry_models(world, &mut scenery, &s.meshes.proxies, &s.solver);
        let carried: Vec<(usize, fio_json::Map)> = scenery
            .records
            .iter()
            .filter(|(_, r)| r.get("is_mover").is_some_and(Value::truthy))
            .cloned()
            .collect();
        s.grid.set_scenery_carried(scenery.boxes, meshes, carried);
        s.scenery = scenery.things;
        s.approach = plan
            .is_some()
            .then(|| crate::approach::Approach::new(std::mem::take(&mut scenery.waiting)));
        // `kill_height()` over the collision list, the models' proxies and
        // the curves' meshes included.
        s.kill_height = s
            .meshes
            .proxies
            .iter()
            .map(|m| m.bounds.0[1] - KILL_MARGIN)
            .fold(
                crate::session::kill_height(&s.grid, s.start.pos[1]),
                f64::min,
            );
        // ... and the solid terrain's lowest point (`_layer_height_range`),
        // over its authored bounds: the player's is measured as it is made,
        // before Big World's fill widens them.
        if let Some(low) = s.terrain.as_ref().and_then(|t| t.kill_low()) {
            if low.is_finite() {
                s.kill_height = s.kill_height.min(low - KILL_MARGIN);
            }
        }
        s.players.body.kill_height = s.kill_height;
        drop(stage);
        let stage = fio_prof::Scope::new("props");
        s.props = crate::props::PropPhysics::start_with(
            world,
            &s.grid,
            &mut s.write_log,
            &mut assets,
            &s.solver,
            bounds,
            models,
            &|h| {
                let cells = plan.as_ref().map(|p| &p.cells);
                cells.is_none_or(|c| c.is_thing_active(h.slot))
            },
        );
        // What this start did not place (a Prop moved since, a model
        // changed) is dropped from the kept placed meshes.
        crate::placed_cache::sweep();
        drop(stage);
        let stage = fio_prof::Scope::new("spawn");
        // (Every body and model is made, whatever its section says: it is
        // there to be brought back. A spawn output may switch one already.)
        s.gameplay.state.sections = crate::sections::Sections::start(world, &s.solver);
        {
            let start = world.things.handle(s.start.row);
            let parts = crate::io_host::Parts {
                world,
                index: &mut s.index,
                writes: &mut s.write_log,
                players: &mut s.players,
                solver: &s.solver,
                cutscene: &mut s.cutscene,
                root: &s.root,
                grid: &s.grid,
            };
            s.gameplay.spawn(parts, Some(start));
        }
        // What an output sets off as Play starts meets the whole map.
        let state = &s.gameplay.state;
        if !(state.explosion_requests.is_empty() && state.bodies_woken.is_empty()) {
            s.make_everything(world);
            s.props.bring_all(world);
        }
        let now = s.clock;
        s.run_requests(world, now);
        if std::mem::take(&mut s.gameplay.state.things_touched) {
            s.props.refresh_flags(world);
        }
        // `dispatch_play_start`: streaming parks the world and brings in
        // the cells round the player, before `prepare_first_tick`.
        drop(stage);
        let stage = fio_prof::Scope::new("streaming");
        let (at, n) = s.players.positions();
        if let Some(plan) = plan.as_mut() {
            plan.note_entered(s.approach.is_some());
            plan.park(world, &s.solver, &at[..n]);
            plan.follow(world);
        }
        s.streaming = plan;
        s.start_sections(world);
        // (All there is to make, unless an output has moved the player.)
        s.come_near(world, true);
        s.sections_switched(world);
        if let Some(streaming) = s.streaming.as_ref() {
            fio_prof::scope!("grid sync");
            s.grid.sync(world, &s.gameplay.state.movers, &s.solver);
            // `_setup_terrain()`: the terrain filled over the streamed world.
            if let (Some(extent), Some(terrain)) = (streaming.terrain_extent(), s.terrain.as_mut())
            {
                std::sync::Arc::make_mut(terrain).fill_world(extent);
                // The grid asks for the terrain as it is now.
                s.share_terrain();
            }
        }
        drop(stage);
        let _stage = fio_prof::Scope::new("props prepare");
        s.props
            .prepare(world, &s.grid, Some(&s.gameplay.state.gravity));
        s.props.prepare_recover(
            world,
            &mut s.write_log,
            &s.grid,
            Some(&s.gameplay.state.gravity),
        );
        s.props.movers_put(&s.grid, &s.gameplay.state.movers);
        world.mode = Mode::Play;
        Some(s)
    }

    /// Big World: from now on what is parked far from the player is on the
    /// disk and not in memory (`crate::streaming::paging`). Play goes on
    /// exactly as without it. Whether it does: not on a map that does not
    /// stream or keeps itself in memory, nor when no file can be made (a
    /// console message says so, and the world stays in memory).
    pub fn stream_from_disk(
        &mut self,
        world: &World,
        options: &crate::streaming::paging::PagingOptions,
    ) -> bool {
        let (at, n) = self.players.positions();
        let teleports = self.teleport_ways(world);
        let Some(streaming) = self.streaming.as_mut().filter(|s| !s.config.keep_in_memory) else {
            return false;
        };
        match crate::streaming::paging::Paging::new(
            world,
            &streaming.cells,
            &self.root,
            options,
            &at[..n],
            teleports,
        ) {
            Ok(paging) => {
                streaming.paging = Some(paging);
                true
            }
            Err(e) => {
                self.disk_notice = Some(format!(
                    "Disk streaming is off: no file could be made in {} ({e}). The world is kept in memory.",
                    options.store.dir.display()
                ));
                false
            }
        }
    }

    /// What disk streaming has done, while it runs.
    pub fn paging(&self, world: &World) -> Option<crate::streaming::paging::PagingCounts> {
        Some(self.streaming.as_ref()?.paging.as_ref()?.counts(world))
    }

    /// Whether disk streaming has nothing left to take out or read.
    pub fn paging_settled(&self) -> bool {
        let paging = self.streaming.as_ref().and_then(|s| s.paging.as_ref());
        paging.is_none_or(|p| p.settled())
    }

    /// Every record back in memory, for whoever reads or writes the World
    /// from outside the tick (a console command, an edit, a load, a map
    /// save). What is far away goes out again over the next ticks.
    pub fn whole_world(&mut self, world: &mut World) {
        self.bring(world, None);
        if let Some(paging) = self.streaming.as_mut().and_then(|s| s.paging.as_mut()) {
            paging.edited();
        }
    }

    /// The editor's selection: these objects, and no longer the ones held
    /// before, are in memory and stay there.
    pub fn hold(&mut self, world: &mut World, objects: &[fio_world::ObjectRef]) {
        let Some(streaming) = self.streaming.as_mut() else {
            return;
        };
        if let Some(paging) = streaming.paging.as_mut().filter(|p| !p.holds(objects)) {
            paging.hold(&streaming.cells, objects);
            self.bring(world, Some(objects.to_vec()));
        }
    }

    /// Every record that differs from the map back in memory: before
    /// [`PlaySession::capture_cells`].
    pub fn changes_here(&mut self, world: &mut World) {
        let paging = self.streaming.as_ref().and_then(|s| s.paging.as_ref());
        if let Some(changed) = paging.map(|p| p.changed()) {
            self.bring(world, Some(changed));
        }
    }

    /// Something outside the map has named an object (the console, a script,
    /// a test): it is in memory now, and stays there.
    pub(crate) fn stays(&mut self, world: &mut World, name: &str) {
        let found = self
            .index
            .find_by_id(world, name)
            .or_else(|| self.index.find_by_name(name));
        let object = found.and_then(|e| self.index.object(e));
        let paging = self.streaming.as_mut().and_then(|s| s.paging.as_mut());
        if let (Some(paging), Some(o)) = (paging, object) {
            paging.stays(name);
            self.bring(world, Some(vec![o]));
        }
    }

    fn bring(&mut self, world: &mut World, objects: Option<Vec<fio_world::ObjectRef>>) {
        let Some(streaming) = self.streaming.as_mut() else {
            return;
        };
        let Some(paging) = streaming.paging.as_mut() else {
            return;
        };
        match objects {
            Some(o) => paging.bring(world, &mut self.write_log, &streaming.cells, &o),
            None => paging.bring_all(world, &mut self.write_log, &streaming.cells),
        }
    }

    /// Every player lets go of a Zoom screen at once.
    pub(crate) fn leave_screen(&mut self, world: &mut World) {
        for place in 0..self.players.len() {
            self.players.act_as(place);
            let mut cx = gui_cx!(self, world);
            self.gui.drop_zoom(&mut cx);
        }
        self.players.act_as(0);
    }

    /// `explosion_runtime.restore(saved)`.
    pub(crate) fn restore_explosions(&mut self, world: &mut World, saved: &fio_json::Value) {
        let now = self.clock;
        self.explosions
            .restore(&mut blast_cx!(self, world, now), saved);
    }

    /// The debris in the air or lying about, for a save: each piece's
    /// record, seconds left, and how its body moves.
    pub(crate) fn capture_debris(&self, world: &World) -> Vec<fio_json::Value> {
        use fio_json::Value;
        let floats = |v: &[f64]| Value::Array(v.iter().map(|&f| Value::Float(f)).collect());
        let rows = &self.props.soma.rows;
        let pieces = self.explosions.debris.iter().filter_map(|&(h, when)| {
            let mut m = fio_json::Map::new();
            m.insert("thing", Value::Object(world.thing_record(world.things.row(h)?)));
            m.insert("left", Value::Float((when - self.clock).max(0.0)));
            if let Some(row) = self.props.row_of(h) {
                m.insert("centre", floats(&rows.position[row]));
                m.insert("orientation", floats(&rows.orientation[row]));
                m.insert("velocity", floats(&rows.velocity[row]));
                m.insert("spin", floats(&rows.spin[row]));
            }
            Some(Value::Object(m))
        });
        pieces.collect()
    }

    /// The pieces [`PlaySession::capture_debris`] kept, flying on.
    pub(crate) fn restore_debris(&mut self, world: &mut World, saved: &[fio_json::Value]) {
        let now = self.clock;
        for piece in saved.iter().filter_map(fio_json::Value::as_object) {
            let Some(rec) = piece.get("thing").and_then(fio_json::Value::as_object) else {
                continue;
            };
            let floats = |key: &str| -> Vec<f64> {
                let v = piece.get(key).and_then(fio_json::Value::as_array);
                v.into_iter().flatten().filter_map(fio_json::Value::as_f64).collect()
            };
            let left = piece.get("left").and_then(fio_json::Value::as_f64).unwrap_or(0.0);
            let h = self
                .explosions
                .throw_again(&mut blast_cx!(self, world, now), rec, left);
            let (centre, turn) = (floats("centre").try_into(), floats("orientation").try_into());
            if let (Ok(centre), Ok(turn)) = (centre, turn) {
                self.props.teleport(
                    world,
                    &mut self.write_log,
                    ObjectRef::Thing(h),
                    centre,
                    turn,
                    floats("velocity").try_into().ok(),
                    floats("spin").try_into().ok(),
                );
            }
        }
    }

    /// An explosive prop that respawns has fallen into a pit.
    pub(crate) fn explosion_lost(&mut self, world: &mut World, h: Handle, now: f64) {
        self.explosions.lose_prop(&mut blast_cx!(self, world, now), h);
    }

    /// `toggle_model_collision()` (F6 in Play): the scenery models are
    /// solid, or not; bodies stay bodies either way. Returns whether they
    /// are now. What was built at Play start is set aside and put back
    /// (Python builds it all again).
    pub fn toggle_model_collision(&mut self, world: &mut World) -> bool {
        let models = &mut self.gameplay.state.groups.models;
        models.all = true;
        let carried = &mut models.items;
        let on = match self.models_off.take() {
            Some(off) => {
                self.grid.swap_scenery(off.boxes);
                self.meshes.extend(off.meshes);
                *carried = off.carried;
                true
            }
            None => {
                let first = self
                    .meshes
                    .proxies
                    .iter()
                    .position(|p| fio_physics::grid::scenery_index(p.source).is_some())
                    .unwrap_or(self.meshes.proxies.len());
                self.models_off = Some(ModelsOff {
                    boxes: self.grid.swap_scenery(Vec::new()),
                    meshes: self.meshes.proxies.split_off(first),
                    carried: std::mem::take(carried),
                });
                false
            }
        };
        // (What came near while they were off; none of it while they are.)
        if let Some(a) = self.approach.as_mut() {
            a.look_again();
        }
        if on {
            self.come_near(world, true);
        }
        self.follow_models(world);
        self.grid
            .populate(world, &self.gameplay.state.movers, &self.solver);
        // What rested on one falls.
        let field = Some(&self.gameplay.state.gravity);
        self.props.soma.wake_floating(&self.grid, field, None);
        on
    }

    /// Whether F6 has the scenery models' collision off.
    pub(crate) fn models_are_off(&self) -> bool {
        self.models_off.is_some()
    }

    /// The proxies of things taken out of the map, where F6 set them aside.
    /// `curves`: how many proxies stay in the session's meshes.
    pub(crate) fn forget_models_off(
        &mut self,
        proxies: &std::collections::HashSet<Handle>,
        curves: usize,
        gone: impl Fn(Handle) -> bool,
    ) {
        let Some(off) = self.models_off.as_mut() else {
            return;
        };
        off.boxes.retain(|c| !proxies.contains(&c.handle));
        off.meshes.retain(|m| !proxies.contains(&m.source));
        let mut models = crate::groups::CarriedModels::default();
        models.items = std::mem::take(&mut off.carried);
        models.forget(gone, &off.meshes, curves);
        off.carried = models.items;
    }

    /// `groups.follow_models()`: the carried or turning models' collision
    /// where they are drawn now (nothing without any).
    pub(crate) fn follow_models(&mut self, world: &mut World) {
        let state = &mut self.gameplay.state;
        if state.groups.models.items.is_empty() {
            state.rotations.nobody_follows();
            return;
        }
        state.watch.sync(world);
        state.groups.models.follow(
            &mut state.movers,
            world,
            &mut state.watch,
            &mut state.rotations,
            &mut self.meshes,
            &mut self.grid,
            &mut self.players,
        );
    }

    /// Hand the grid the session's terrain as it is now (Python's grid asks
    /// `world_runtime.terrain` each time).
    fn share_terrain(&mut self) {
        let terrain = self
            .terrain
            .clone()
            .map(|t| t as std::sync::Arc<dyn fio_physics::Terrain>);
        self.grid.set_terrain(terrain);
    }

    /// Leave Play and restore runtime-authored fields written through the
    /// session's write log. Editor changes made after a runtime write survive.
    pub fn stop(self, world: &mut World) -> Option<fio_physics::grid_prep::BrushPrep> {
        self.stop_with_policy(world, StopPolicy::RestoreAuthored)
    }

    /// Leave Play using the same choices as Fio's two Python Stop policies.
    /// Gives back the kept per-brush grid data ([`PlaySession::start_prepared`]),
    /// still listening to the world: what Stop restores is re-derived at its
    /// next refresh.
    pub fn stop_with_policy(
        mut self,
        world: &mut World,
        policy: StopPolicy,
    ) -> Option<fio_physics::grid_prep::BrushPrep> {
        self.stop_keeping(world, policy).0
    }

    /// [`PlaySession::stop_with_policy`], and with
    /// [`StopPolicy::KeepPlayChanges`] what the console took out of the map
    /// and put into it. The world is back without those: whoever holds the
    /// map does them again, as edits.
    pub fn stop_keeping(
        &mut self,
        world: &mut World,
        policy: StopPolicy,
    ) -> (
        Option<fio_physics::grid_prep::BrushPrep>,
        crate::map_edits::Kept,
    ) {
        for p in self.players.iter_mut() {
            p.input.clear();
        }
        // Commit any in-place mutation whose caller has opened a write-log
        // transaction but has not explicitly flushed it yet.
        self.write_log.flush(world);
        self.whole_world(world);
        // `explosion_runtime.stop()`: the fires' sounds stop; the barrels'
        // records come back with the write log, the fires, fireballs and
        // debris with the session's things.
        self.explosions.stop();
        self.gameplay.stop(world);
        self.pickups.stop_receptacles(world, &mut self.write_log);
        crate::pickups::Pickups::forget_goals(world, &mut self.write_log);
        self.write_log.restore(world, policy);
        if self.streaming.is_some() {
            world.unpark_all();
        }
        if let Some(mut sections) = self.gameplay.state.sections.take() {
            sections.release(world);
        }
        let made = self.map_edits.made_records(world);
        // `remove_session_things()`: a spawner's things go with the session.
        // (The last first: taking one out moves every row after it.)
        for h in std::mem::take(&mut self.gameplay.state.session_things)
            .into_iter()
            .rev()
        {
            world.remove_thing(h);
        }
        let keep = policy == StopPolicy::KeepPlayChanges;
        let removed = self.map_edits.undo(world, keep);
        let kept = if keep {
            crate::map_edits::Kept { removed, made }
        } else {
            Default::default()
        };
        world.mode = Mode::Edit;
        // The session's own journal cursors go with it.
        self.grid.detach(world);
        self.props.detach(world);
        self.monsters.detach(world);
        self.motion.detach(world);
        self.gui.detach(world);
        if let Some(streaming) = self.streaming.as_mut() {
            streaming.detach(world);
        }
        (self.grid.take_prep(), kept)
    }

    /// The LogicState values as they are, for the next session: in the next
    /// world, or in this one when Stop does not restore it.
    pub fn kept_stores(&self, world: &World) -> crate::index::KeptStores {
        self.index.kept_stores(world)
    }

    /// The store `name` holds `values` from now on, for every LogicState of
    /// that name.
    pub fn set_store(&mut self, name: &str, values: fio_logic::StateMap) {
        self.index.registry.set(name, values);
    }

    /// The write log used by systems before mutating authored world records.
    pub fn write_log_mut(&mut self) -> &mut WriteLog {
        &mut self.write_log
    }

    /// `physics.set_kinematic(prop, value)` from outside the tick (scripts,
    /// tests): through the write log, as the props runtime does it.
    pub fn set_body_kinematic(&mut self, world: &mut World, h: fio_world::Handle, value: bool) {
        self.props
            .set_kinematic(world, &mut self.write_log, h, value);
    }

    /// The sky cycle with the write log its light writes go through (the
    /// `skycycle` console command's `seek`, `stage`, `restart`).
    pub fn sky_cycle_mut(&mut self) -> (&mut crate::sky_cycle::SkyCycleRuntime, &mut WriteLog) {
        (&mut self.sky_cycle, &mut self.write_log)
    }

    /// The session's entity index (name/id lookups, connections, LogicState).
    pub fn entity_index(&self) -> &EntityIndex {
        &self.index
    }

    /// Mutable session index for the gameplay systems that dispatch I/O.
    pub fn entity_index_mut(&mut self) -> &mut EntityIndex {
        &mut self.index
    }

    /// What the player at `place` is asked to do from the next tick on: how
    /// they walk and turn and what they hold down go on until the next call;
    /// a look and a press are for one tick, and are kept for it.
    pub fn set_input(&mut self, place: usize, input: impl Into<crate::input::PlayerInput>) {
        if let Some(p) = self.players.get_mut(place) {
            p.input.hold(input.into());
        }
    }

    /// Queue device motion; all deltas are consumed together by the next tick.
    pub fn add_mouse(&mut self, dx: f64, dy: f64) {
        self.players.input.look(dx, dy);
    }

    pub fn queue_use_key(&mut self) {
        self.players.input.press(Action::Use);
    }

    /// The fire button as the tick takes it (`game_state.queue_shot()`):
    /// no gate. A click on the Play view goes through [`Self::click`].
    pub fn queue_shot(&mut self) {
        self.players.input.press(Action::Fire);
    }

    /// A left click on the Play view (`QtGameView.mousePressEvent`'s Play
    /// branch), judged against the session as its latest tick left it (the
    /// published frame Python's view reads): it is queued for the next tick
    /// only when it can do something there, so clicks never wait behind a
    /// cooldown, a switch or a lowered weapon. A dead player's click does
    /// nothing; a click goes in while a GUI screen is focused (`gui_focus`)
    /// or zoomed, whatever is in hand, and with a weapon in hand only when it
    /// is `shot_ready`. Deviation (Rust better, owner rule 2026-12-21): it
    /// also goes in while a body is held, so the tick throws it
    /// (`prop_runtime.throw()`, which Python's tick, HUD and tests mean the
    /// click to do): Python's view queues nothing then (unarmed there is no
    /// weapon, armed the held body has lowered it), so its throw is never
    /// reached. Returns whether the click was queued.
    pub fn click(&mut self) -> bool {
        self.click_of(0)
    }

    /// [`Self::click`] of the player at `place`: their fire button.
    pub fn click_of(&mut self, place: usize) -> bool {
        let clock = self.clock;
        let Some(p) = self
            .players
            .get_mut(place)
            .filter(|p| !p.vitals.dead || p.gui.pointer.is_some())
        else {
            return false;
        };
        let holds_body = p
            .hands
            .held
            .is_some_and(|o| self.props.row_of_body(o).is_some());
        let queued =
            p.gui.focus.is_some() || p.gui.holds_player() || holds_body || p.arms.shot_ready(clock);
        if queued {
            p.input.press(Action::Fire);
        }
        queued
    }

    pub fn queue_weapon_slot(&mut self, slot: u8) {
        self.players.input.select_slot(slot);
    }

    /// One more player, beside the start the session began at, standing and
    /// armed as the first began. Its id; `None` when the session is full
    /// ([`MAX_PLAYERS`]).
    pub fn add_player(&mut self, world: &World) -> Option<u32> {
        if self.players.len() >= MAX_PLAYERS {
            return None;
        }
        let mut start = self.start;
        start.pos[0] += BESIDE * self.players.len() as f64;
        let mut body = spawn(&start);
        body.kill_height = self.kill_height;
        // The start's own row now: `usize::MAX` (no weapon) once it is gone.
        let row = world.things.row(self.start.thing).unwrap_or(usize::MAX);
        let arms = crate::combat::Arms::start(world, row);
        let mut slot = PlayerSlot::new(body, start.pos, arms);
        // A cheat is the session's until each has its own.
        let first = &self.players[0].vitals;
        slot.vitals.god_mode = first.god_mode;
        slot.vitals.buddha_mode = first.buddha_mode;
        slot.vitals.notarget = first.notarget;
        Some(self.players.push(slot))
    }

    /// The player at `place` leaves: what they hold falls, a screen lets go
    /// of them. The last player stays (false).
    pub fn remove_player(&mut self, world: &mut World, place: usize) -> bool {
        if self.players.len() < 2 || place >= self.players.len() {
            return false;
        }
        self.players.act_as(place);
        let mut cx = gui_cx!(self, world);
        self.gui.drop_zoom(&mut cx);
        self.let_go(world);
        self.players.act_as(0);
        if let Some(gone) = self.players.remove(place) {
            self.gameplay.state.gravity.forget_player(gone.id);
            crate::gui_on_screen::forget(&mut self.gui, &mut gui_cx!(self, world), gone.id);
        }
        true
    }

    /// The acting player has Prop `h` in their hands.
    pub(crate) fn takes_in_hand(&mut self, world: &mut World, h: Handle) {
        let mut cx = crate::pickups::Cx {
            parts: parts!(self, world),
            gameplay: &mut self.gameplay,
            grid: &self.grid,
            kill_height: self.kill_height,
            physics: &mut self.props,
            portals: None,
        };
        self.pickups.takes(&mut cx, fio_world::ObjectRef::Thing(h));
    }

    /// The acting player puts down what they hold.
    fn let_go(&mut self, world: &mut World) {
        let mut cx = crate::pickups::Cx {
            parts: parts!(self, world),
            gameplay: &mut self.gameplay,
            grid: &self.grid,
            kill_height: self.kill_height,
            physics: &mut self.props,
            portals: None,
        };
        self.pickups.drop_held(&mut cx);
    }

    /// `portal_runtime.update(delta)`.
    fn portals_phase(&mut self, world: &mut World) {
        if std::mem::take(&mut self.gameplay.state.portal_relink) {
            self.portals.rebuild_links(world);
        }
        let (at, n) = self.players.positions();
        tally::rows(self.portals.rows.len());
        if !self.portals.begin_update(world, &at[..n], TICK_DT) {
            if !self.monsters.ai.portal_sight.is_empty() {
                self.monsters.ai.portal_sight.rebuild([]);
            }
            return;
        }
        // `_update_auto_open`: the groups written back (`set_group_active`)
        // and their outputs fired, before the transit, as Python does.
        self.portals.flush(world, &mut self.write_log);
        self.dispatch_portal_events(world);
        self.portals.sync(world);
        self.portals
            .update_sight(&mut self.monsters.ai.portal_sight);
        for place in 0..self.players.len() {
            self.players.act_as(place);
            // (An output of the one before may have closed a pair.)
            if place > 0 {
                self.portals.sync(world);
            }
            let scene = Scene {
                world,
                grid: Some(&self.grid),
                moving: &self.moving,
                runtime: &self.gameplay.state.movers,
                terrain: None,
                solver: &self.solver,
                gravity: None,
                zero_g: false,
            };
            self.portals.transit_player(
                world,
                self.players.me(),
                &scene,
                Some(&self.meshes),
                &mut self.gameplay.state.gravity,
                TICK_DT,
            );
            // What went with the player, then `OnTeleport` / `OnPlayerEnter`.
            self.dispatch_portal_events(world);
        }
        self.players.act_as(0);
        // The transit's outputs may have closed a pair (`OnTeleport` wired
        // to Disable, no delay): the bodies see it closed.
        self.portals.sync(world);
        // `_update_bodies(delta, pairs)`, then the carried portals' frames.
        let mut transits = std::mem::take(&mut self.body_transits);
        {
            let mut bodies = crate::body_transit::SessionBodies {
                world,
                log: &mut self.write_log,
                props: &mut self.props,
                grid: &self.grid,
                moving: &self.moving,
                runtime: &self.gameplay.state.movers,
                solver: &self.solver,
                meshes: &self.meshes,
                rows: std::mem::take(&mut self.portal_rows),
            };
            self.portals
                .update_bodies(&mut bodies, TICK_DT, &mut transits);
            self.portal_rows = bodies.rows;
        }
        self.portals.end_update();
        self.emit_body_transits(&transits);
        self.body_transits = transits;
        // The bodies' transit sounds.
        self.dispatch_portal_events(world);
    }

    fn emit_body_transits(&mut self, transits: &[crate::portals::BodyTransit]) {
        for t in transits {
            self.motion.cut(t.entity);
            self.plugin_events
                .emit(crate::plugin_events::PluginEvent::PortalBodyTransit {
                    entity: t.entity,
                    portal_from: t.from,
                    portal_to: t.to,
                });
        }
    }

    /// Hand what the portal runtime queued to the systems that own it, in
    /// the order Python does it: outputs through the I/O system, the
    /// plugin events, the exit push (bodies at once, monsters queued for
    /// the AI), the held body carried through, the noise monsters hear, the
    /// transit sound.
    pub(crate) fn dispatch_portal_events(&mut self, world: &mut World) {
        use crate::plugin_events::PluginEvent as P;
        use crate::portals::PortalEvent as E;
        let mut events = std::mem::take(&mut self.portal_events);
        events.clear();
        self.portals.take_events(&mut events);
        for e in &events {
            match e {
                E::Output { portal, output } => self.fire_thing_output(world, *portal, output),
                E::Transit { from, to } => {
                    self.motion.through[self.players.acting()] = true;
                    self.nav_transit(world, *from);
                    self.plugin_events.emit(P::PortalTransit {
                        portal_from: *from,
                        portal_to: *to,
                    });
                }
                E::ExitPush {
                    portal,
                    lo,
                    hi,
                    push,
                    normal,
                } => {
                    let mut rows = std::mem::take(&mut self.body_rows);
                    crate::body_transit::push_bodies_from_exit(
                        &mut self.props,
                        *lo,
                        *hi,
                        *normal,
                        &mut rows,
                    );
                    self.body_rows = rows;
                    self.push_monsters_from_exit(world, *portal, *lo, *hi, *push);
                }
                E::CarryHeld {
                    from,
                    to,
                    before,
                    after,
                } => self.carry_held_through(world, *from, *to, *before, *after),
                E::Noise { at, loudness } => self
                    .monsters
                    .combat
                    .noise
                    .emit(*at, "portal", *loudness, self.clock),
                E::Sound { name, from, to } => {
                    self.portals
                        .transit_sound(name, *from, *to, &mut self.gameplay.state.sounds)
                }
            }
        }
        events.clear();
        self.portal_events = events;
    }

    /// `_push_from_exit`'s monsters: each live, shown, enabled monster whose
    /// box meets the hull's `lo..hi` at the exit is queued for the monster
    /// AI to be pushed by `push` (`portal_exit_push`).
    pub(crate) fn push_monsters_from_exit(
        &mut self,
        world: &mut World,
        portal: Handle,
        lo: [f64; 3],
        hi: [f64; 3],
        push: [f64; 3],
    ) {
        use fio_ai::props::{py_float, truthy};
        let (from, to) = ([lo[0], lo[2]], [hi[0], hi[2]]);
        let near = self.monsters.ai.bodies_in(world, from, to);
        let t = &world.things;
        for m in near.iter().map(|b| b.monster) {
            let Some(r) = t.row(m) else { continue };
            let mp = &t.props[r];
            if t.is_off(r) || truthy(mp, "dead") {
                continue;
            }
            let size = |key: &str, default: f64| match mp.get(key) {
                None => Some(default),
                Some(v) => py_float(v),
            };
            let (hw, hh) = match (size("sprite_width", 64.0), size("sprite_height", 128.0)) {
                (Some(w), Some(h)) => (w * 0.25, h * 0.5),
                _ => (16.0, 64.0),
            };
            let p = t.pos[r];
            let (mx, my, mz) = (p.x, p.y, p.z);
            if mx + hw > lo[0]
                && mx - hw < hi[0]
                && my + hh > lo[1]
                && my - hh < hi[1]
                && mz + hw > lo[2]
                && mz - hw < hi[2]
            {
                self.portals.queue_monster_exit_push(m, push, portal);
                self.plugin_events
                    .emit(crate::plugin_events::PluginEvent::PortalExitPush {
                        monster: m,
                        push,
                        portal,
                    });
            }
        }
    }

    /// `_carry_held_through(portal_a, portal_b, delta, before, after)`.
    fn carry_held_through(
        &mut self,
        world: &mut World,
        from: Handle,
        to: Handle,
        before: [f64; 3],
        after: [f64; 3],
    ) {
        let Some(held) = self.players.hands.held else {
            return;
        };
        let mut transits = Vec::new();
        let keep = {
            let mut bodies = crate::body_transit::SessionBodies {
                world,
                log: &mut self.write_log,
                props: &mut self.props,
                grid: &self.grid,
                moving: &self.moving,
                runtime: &self.gameplay.state.movers,
                solver: &self.solver,
                meshes: &self.meshes,
                rows: std::mem::take(&mut self.portal_rows),
            };
            let keep = self.portals.carry_held_through(
                &mut bodies,
                held,
                from,
                to,
                TICK_DT,
                before,
                after,
                &mut transits,
            );
            self.portal_rows = bodies.rows;
            keep
        };
        self.emit_body_transits(&transits);
        // The held body's transit sound, before the player's.
        self.dispatch_portal_events(world);
        if !keep {
            self.let_go(world);
            return;
        }
        let me = self.players.me();
        me.hands.hold_through_portal(me.body.angle);
    }

    /// The acting player's input and movement (`update_primary`).
    fn player_phase(&mut self, world: &mut World) {
        let p = self.players.me();
        p.last = p.input.consume_tick();
        let input = &p.last;
        let mut go = MoveInput {
            x: input.move_x as f32,
            z: input.move_z as f32,
            jump: input.does(Action::Jump),
            crouch: input.does(Action::Crouch),
            sprint: input.does(Action::Sprint) != self.always_run,
        };
        let (look, turn) = (input.look, input.turn);
        if p.gui.holds_player() {
            // A Zoom screen holds the player: no walking, and the look
            // moves the screen's cursor, not the view.
            go = MoveInput::default();
            let counts = TICK_DT / MOUSE_SENSITIVITY;
            p.gui
                .add_cursor_motion(look.0 + turn.0 * counts, look.1 + turn.1 * counts);
        } else {
            (p.body.angle, p.body.pitch) = turned(p.body.angle, p.body.pitch, look, turn, TICK_DT);
        }
        p.body.kill_height = self.kill_height;
        p.body.respawn_point = Some(p.start);
        p.prev_eye_pos = eye_of(&p.body).pos;
        p.passage = None;
        let held_body = match self.players.hands.held {
            Some(o) if !self.portals.rows.is_empty() => {
                use crate::portals::BodyWorld;
                crate::body_transit::SessionBodies {
                    world,
                    log: &mut self.write_log,
                    props: &mut self.props,
                    grid: &self.grid,
                    moving: &self.moving,
                    runtime: &self.gameplay.state.movers,
                    solver: &self.solver,
                    meshes: &self.meshes,
                    rows: Vec::new(),
                }
                .body(o)
            }
            _ => None,
        };
        {
            let scene = Scene {
                world,
                grid: Some(&self.grid),
                moving: &self.moving,
                runtime: &self.gameplay.state.movers,
                terrain: self.terrain.as_deref().map(|t| t as _),
                solver: &self.solver,
                gravity: None,
                zero_g: false,
            };
            self.players.held_body = held_body;
            self.portals.release_player_from_closed_holes(
                world,
                self.players.me(),
                &scene,
                Some(&self.meshes),
            );
        }
        // `_update_player`: the player's own path where no gravity volume
        // pulls it (as always), else the framed one (`_update_in_gravity`).
        let volumes = &self.gameplay.state.gravity;
        let framed = (volumes.active && volumes.affects & AFFECTS_PLAYER != 0)
            || gravity_frame::has_view_basis(&self.players.body);
        let state = if !framed {
            None
        } else if !volumes.active {
            Some(GravityState::WORLD)
        } else {
            let (id, at) = (self.players.id, self.players.pos());
            let (state, left, entered) = self
                .gameplay
                .state
                .gravity
                .player_gravity(id, &self.grid, at, TICK_DT);
            if left.is_some() || entered.is_some() {
                self.gameplay
                    .gravity_player_outputs(parts!(self, world), left, entered);
            }
            Some(state)
        };
        if self.together.is_some() && self.players.acting() == self.seat() {
            self.gravity_of_seat = state;
        }
        // `bodies=self._bodies_near(player)`: the Soma bodies near the
        // player (none while its own physics is off).
        let mut bodies = std::mem::take(&mut self.body_colliders);
        if self.players.len() > 1 {
            // (The axes are the last player's who touched the bodies.)
            let frame = self.players.body.gravity_frame.as_ref();
            self.props.soma.set_player_axes(frame);
        }
        self.props.body_colliders(&self.players.body, &mut bodies);
        let scene = Scene {
            world,
            grid: Some(&self.grid),
            moving: &self.moving,
            runtime: &self.gameplay.state.movers,
            terrain: self.terrain.as_deref().map(|t| t as _),
            solver: &self.solver,
            gravity: None,
            zero_g: false,
        };
        let extras = fio_physics::Extras {
            holes: self.portals.holes(),
            meshes: Some(&self.meshes),
            frame: None,
            bodies: &bodies,
        };
        let before = self.players.pos();
        match state {
            None => self.players.body.update_with(TICK_DT, go, &scene, &extras),
            Some(state) => gravity_frame::step_player_with(
                &mut self.players.body,
                &state,
                TICK_DT,
                -SV_GRAVITY,
                go,
                &scene,
                &extras,
            ),
        }
        self.body_colliders = bodies;
        if let Some((reach, extent)) = self.players.hands.reach() {
            self.portals
                .hold_player_back(self.players.me(), before, reach, extent);
        }
    }

    /// A LogicState's values now (`_runtime_data`), for the editor's page.
    pub fn logic_state(&self, o: ObjectRef) -> Option<&fio_logic::values::StateMap> {
        self.index.logic_data(self.index.lookup(o)?)
    }

    /// One fixed tick fed as `FioTestSession.step` feeds it: the input is
    /// written to the latch, then the tick consumes it.
    /// (The first player's; [`Self::set_input`] is another's.)
    pub fn step(&mut self, world: &mut World, input: &TickInput) {
        self.players.input.feed(input.into());
        self.run_tick(world);
    }

    /// One logic tick on the input currently latched: the whole gameplay
    /// schedule of `_tick_play_mode`. Every entry point (`step`, `tick`,
    /// `advance`) runs exactly this.
    fn run_tick(&mut self, world: &mut World) {
        fio_prof::scope!("tick");
        tally::stage("game: begins");
        self.game_begins(world);
        self.keep_players_in_world();
        self.play_tick(world);
        tally::stage("game: its turn");
        // The game's own code, last: all that the tick did is there to be
        // told, in a cinematic too, and what it asks for is in the frame.
        self.game_turn(world);
        self.keep_players_in_world();
        self.stream_put(world);
        tally::stage("grid: the tick's end");
        self.grid
            .sync(world, &self.gameplay.state.movers, &self.solver);
        tally::stage("streaming: paged out");
        let mut motion = std::mem::take(&mut self.motion);
        motion.after_tick(self, world);
        self.motion = motion;
        // What the streaming has parked far away goes to the disk.
        let Some(streaming) = self.streaming.as_mut() else {
            return;
        };
        if let Some(paging) = streaming.paging.as_mut() {
            let (log, grid) = (&mut self.write_log, &mut self.grid);
            paging.page_out(
                world,
                log,
                &streaming.cells,
                grid,
                &self.solver,
                &self.monsters,
                &self.root,
            );
        }
    }

    /// [`PlayerSlot::keep_in_world`] of each: where a tick begins, after the
    /// players have moved, and where it ends.
    fn keep_players_in_world(&mut self) {
        self.players.iter_mut().for_each(|p| p.keep_in_world());
    }

    /// A still LogicCamera's view goes on; whether the world waits for it
    /// (before play starts): then nothing happens in this tick, and what is
    /// pressed is not the player's.
    fn waits_for_a_view(&mut self, world: &World) -> bool {
        use crate::input::Action;
        let me = self.players.input.pending().actions;
        let key = (Action::ALL.iter()).any(|&a| a != Action::Sprint && me.has(a));
        let alone = self.players.len() == 1;
        let over = self.gameplay.state.level_complete_ui.is_some();
        let rng = &self.monsters.combat.rng;
        // (A copy is asked: what is thrown in play stays the same.)
        let number = || rng.clone().getrandbits(32);
        let views = &mut self.cutscene.views;
        let waits = views.tick(world, TICK_DT, alone, key, over, number);
        views.at = views.seen(world).map(|(eye, _)| eye.pos);
        if !waits {
            return false;
        }
        for p in self.players.iter_mut() {
            p.input.consume_tick();
        }
        self.ticks += 1;
        self.clock += TICK_DT;
        true
    }

    fn play_tick(&mut self, world: &mut World) {
        if self.waits_for_a_view(world) {
            return;
        }
        // The tick's `time.perf_counter()` (the clock this tick ends on).
        let now = self.clock + TICK_DT;
        self.motion.flew = false;
        tally::stage("explosions: finished");
        // `_tick`: explosions that have played go back to their type (a
        // FIRE burns again), before the play tick (`finish_explosions`).
        self.explosions
            .finish_explosions(&mut blast_cx!(self, world, now));
        // `_tick_play_mode`, in its order. The head: movers and doors (for
        // platform carrying), then the Rotate animations.
        tally::stage("movers, doors, groups");
        let _span = fio_prof::Scope::new("movers");
        // What each player stands on, and how it is turned, before it moves.
        let mut spins = [None; MAX_PLAYERS];
        for (spin, p) in spins.iter_mut().zip(self.players.iter()) {
            *spin = crate::ride_spin::start(&self.gameplay.state.movers, &p.body);
        }
        self.gameplay.head(parts!(self, world));
        // `groups.update()` ends with `models.follow()`.
        self.follow_models(world);
        drop(_span);
        tally::stage("carried lights, paths, rotations");
        // What movers carry, and what moves by itself: parented lights, the
        // lights on paths, the Rotate animations (then
        // `groups.follow_models()`), parented portals and decals.
        self.gameplay.carried(parts!(self, world));
        self.follow_models(world);
        self.carry_portals(world);
        self.make_aboard(world);
        if self.props.movers_loaded {
            let movers = &self.gameplay.state.movers;
            self.props.movers_put(&self.grid, movers);
        }
        {
            let state = &mut self.gameplay.state;
            let (log, solver) = (&mut self.write_log, &self.solver);
            state
                .parenting
                .update_decals(world, log, &state.movers, solver, &mut state.watch);
        }
        // A rider turns with what turned under them (owner, 2026-12-16).
        for (i, (spin, p)) in spins.into_iter().zip(self.players.iter_mut()).enumerate() {
            let table = &self.gameplay.state.movers;
            let before = p.body.angle;
            crate::ride_spin::carry(spin, table, world, &self.solver, &mut p.body);
            self.motion.spun[i] = p.body.angle - before;
        }
        tally::stage("game keys");
        // The keys the map gives its game, in every tick: what they set off
        // is done with what follows.
        self.tell_game_keys(world);
        self.gunfire.friendly_fire = self.players.len() > 1 && self.players_hurt_each_other(world);
        self.let_flyers_fly(world);
        tally::stage("io, gravity volumes, timers, fades");
        // The I/O system's delayed events, the logic timers, light fades.
        tally::rows(self.gameplay.state.gravity.volumes.len());
        let free = self.gameplay.timers(parts!(self, world), &self.grid);
        self.swap_unseen(world);
        self.run_requests(world, now);
        tally::stage("sky cycle");
        // The time of day: after the light fades, so the lights it drives
        // are its own this tick (`sky_cycle_runtime.update(delta)`).
        self.sky_cycle.update(world, &mut self.write_log, TICK_DT);
        self.gameplay.state.how_light.follow(&self.sky_cycle);
        tally::stage("texture lights");
        // The animation clock and the lights that follow a picture: after
        // the sky cycle, which tints them.
        for (thing, colour) in self.sky_cycle.tints.drain(..) {
            self.texture_lights.set_tint(thing, colour);
        }
        self.texture_lights
            .update(world, &mut self.write_log, TICK_DT);
        tally::stage("cutscene");
        // The cinematic camera advances, and while it plays the tick's
        // input is consumed and nothing else runs.
        if self.cutscene.active() {
            let state = &mut self.gameplay.state;
            state.watch.sync(world);
            let known = !self.write_log.has_pending();
            let version = state.watch.nodes.wrapping_add(self.index.epoch);
            self.cutscene.nodes = known.then_some(version);
        }
        {
            let mut cx = crate::cutscene::Cx {
                world,
                index: &mut self.index,
                log: &mut self.write_log,
                root: &self.root,
            };
            let mut io = crate::io_host::CutsceneBridge {
                io: &mut self.gameplay.io,
                players: &mut self.players,
                state: &mut self.gameplay.state,
                solver: &self.solver,
                grid: &self.grid,
            };
            self.cutscene.update(&mut cx, &mut io, TICK_DT);
        }
        // The actors a track moved: their bodies take where they are now.
        for h in self.cutscene.moved_actors.drain(..) {
            self.props.sync_entity_position(world, h, true);
        }
        self.stream_moved(world);
        // The cinematic and the level-complete screen freeze the tick.
        // The player's death does not (owner, 2026-12-16; Python freezes
        // here too): only the dead player stops, and the world goes on
        // around them (movers, monsters, bodies, triggers, I/O, portals).
        if self.cutscene.active() || !free {
            // A Zoom screen lets go of the player at once.
            if self.players.iter().any(|p| p.gui.holds_player()) {
                self.leave_screen(world);
            }
            for p in self.players.iter_mut() {
                p.input.consume_tick();
            }
            // The movers have gone on all the same, with what is on them.
            self.grid
                .sync_in_tick(world, &self.gameplay.state.movers, &self.solver);
            self.props.carry_alone(
                world,
                &mut self.write_log,
                &self.grid,
                &self.gameplay.state.movers,
                Some(&self.gameplay.state.gravity),
            );
            self.ticks += 1;
            self.gameplay.state.colour_fades.step();
            self.clock += TICK_DT;
            self.explosions
                .effects
                .project(world, &mut self.monsters.combat.rng);
            return;
        }
        tally::stage("grid: before the player");
        self.grid
            .sync_in_tick(world, &self.gameplay.state.movers, &self.solver);
        tally::stage("player");
        let _span = fio_prof::Scope::new("player");
        self.hear_outputs();
        for place in 0..self.players.len() {
            self.players.act_as(place);
            if self.players.dead() {
                // A dead player neither moves, looks, uses, shoots nor
                // switches: the latched input is spent and nothing of it is
                // kept. The world still advances.
                // (A GUI on the screen that has their pointer goes on: a
                // game's own death screen, `DeathScreen::of`.)
                let own = self.death_screen(world).is_none();
                // Whoever dies while reading a screen lets go of it, or they
                // would come back still held at it.
                if self.players.gui.zoom.is_some() {
                    self.gui.drop_zoom(&mut gui_cx!(self, world));
                }
                let me = self.players.me();
                let did = me.input.consume_tick();
                me.last = Default::default();
                me.gui.when_dead = own;
                if own && me.gui.pointer.is_some() {
                    let counts = TICK_DT / MOUSE_SENSITIVITY;
                    me.gui.add_cursor_motion(
                        did.look.0 + did.turn.0 * counts,
                        did.look.1 + did.turn.1 * counts,
                    );
                    for a in [Action::Use, Action::Fire] {
                        me.last.actions.set(a, did.does(a));
                    }
                }
            } else {
                self.player_phase(world);
            }
        }
        self.players.act_as(0);
        self.keep_players_in_world();
        self.ticks += 1;
        self.gameplay.state.colour_fades.step();
        self.clock += TICK_DT;
        let mine = self.together.as_ref().map(|t| t.mine);
        for (place, p) in self.players.iter_mut().enumerate() {
            if p.vitals.dead {
                continue;
            }
            let state = &mut self.gameplay.state;
            let from = state.sounds.len();
            water_sounds(
                p,
                &mut state.sounds,
                &mut self.monsters.combat.noise,
                self.clock,
            );
            if mine.is_some_and(|m| m != place) {
                crate::ahead::from_there(&mut state.sounds[from..], p.pos());
            }
        }
        drop(_span);
        tally::stage("gui boards");
        // `gui_runtime.tick(use_key)`: a screen aimed at takes the use key
        // before doors do.
        self.gui.tick_boards(&mut gui_cx!(self, world));
        tally::stage("gui aim, use key");
        for place in 0..self.players.len() {
            self.players.act_as(place);
            let pressed = self.players.last.does(Action::Use);
            let taken = self.gui.tick(&mut gui_cx!(self, world), pressed);
            self.players.use_key = pressed && !taken;
            let use_key = self.players.use_key;
            self.gameplay.interact(parts!(self, world), use_key);
        }
        self.players.act_as(0);
        self.run_requests(world, now);
        tally::stage("pickups");
        // `prop_runtime.tick(delta, use_key)`: pickups, respawns, carrying.
        {
            fio_prof::scope!("props");
            let mut cx = crate::pickups::Cx {
                parts: parts!(self, world),
                gameplay: &mut self.gameplay,
                grid: &self.grid,
                kill_height: self.kill_height,
                physics: &mut self.props,
                portals: Some(crate::pickups::PortalReach {
                    portals: &mut self.portals,
                    moving: &self.moving,
                    meshes: &self.meshes,
                }),
            };
            self.pickups.tick(&mut cx, TICK_DT);
            self.pickups.monsters_take(&mut cx, &mut self.monsters);
        }
        for at in self.pickups.taken_at.drain(..) {
            let noise = &mut self.monsters.combat.noise;
            noise.emit(at, "pickup", crate::sounds::COLLECT_LOUDNESS, self.clock);
        }
        for (who, n) in self.pickups.ran_down.drain(..) {
            self.hurt_numbers.no_hit(who, n);
        }
        let monsters = self.monsters.handles();
        let players = self.players.iter().map(|p| p.vitals.health);
        self.hurt_numbers.tick(world, monsters, players, TICK_DT);
        self.smoke
            .tick(&mut self.grid, self.players.iter_mut(), TICK_DT);
        tally::stage("monsters: left behind");
        // What the monsters that have died carried, for this session.
        for (pos, kit) in self.monsters.left_behind(world, &mut self.write_log) {
            if let Ok(Some(rec)) = self.spawn_factory().build("prop_physics", pos, kit) {
                let h = self.add_session_record(world, &rec);
                self.pickups.let_fall(h);
            }
        }
        tally::stage("held transits");
        // A held body the hands took through a portal
        // (`take_held_through`): its event and transit sound.
        if !self.portals.held_transits.is_empty() {
            let transits = std::mem::take(&mut self.portals.held_transits);
            self.emit_body_transits(&transits);
            self.portals.held_transits = transits;
            self.portals.held_transits.clear();
            self.dispatch_portal_events(world);
        }
        let mine = self.together.as_ref().map(|t| t.mine);
        for (place, p) in self.players.iter_mut().enumerate() {
            let sounds = &mut self.gameplay.state.sounds;
            let from = sounds.len();
            p.arms.take_switch_sounds(sounds);
            if mine.is_some_and(|m| m != place) {
                crate::ahead::from_there(&mut sounds[from..], p.pos());
            }
        }
        tally::stage("physics");
        // `physics_world.step(delta, player)`, after the player and props.
        // (Soma reads the flags the journal names in each step itself.)
        self.gameplay.state.things_touched = false;
        let _span = fio_prof::Scope::new("physics");
        let field = Some(&self.gameplay.state.gravity);
        // Events are recorded only while a plugin is subscribed to one.
        let wanted = self.plugin_events.physics_wanted();
        self.props.soma.events_wanted = wanted;
        let (before, n) = self.players.positions();
        self.props.step(
            world,
            &mut self.write_log,
            &self.grid,
            &self.gameplay.state.movers,
            field,
            &mut self.players,
            TICK_DT,
        );
        for (i, (p, was)) in self.players.iter().zip(&before[..n]).enumerate() {
            let now = p.pos();
            self.motion.shoved[i] = std::array::from_fn(|k| now[k] - was[k]);
        }
        drop(_span);
        tally::stage("physics: after");
        // `ExplosionRuntime._impact`: a barrel knocked hard is hurt by it.
        for knock in self.props.take_impacts() {
            let now = self.clock;
            judged!(self, {
                let hits = &mut self.gameplay.state.hits;
                self.explosions
                    .impact(world, &self.players, hits, knock, now);
                self.explosions
                    .light_fires(&mut blast_cx!(self, world, now));
            });
        }
        // `PropSession._on_rest`. (Python means to in every session, but asks
        // for it before the physics world is there: a deviation.)
        for h in std::mem::take(&mut self.props.rested) {
            self.gameplay
                .fire_thing_output(parts!(self, world), h, "OnRest");
            let now = self.clock;
            self.run_requests(world, now);
        }
        // `logic_thread`: a heavy body crushed the player.
        for place in 0..self.players.len() {
            if let Some(by) = self.players[place].crushed.take() {
                let damage = fio_physics::rules::CRUSH_DAMAGE as f64;
                self.strike_player(world, place, damage, &Blow::new("crush", by));
            }
        }
        if wanted {
            self.emit_physics_events();
        }
        tally::stage("monsters meet bodies");
        // `meet.after_step(physics_world)`: bodies and monsters meet
        // (`crate::monster_physics`); nothing at all on a map without
        // monsters.
        if !self.monsters.handles().is_empty() && self.meet.begin(&self.props.soma, true) {
            let _span = fio_prof::Scope::new("monster physics");
            let (meet, physics) = (&mut self.meet, &mut self.props);
            let now = self.clock;
            judged!(
                self,
                self.monsters.with_ai(
                    parts!(self, world),
                    &mut self.gameplay,
                    &self.grid,
                    now,
                    |ai, cx| meet.pass(ai, cx, physics),
                )
            );
            self.props.flush_writes(world, &mut self.write_log);
        }
        tally::stage("crossed cells");
        // `prop_runtime.sync_physics_positions()`: the Prop index takes the
        // bodies that crossed a cell back into line, and the crossed-cell
        // event goes out (Big World re-files the same bodies).
        let mut bodies = std::mem::take(&mut self.crossed_bodies);
        self.props.changed_cell(&mut bodies);
        if !bodies.is_empty() {
            // The Prop index has no brushes.
            let mut crossed = std::mem::take(&mut self.crossed);
            crossed.clear();
            crossed.extend(bodies.iter().filter_map(|o| match *o {
                ObjectRef::Thing(h) => Some(h),
                ObjectRef::Brush(_) => None,
            }));
            self.pickups.refile(world, &crossed);
            if self
                .plugin_events
                .wants(crate::plugin_events::CROSSED_CELL_EVENT)
            {
                self.plugin_events
                    .emit(crate::plugin_events::PluginEvent::CrossedCell {
                        entities: bodies.clone(),
                    });
            }
            self.crossed = crossed;
            self.stream_bodies(world, &bodies);
        }
        self.crossed_bodies = bodies;
        tally::stage("triggers");
        let _span = fio_prof::Scope::new("triggers");
        self.gameplay.triggers(parts!(self, world));
        // A thing a trigger teleported: its body takes where it is now.
        for h in self.gameplay.state.bodies_moved.drain(..) {
            self.motion.placed(h);
            self.props.sync_entity_position(world, h, true);
        }
        drop(_span);
        self.run_requests(world, now);
        // `_apply_player_damage` of the hurt triggers, on the players' health.
        for place in 0..self.players.len() {
            for (damage, blow) in std::mem::take(&mut self.players[place].pending_damage) {
                self.strike_player(world, place, damage as f64, &blow);
            }
        }
        for (h, damage) in std::mem::take(&mut self.gameplay.state.monsters_struck) {
            // What lies dead in the trigger is not hurt again.
            if fio_ai::host::props_of(world, h).is_some_and(|p| fio_ai::supplies::health(p) > 0) {
                let blow = Blow::new("trigger", fio_ai::blow::By::Nobody);
                self.hurt_monster(world, h, damage, blow);
            }
        }
        tally::stage("goals");
        // After the triggers and before the portals: putting away takes the
        // prompt's place, the goals' line only a place that is free.
        let goals = self.pickups.goals.line(world, self.clock);
        for p in self.players.iter_mut() {
            if let Some(line) = self.pickups.receptacles.prompt(world, p) {
                p.hud.set_message(&line);
            } else if !goals.is_empty() && p.hud.hud_message.is_empty() {
                p.hud.set_message(goals);
            }
        }
        tally::stage("streaming");
        self.fit_streaming();
        let _span = fio_prof::Scope::new("streaming");
        self.follow_sections(world);
        self.stream(world);
        drop(_span);
        tally::stage("portals");
        // `portal_runtime.update(delta)`: after triggers and the plugin tick.
        let _span = fio_prof::Scope::new("portals");
        self.portals_phase(world);
        self.nav_record_tick(world);
        drop(_span);
        self.portals.flush(world, &mut self.write_log);
        // Whoever went through a portal has the other side there at once
        // (Python: a tick later, the floor included).
        self.stream_put(world);
        tally::stage("player combat");
        // The player's combat (`crate::combat`), in `_tick_play_mode`'s order.
        for place in 0..self.players.len() {
            self.players.act_as(place);
            let (shots, from) = (self.players.arms.shots, self.gameplay.state.sounds.len());
            let seen = self.together.as_ref().is_some_and(|t| t.mine == place && t.ahead.heard);
            self.monsters.combat.flashes.seen = seen;
            judged!(self, self.player_combat(world, now));
            self.monsters.combat.flashes.seen = false;
            self.hear_shots(place, shots, from);
        }
        self.players.act_as(0);
        tally::stage("marks, noise, projectiles");
        let cx = combat_cx!(self, world, now);
        self.gunfire.update_bullet_marks(now);
        cx.monsters
            .combat
            .noise
            .prune(crate::combat::NOISE_KEPT_SECONDS, now);
        judged!(
            self,
            self.gunfire
                .update_projectiles(&mut combat_cx!(self, world, now), TICK_DT)
        );
        self.motion.flew = true;
        self.swallow(world, now);
        tally::stage("explosions");
        // Explosive Props that shots or blasts have finished off go up now
        // (`explosion_runtime.update()`).
        judged!(
            self,
            self.explosions.update(&mut blast_cx!(self, world, now))
        );
        if !self.explosions.gibbed.is_empty() {
            self.gunfire
                .bleed_blasted(&mut combat_cx!(self, world, now));
        }
        // (A game with a menu of its own says itself who comes when.)
        if std::mem::take(&mut self.begins) && !(self.game.is_some() && self.has_own_menu()) {
            self.arrives_at(world, self.players[0].id, self.start.thing);
        }
        if !self.gunfire.arrivals.is_empty() {
            let there = |a: &crate::combat::Arrival| now - a.born < crate::combat::Arrival::LASTS;
            self.gunfire.arrivals.retain(there);
        }
        if !self.monsters.combat.hurt.is_empty() || !self.gunfire.spurts.is_empty() {
            self.gunfire.bleed_hurt(&mut combat_cx!(self, world, now));
        }
        tally::stage("effects");
        // The frame's projection: Effects that came this tick get their rows
        // (`EntityTable` reconcile, `effect_store.rebuild_tail`).
        self.explosions
            .effects
            .project(world, &mut self.monsters.combat.rng);
    }

    /// The acting player's hand on their weapons this tick: a switch, the
    /// slots chosen, the fire button.
    fn player_combat(&mut self, world: &mut World, now: f64) {
        let me = self.players.me();
        me.arms.advance_switch(TICK_DT);
        me.arms
            .advance_gui_lower(TICK_DT, me.gui.focus.is_some() || me.hands.held.is_some());
        for &slot in &me.last.slots {
            me.arms.select_slot(slot);
        }
        if me.last.does(Action::NextWeapon) {
            me.arms.step_slot(1);
        }
        if me.last.does(Action::PrevWeapon) {
            me.arms.step_slot(-1);
        }
        me.arms.take_switch_sounds(&mut self.gameplay.state.sounds);
        self.gunfire.bite(&mut combat_cx!(self, world, now));
        if !self.players.me().last.does(Action::Fire) {
            // (A click's further shots, of one who shoots faster.)
            if self.players.arms.more.is_some() && !self.players.dead() {
                self.gunfire
                    .shoots(&mut combat_cx!(self, world, now), false);
            }
            return;
        }
        // Aimed at a screen, the fire button presses it (no shot); a Zoom
        // screen holding the player takes it whatever it is on.
        if self.gui.press(&mut gui_cx!(self, world))
            || self.players.gui.holds_player()
            || self.players.dead()
        {
            return;
        }
        debug_assert_eq!(now, self.clock);
        // Holding a body, the fire button throws it (`prop_runtime.throw()`).
        if self.players.hands.held.is_some() {
            let mut cx = crate::pickups::Cx {
                parts: parts!(self, world),
                gameplay: &mut self.gameplay,
                grid: &self.grid,
                kill_height: self.kill_height,
                physics: &mut self.props,
                portals: None,
            };
            if self.pickups.throw(&mut cx) {
                return;
            }
        }
        self.gunfire.shoots(&mut combat_cx!(self, world, now), true);
    }

    /// The sounds asked for since the last call, in order
    /// (`game_state.consume_sounds()`), for the audio layer.
    pub fn take_sounds(&mut self) -> Vec<crate::sounds::SoundRequest> {
        std::mem::take(&mut self.gameplay.state.sounds)
    }

    /// The debug console toasts the simulation queued since the last call
    /// (a physics body given the standard mass for want of its own).
    pub fn take_notices(&mut self) -> Vec<String> {
        let mut out: Vec<String> = self.disk_notice.take().into_iter().collect();
        if let Some(paging) = self.streaming.as_mut().and_then(|s| s.paging.as_mut()) {
            out.extend(paging.take_notices());
        }
        out.extend(self.props.take_notices());
        out
    }

    /// [`PlaySession::take_sounds`] into `out` (no allocation once warm).
    pub fn drain_sounds(&mut self, out: &mut Vec<crate::sounds::SoundRequest>) {
        out.append(&mut self.gameplay.state.sounds);
    }

    /// `for kind, entity, data in physics_world.drain_events():
    /// _plugin_emit('physics.' + kind, entity=entity, **data)`.
    fn emit_physics_events(&mut self) {
        use crate::plugin_events::PluginEvent as P;
        use fio_physics::soma::after::Event as E;
        let mut events = std::mem::take(&mut self.soma_events);
        self.props.soma.drain_events(&mut events);
        let props = &self.props;
        for e in &events {
            self.plugin_events.emit(match *e {
                E::Rest { row } => P::Rest {
                    entity: props.entity(row),
                },
                E::Landed { row, speed } => P::Landed {
                    entity: props.entity(row),
                    speed,
                },
                E::Toppled { row, axis, sign } => P::Toppled {
                    entity: props.entity(row),
                    axis,
                    sign,
                },
                E::Contact {
                    row,
                    other,
                    axis,
                    speed,
                    normal,
                } => P::Contact {
                    entity: props.entity(row),
                    other: other.map(|o| props.entity(o)),
                    axis,
                    speed,
                    normal,
                },
            });
        }
        self.soma_events = events;
    }

    /// `_update_parented_portals()`: each parented portal with its mover, in
    /// every tick (a cinematic's too).
    fn carry_portals(&mut self, world: &mut World) {
        if !self.portals.any_carried() {
            return;
        }
        let scene = Scene {
            world,
            grid: Some(&self.grid),
            moving: &self.moving,
            runtime: &self.gameplay.state.movers,
            terrain: None,
            solver: &self.solver,
            gravity: None,
            zero_g: false,
        };
        self.portals.update_parented(&scene);
        self.portals.flush(world, &mut self.write_log);
    }

    /// What the inputs delivered in the phase just run asked of the systems
    /// that phase does not hold: explosions, the Effects' clocks, the Shake,
    /// Props collected and brought back, bodies woken.
    pub(crate) fn run_requests(&mut self, world: &mut World, now: f64) {
        self.sections_switched(world);
        self.swap_models(world);
        self.make_asked(world);
        judged!(
            self,
            self.explosions
                .run_requests(&mut blast_cx!(self, world, now))
        );
        for h in self.gameplay.state.bodies_woken.drain(..) {
            // `_wake_physics_body`: not one the hands or `pick` hold.
            if let Some(row) = self.props.row_of(h) {
                if !self.props.soma.kinematic[row] {
                    self.props.soma.wake(row, None);
                }
            }
        }
    }

    /// Deliver an entity input now (`io_manager._execute_input`): the
    /// console's and the tests' way in.
    pub fn fire_input(&mut self, world: &mut World, target: &str, input: &str, parameter: &str) {
        self.stays(world, target);
        self.gameplay
            .input(parts!(self, world), target, input, parameter);
        let now = self.clock;
        self.run_requests(world, now);
    }

    /// [`PlaySession::fire_input`] to exactly the object with UUID
    /// `target_id` (`ent_fire`: the name found it; two objects may share it).
    pub fn fire_input_to(
        &mut self,
        world: &mut World,
        target: &str,
        target_id: &str,
        input: &str,
        parameter: &str,
    ) {
        self.stays(world, target_id);
        self.stays(world, target);
        self.gameplay
            .input_to(parts!(self, world), target, target_id, input, parameter);
        let now = self.clock;
        self.run_requests(world, now);
    }

    /// Put a thing at `pos`, its body with it (the console's `setpos`), as a
    /// teleport trigger does; Stop puts it back.
    pub fn place_thing(&mut self, world: &mut World, h: Handle, pos: [f64; 3]) {
        self.write_log
            .set_thing_pos(world, h, fio_math::DVec3::from_array(pos), false);
        self.gameplay.state.bodies_moved.push(h);
    }

    /// The console's `angle`: player `id` (0: the first) turns.
    pub fn turn_player(&mut self, id: u32, turn: Turn) -> bool {
        let slot =
            self.players
                .iter_mut()
                .enumerate()
                .find(|(n, p)| if id == 0 { *n == 0 } else { p.id == id });
        let Some((_, p)) = slot else { return false };
        match turn {
            Turn::Right(degrees) => p.body.angle -= degrees.to_radians(),
            Turn::Toward(at) => {
                let from = p.pos();
                if let Some(angle) = heading(from, at) {
                    p.body.angle = angle;
                }
            }
        }
        true
    }

    /// The same for an entity, about the upright axis. False for one that
    /// faces nowhere.
    pub fn turn_thing(&mut self, world: &mut World, h: Handle, turn: Turn) -> bool {
        let Some(row) = world.things.row(h) else {
            return false;
        };
        let (kind, p) = (&*world.things.kind[row], &world.things.props[row]);
        // A PlayerStart's Angle grows to the right, every other to the left
        // from +Z.
        let start = kind == "playerstart";
        let turned = |v: f64| match turn {
            Turn::Right(degrees) => (v + if start { degrees } else { -degrees }).rem_euclid(360.0),
            Turn::Toward(at) => match heading(world.things.pos[row].to_array(), at) {
                Some(a) => (if start {
                    270.0 - a.to_degrees()
                } else {
                    a.to_degrees()
                })
                .rem_euclid(360.0),
                None => v,
            },
        };
        // What it goes back to after a search is where it was turned.
        let home = self
            .monsters
            .ai
            .states
            .get(&h)
            .map(|st| turned(st.home_angle));
        let portal = kind == "portal";
        let mut now: Vec<(&'static str, Value)> = Vec::new();
        let Some(by) = faces_by(kind, p) else {
            return false;
        };
        if let Some(y) = by {
            let mut r = [0.0; 3];
            match p.get("rotation").and_then(Value::as_array) {
                Some(a) => r.iter_mut().zip(a).for_each(|(r, v)| *r = number(Some(v))),
                None if portal => r[0] = number(p.get("angle")),
                None => {}
            }
            let mut out: Vec<Value> = r.iter().map(|v| Value::Float(*v)).collect();
            out[y] = Value::Float(turned(r[y]));
            if portal {
                now.push(("angle", out[y].clone()));
            }
            now.push(("rotation", Value::Array(out)));
        } else {
            now.push(("angle", Value::Float(turned(number(p.get("angle"))))));
        }
        let keys: Vec<&str> = now.iter().map(|(k, _)| *k).collect();
        self.write_log
            .write_keys(world, ObjectRef::Thing(h), &keys, false, |r| {
                for (k, v) in &now {
                    r.insert(*k, v.clone());
                }
            });
        if let (Some(home), Some(st)) = (home, self.monsters.ai.states.get_mut(&h)) {
            st.home_angle = home;
        }
        self.gameplay.state.bodies_moved.push(h);
        true
    }

    /// The console's `push`, to player `id` (0: the first): `speed` more
    /// along `way`. One pushed up is not still falling.
    pub fn push_player(&mut self, id: u32, way: Way, speed: f64) -> Result<(), &'static str> {
        let slot =
            self.players
                .iter_mut()
                .enumerate()
                .find(|(n, p)| if id == 0 { *n == 0 } else { p.id == id });
        let Some((_, p)) = slot.filter(|(_, p)| !p.vitals.dead) else {
            return Err("is nobody alive");
        };
        let Some(u) = way.vector(p.pos(), Some(p.body.angle)) else {
            return Err("is there already");
        };
        let v = &mut p.body.velocity;
        let up = u[1] * speed;
        v.x = (v.x as f64 + u[0] * speed) as f32;
        v.z = (v.z as f64 + u[2] * speed) as f32;
        if up > 0.0 {
            v.y = (f64::from(v.y).max(0.0) + up) as f32;
            p.body.on_ground = false;
        } else {
            v.y = (v.y as f64 + up) as f32;
        }
        Ok(())
    }

    /// The same for a Monster, which is knocked along the ground, or for a
    /// Prop with a body in Soma, whatever it weighs.
    pub fn push_thing(
        &mut self,
        world: &mut World,
        h: Handle,
        way: Way,
        speed: f64,
    ) -> Result<(), &'static str> {
        use crate::explosions::BlastPush;
        let Some(row) = world.things.row(h) else {
            return Err("is gone");
        };
        let monster = &*world.things.kind[row] == fio_ai::host::MONSTER_KIND;
        let body = self.props.body(h);
        if !monster && body.is_none() {
            return Err("is neither a Monster nor a Prop with physics");
        }
        let faces = facing_of(world, row);
        let Some(u) = way.vector(world.things.pos[row].to_array(), faces) else {
            return Err(if matches!(way, Way::Toward(_)) {
                "is there already"
            } else {
                "does not face any way"
            });
        };
        if monster {
            let p = &world.things.props[row];
            if world.things.is_off(row) || p.get("dead").is_some_and(Value::truthy) {
                return Err("is dead, hidden or disabled");
            }
            let (x, z) = (u[0] * speed, u[2] * speed);
            let along = (x * x + z * z).sqrt();
            if along < 1e-6 {
                return Err("is a Monster: it is only pushed along the ground");
            }
            self.monsters.ai.knock_back(h, x, z, along);
            return Ok(());
        }
        let mass = body.map_or(0.0, |b| b.mass);
        match self.props.impulse(h, u.map(|v| v * speed * mass), None) {
            true => Ok(()),
            false => Err("is held, frozen or has its physics off"),
        }
    }

    /// The console's `respawn`, of player `id` (0: the first): alive, at
    /// full health and without armour, at `at`, else where it began. What
    /// it carries it keeps. A PlayerStart turns it its own way, and a
    /// LogicCamera has its eye where that is, looking as it does.
    pub fn respawn_player(
        &mut self,
        world: &World,
        id: u32,
        at: Option<([f64; 3], Option<Handle>)>,
    ) -> bool {
        let first = (self.start.pos, self.start.angle);
        let slot =
            self.players
                .iter_mut()
                .enumerate()
                .find(|(n, p)| if id == 0 { *n == 0 } else { p.id == id });
        let Some((place, p)) = slot else { return false };
        self.motion.through[place] = true;
        let seen = at
            .and_then(|(_, h)| world.things.row(h?))
            .filter(|&r| world.things.kinds[r] == fio_world::kind::Kind::LogicCamera)
            .map(|r| crate::views::eye(world.things.pos[r].to_array(), &world.things.props[r]));
        let (pos, angle) = match at {
            Some((pos, start)) => {
                let row = start
                    .and_then(|h| world.things.row(h))
                    .filter(|&r| &*world.things.kind[r] == "playerstart");
                (pos, row.and_then(|r| facing_of(world, r)))
            }
            None => (p.start, (p.start == first.0).then(|| game_angle(first.1))),
        };
        p.vitals.dead = false;
        p.vitals.gibbed = false;
        p.vitals.health = p.vitals.max_health;
        p.vitals.armor = 0.0;
        p.vitals.damage_marks.clear();
        p.pending_damage.clear();
        p.crushed = None;
        p.killed_by.clear();
        p.body.pos = fio_math::Vec3::new(pos[0] as f32, pos[1] as f32, pos[2] as f32);
        p.body.velocity = fio_math::Vec3::ZERO;
        p.body.on_ground = false;
        p.body.ground_object = None;
        if let Some(angle) = angle {
            (p.body.angle, p.body.pitch) = (angle, 0.0);
        }
        // (Who only looks on through a camera is not heard.)
        if seen.is_none() {
            self.gameplay.state.sounds.push(crate::sounds::spawned(pos));
        }
        if let Some(seen) = seen {
            (p.body.angle, p.body.pitch) = (seen.angle, seen.pitch);
            let up = fio_math::DVec3::from(eye_of(&p.body).pos) - p.body.pos.as_dvec3();
            p.body.pos = (fio_math::DVec3::from(seen.pos) - up).as_vec3();
        }
        p.prev_eye_pos = eye_of(&p.body).pos;
        p.passage = None;
        p.teleported = true;
        let (id, start) = (p.id, at.map_or(Some(self.start.thing), |(_, start)| start));
        if let (Some(start), None) = (start, seen) {
            self.arrives_at(world, id, start);
        }
        true
    }

    /// Player `id` has come at the PlayerStart `start`: its spawn effect.
    pub fn arrives_at(&mut self, world: &World, id: u32, start: Handle) {
        let row = world.things.row(start);
        let is = |r: &usize| &*world.things.kind[*r] == "playerstart";
        let look = row
            .filter(is)
            .and_then(|r| crate::entity_rows::spawn_effect(&world.things.props[r]));
        let at = self.players.named(id).map(|p| p.pos());
        if let (Some(tint), Some(at)) = (look, at) {
            self.arrive(world, crate::combat::Comer::Player(id), at, tint);
        }
    }

    /// The LogicCamera who watches the game begins at, if the map has one:
    /// one of several by chance, and what is thrown in play stays the same.
    pub fn camera_for_spectators(&self, world: &World) -> Option<Handle> {
        let number = self.monsters.combat.rng.clone().getrandbits(32);
        crate::views::for_spectators(world, number)
    }

    /// After a Monster's or a Prop's `Respawn` input: at `at`, else where it
    /// began, still, and thinking of nothing it knew.
    pub fn respawn_thing_at(&mut self, world: &mut World, h: Handle, at: Option<[f64; 3]>) {
        let began = || self.write_log.authored_pos(world, h).map(|p| p.to_array());
        let Some(at) = at.or_else(began) else { return };
        self.monsters.ai.states.remove(&h);
        self.gameplay.state.sounds.push(crate::sounds::spawned(at));
        if let Some(row) = self
            .props
            .row_of(h)
            .filter(|&r| self.props.soma.pushable(r))
        {
            self.props.soma.wake(row, Some([0.0; 3]));
            self.props.soma.rows.spin[row] = [0.0; 3];
        }
        self.place_thing(world, h, at);
    }

    /// The console's `speed`, of player `id` (0: the first).
    pub fn set_player_speed(&mut self, id: u32, times: f64) -> bool {
        let p = self.player_named(id);
        p.map(|p| p.body.speed_scale = times).is_some()
    }

    /// Player `id` as the console names them (0: the first).
    pub fn player_named(&mut self, id: u32) -> Option<&mut crate::players::PlayerSlot> {
        let mut all = self.players.iter_mut().enumerate();
        let it = all.find(|(n, p)| if id == 0 { *n == 0 } else { p.id == id });
        it.map(|(_, p)| p)
    }

    /// The console's `arrive`: light and fire of the colour `tint` round whoever
    /// is at `at`, from the floor under them.
    pub fn arrive(&mut self, world: &World, who: crate::combat::Comer, at: [f64; 3], tint: [u8; 3]) {
        /// The floor further down than this is not what they stand on.
        const UNDER: f64 = 130.0;
        const FEET: f64 = 50.0;
        let row = match who {
            crate::combat::Comer::Thing(h) => world.things.row(h),
            _ => None,
        };
        let high = |r: usize| world.things.props[r].get("sprite_height")?.as_f64();
        // (A monster's picture has some room over its head.)
        let size = row.and_then(high).map_or(1.0, |h| (h / 130.0).clamp(0.4, 4.0));
        let [x, y, z] = at;
        let floor = self.grid.raycast_down(x, z, y, 0);
        let on = floor.filter(|f| y - f < UNDER * size).unwrap_or(y - FEET * size);
        // It has a sound of its own, and is heard once: not what else is
        // heard of who comes back.
        use crate::sounds::{Play, SoundRequest, ARRIVAL_RADIUS, ARRIVAL_SOUND, SPAWN_SOUND};
        let sounds = &mut self.gameplay.state.sounds;
        sounds.retain(|s| {
            let SoundRequest::Play(p) = s else {
                return true;
            };
            let here = |[a, _, b]: [f64; 3]| (a - x).abs() < 1.0 && (b - z).abs() < 1.0;
            !([SPAWN_SOUND, ARRIVAL_SOUND].contains(&&*p.file) && p.position.is_some_and(here))
        });
        let sound = Play::new(ARRIVAL_SOUND, 1.0).at(at, Some(ARRIVAL_RADIUS));
        sounds.push(SoundRequest::Play(sound));
        self.gunfire.arrive(who, [x, on, z], tint, size, self.clock);
    }

    /// The console's `gib`: the dead player `id` (as the console names them)
    /// is blown to pieces. False: nobody dead.
    pub fn gib_player(&mut self, world: &mut World, id: u32) -> bool {
        let Some(p) = self.player_named(id) else {
            return false;
        };
        if p.vitals.health > 0.0 || p.vitals.gibbed {
            return false;
        }
        p.vitals.gibbed = true;
        let at = p.pos();
        self.gib_at(world, at);
        true
    }

    /// The same of a dead monster, which is not seen until it is alive again.
    pub fn gib_monster(&mut self, world: &mut World, h: Handle) -> bool {
        let is = |p: &fio_json::Map, key: &str| p.get(key).is_some_and(Value::truthy);
        let Some(row) = world.things.row(h) else {
            return false;
        };
        let props = &world.things.props[row];
        if !is(props, "dead") || is(props, "gibbed") {
            return false;
        }
        let at = world.things.pos[row].to_array();
        if self.gunfire.gore_level > 0 {
            let now = self.clock;
            self.explosions
                .hide_remains(&mut blast_cx!(self, world, now), h);
        }
        self.gib_at(world, at);
        true
    }

    /// (With no gore wanted there is only the shake.)
    fn gib_at(&mut self, world: &mut World, at: [f64; 3]) {
        let now = self.clock;
        self.explosions.shake_for_explosion(
            &blast_cx!(self, world, now),
            at,
            crate::explosions::GIB_SHAKE_RADIUS,
            1.0,
        );
        if self.gunfire.gore_level == 0 {
            return;
        }
        self.gunfire
            .bleed_gibbed(&mut combat_cx!(self, world, now), at);
        self.explosions
            .gib(&mut blast_cx!(self, world, now), at);
        let sound = crate::sounds::Play::new("gib.mp3", 1.0).at(at, Some(1200.0));
        self.gameplay
            .state
            .sounds
            .push(crate::sounds::SoundRequest::Play(sound));
    }

    /// Whoever killed so feels it, wherever they stand.
    pub fn shake_killer(&mut self) {
        self.explosions.shake.start(0.8, 0.5, self.clock);
    }

    /// The console's `voice`: `file` goes along with `who`, over and over,
    /// until it is another or none.
    pub fn set_voice(&mut self, who: crate::hurt_numbers::Whose, file: Option<String>) {
        self.voices.retain(|v| v.0 != who);
        self.voices.extend(file.map(|f| (who, f)));
    }

    /// The console's `sound`: played once, at `at` or everywhere, by the
    /// audio that plays the Speakers.
    pub fn play_sound(&mut self, path: String, at: Option<[f64; 3]>) {
        let play = crate::sounds::Play::new(path, 1.0);
        let play = match at {
            Some(at) => play.at(at, Some(crate::sounds::SPEAKER_RADIUS)),
            None => play,
        };
        self.gameplay
            .state
            .sounds
            .push(crate::sounds::SoundRequest::Play(play));
    }

    /// The console's `take`, from player `id` (0: the first).
    pub fn take_from_player(
        &mut self,
        id: u32,
        what: &str,
        amount: Option<i64>,
    ) -> Result<(), String> {
        let slot =
            self.players
                .iter_mut()
                .enumerate()
                .find(|(n, p)| if id == 0 { *n == 0 } else { p.id == id });
        let Some((_, p)) = slot else {
            return Err("there is no such player".into());
        };
        crate::pickups::take(p, what, amount)
    }

    /// The console's `give`, to player `id` (0: the first).
    pub fn give_player(
        &mut self,
        world: &mut World,
        id: u32,
        what: &str,
        amount: i64,
    ) -> Result<(), String> {
        let before = self.players.acting();
        if !self.players.act_as_id(id) {
            self.players.act_as(before);
            return Err("there is no such player".into());
        }
        let mut cx = crate::pickups::Cx {
            parts: parts!(self, world),
            gameplay: &mut self.gameplay,
            grid: &self.grid,
            kill_height: self.kill_height,
            physics: &mut self.props,
            portals: None,
        };
        let done = crate::pickups::give(&mut cx, what, amount);
        self.players.act_as(before);
        done
    }

    /// A blow to the player at `place` in the list.
    fn strike_player(&mut self, world: &World, place: usize, damage: f64, blow: &Blow) {
        let (state, rng) = (&mut self.gameplay.state, &mut self.monsters.combat.rng);
        let lent = state.hits.lend(&mut self.game);
        crate::hits::hurt_player(world, &mut self.players, place, damage, blow, state, rng);
        if lent {
            state.hits.give_back(&mut self.game);
        }
    }

    /// The console's `hurt`, to player `id` (0: the first), by `blow`: at
    /// the next tick, as a trigger's. False when there is none, or not alive.
    pub fn hurt_player(&mut self, id: u32, damage: i64, blow: Blow) -> bool {
        let slot =
            self.players
                .iter_mut()
                .enumerate()
                .find(|(n, p)| if id == 0 { *n == 0 } else { p.id == id });
        let Some((_, p)) = slot.filter(|(_, p)| p.vitals.health > 0.0) else {
            return false;
        };
        p.pending_damage.push((damage, blow));
        true
    }

    /// The same to a monster, which turns on whoever `blow` is by as if
    /// shot by them.
    pub fn hurt_monster(&mut self, world: &mut World, h: Handle, damage: i64, blow: Blow) {
        let now = self.clock;
        let Some(row) = world.things.row(h) else {
            return;
        };
        let at = blow.from.unwrap_or(world.things.pos[row].to_array());
        let attacker = match crate::explosions::blame_of(world, blow.by) {
            Some(crate::explosions::Blame::Monster(m)) if m != h => Some(m),
            _ => None,
        };
        judged!(self, {
            self.monsters.with_ai(
                parts!(self, world),
                &mut self.gameplay,
                &self.grid,
                now,
                |ai, cx| {
                    ai.apply_monster_damage(cx, h, damage, attacker, Some(at), blow);
                },
            )
        });
        self.run_requests(world, now);
    }

    /// The same to an explosive Prop.
    pub fn hurt_prop(&mut self, world: &mut World, h: Handle, damage: i64, blow: Blow) {
        let now = self.clock;
        judged!(self, {
            let hits = &mut self.gameplay.state.hits;
            self.explosions
                .strike(world, &self.players, hits, h, damage as f64, &blow, now);
            self.explosions
                .light_fires(&mut blast_cx!(self, world, now));
        });
        self.run_requests(world, now);
    }

    /// A game's own code walks a monster for this tick: toward `(x, z)` (of
    /// any length) at `speed` units a second, by the monster's own body and
    /// facing the way it goes. Its AI, if that is on, stands back while it is
    /// walked; one that is off (`disabled`) can be walked too. No way or no
    /// speed: it stands, or falls. False for anything but a living monster.
    pub fn walk_thing(&mut self, world: &mut World, h: Handle, x: f64, z: f64, speed: f64) -> bool {
        let (now, tick) = (self.clock, self.ticks);
        self.monsters.walk(
            parts!(self, world),
            &mut self.gameplay,
            now,
            tick,
            h,
            [x, z],
            speed,
            TICK_DT,
        )
    }

    /// `io_manager.fire_output(thing, output)` from outside a tick (the
    /// console's `monster_kill`).
    pub fn fire_thing_output(&mut self, world: &mut World, source: Handle, output: &str) {
        self.gameplay
            .fire_thing_output(parts!(self, world), source, output);
        let now = self.clock;
        self.run_requests(world, now);
    }

    /// `FioTestSession.step`'s tail: after the logic tick and its frame
    /// projection, the monster AI runs every other tick with two ticks'
    /// worth of time. Call it after [`PlaySession::publish`].
    pub fn step_monster_ai(&mut self, world: &mut World) {
        tally::stage("monster ai");
        fio_prof::scope!("monster ai");
        if self.ticks == 0 || (self.ticks - 1) % 2 != 0 {
            return;
        }
        let now = self.clock;
        let was_dead: [bool; MAX_PLAYERS] =
            std::array::from_fn(|i| self.players.get(i).is_none_or(|p| p.dead()));
        let goes_on = self.game.as_ref().is_some_and(|g| g.running());
        self.monsters.goes_on = goes_on;
        // `MonsterAI.update`: the monsters that stood in the player's way
        // at a portal's exit are knocked out of it (a dead player's AI
        // does not run but for a game's code, and they wait).
        if (goes_on || !self.players.all_dead()) && !self.portals.monster_exit_pushes.is_empty() {
            for (monster, [vx, _vy, vz], _portal) in self.portals.drain_monster_exit_pushes() {
                let speed = fio_physics::num::py_hypot(vx, vz);
                if speed > 0.0 {
                    self.monsters.ai.knock_back(monster, vx, vz, speed);
                }
            }
        }
        // (What a trigger does changes seldom: twice a second is enough.)
        if !self.harm_known || (self.ticks - 1) % 30 == 0 {
            self.harm_known = true;
            self.look_for_pits(world);
            let mut harmful = std::mem::take(&mut self.monsters.ai.harmful);
            self.harmful(world, &mut harmful);
            self.monsters.ai.harmful = harmful;
        }
        self.nav_before_monsters();
        let parts = crate::io_host::Parts {
            world,
            index: &mut self.index,
            writes: &mut self.write_log,
            players: &mut self.players,
            solver: &self.solver,
            cutscene: &mut self.cutscene,
            root: &self.root,
            grid: &self.grid,
        };
        judged!(
            self,
            self.monsters.step(
                parts,
                &mut self.gameplay,
                &self.grid,
                2.0 * TICK_DT,
                now,
                Some(&mut self.explosions),
                Some(&mut self.pickups),
            )
        );
        self.nav_after_monsters(world);
        self.keep_players_in_world();
        for (monster, portal_from, portal_to) in self.monsters.portal_transits.drain(..) {
            self.motion.cut(ObjectRef::Thing(monster));
            self.plugin_events
                .emit(crate::plugin_events::PluginEvent::PortalMonsterTransit {
                    monster,
                    portal_from,
                    portal_to,
                });
        }
        // `MonsterAI.update`'s death check: the start this session began
        // at reports the death (`fire_output(start, 'OnPlayerDeath')`).
        for place in 0..self.players.len() {
            if was_dead[place] || !self.players[place].dead() {
                continue;
            }
            if let Some(start) = world.things.row(self.start.thing).map(|_| self.start.thing) {
                self.players.act_as(place);
                let who = std::mem::take(&mut self.players.killed_by);
                let who = Some(who.as_str()).filter(|w| !w.is_empty());
                self.gameplay.fire_thing_output_value(
                    parts!(self, world),
                    start,
                    "OnPlayerDeath",
                    who,
                );
                self.players.act_as(0);
            }
        }
        // The fires barrels the monsters' shots set burning catch, and any
        // explosions input their outputs delivered.
        judged!(
            self,
            self.explosions
                .light_fires(&mut blast_cx!(self, world, now))
        );
        self.run_requests(world, now);
        self.hear_outputs();
        let mut motion = std::mem::take(&mut self.motion);
        motion.after_monsters(self, world);
        self.motion = motion;
    }

    /// Project the world into `frame` as the logic thread does after its
    /// ticks (`LogicRender.prepare_render_state` + publication). Also valid
    /// outside Play (`session` is `None`: the editor's frame).
    ///
    /// Publishers are added here as they are ported.
    pub fn publish(world: &World, session: Option<&PlaySession>, frame: &mut Frame) {
        // The movers' and Soma's brushes' transforms (`runtime_of`).
        let play = session.map(|s| s.brush_runtime());
        crate::brush_table::publish(
            world,
            session.map(|s| &s.solver as _),
            match &play {
                Some(rt) => rt as &dyn fio_physics::MoverRuntime,
                None => &Still,
            },
            &mut frame.brushes,
        );
        frame.entities.begin_frame(world, session);
    }

    /// `LogicPlayer.player_health`.
    pub fn player_health(&self) -> f64 {
        self.players.vitals.health
    }

    /// One fixed tick with an explicit held-key state.
    pub fn tick(&mut self, world: &mut World, held: Held) {
        self.players.input.hold(held.to_keys().into());
        self.tick_on(world);
    }

    /// One tick on what the players' inputs hold ([`Self::set_input`]).
    pub fn tick_on(&mut self, world: &mut World) {
        self.run_tick(world);
        self.step_monster_ai(world);
    }

    /// Advance by `elapsed` real seconds at a fixed 60 Hz; returns the
    /// number of ticks run. Frame rate never changes the trajectory: the
    /// same total time gives the same ticks. One-shot inputs are consumed by
    /// the first tick that runs, never replayed by catch-up ticks.
    pub fn advance(&mut self, world: &mut World, elapsed: f64, held: Held) -> u32 {
        self.players.input.hold(held.to_keys().into());
        self.run(world, elapsed)
    }

    /// [`Self::advance`] on what the players' inputs hold
    /// ([`Self::set_input`]).
    pub fn run(&mut self, world: &mut World, elapsed: f64) -> u32 {
        self.begin_frame(elapsed);
        self.ticks_due(world, false)
    }

    /// [`Self::advance`] for who runs the console's commands: it breaks off
    /// after a tick that asked for some (or for another level), if there are
    /// more ticks to do. Then [`Self::unfinished`] is so: run them, and
    /// [`Self::go_on`]. So they come before the next tick however many ticks
    /// a frame holds.
    pub fn advance_to_commands(&mut self, world: &mut World, elapsed: f64, held: Held) -> u32 {
        self.players.input.hold(held.to_keys().into());
        self.begin_frame(elapsed);
        self.go_on(world)
    }

    /// The ticks a frame has left after [`Self::advance_to_commands`] broke
    /// off; it may again. Returns how many ran.
    pub fn go_on(&mut self, world: &mut World) -> u32 {
        self.ticks_due(world, true)
    }

    /// Whether the frame has ticks left.
    pub fn unfinished(&self) -> bool {
        self.accumulator >= TICK_DT
    }

    /// Do without the ticks the frame has left: the world stands still now.
    pub fn leave_rest(&mut self) {
        self.accumulator %= TICK_DT;
    }

    fn begin_frame(&mut self, mut elapsed: f64) {
        if let Some(t) = self.together.as_mut() {
            elapsed = t.goes(elapsed);
        }
        self.accumulator += elapsed.max(0.0) * self.world_speed;
        self.frame_ticks = 0;
    }

    fn ticks_due(&mut self, world: &mut World, to_commands: bool) -> u32 {
        let before = self.frame_ticks;
        while self.accumulator >= TICK_DT {
            if self.frame_ticks == MAX_TICKS_PER_FRAME {
                self.accumulator = 0.0;
                break;
            }
            if !self.take_frame(world) {
                if let Some(t) = self.together.as_mut() {
                    t.stands();
                }
                // (The whole of a tick is shown, and the next not begun.)
                self.accumulator = TICK_DT * (1.0 - 1e-9);
                break;
            }
            self.accumulator -= TICK_DT;
            self.run_tick(world);
            self.step_monster_ai(world);
            self.frame_ticks += 1;
            let asked = &self.gameplay.state;
            if to_commands && (!asked.console_commands.is_empty() || asked.level_change.is_some()) {
                break;
            }
        }
        if let Some(t) = self.together.as_mut() {
            t.rests();
            self.players.act_as(self.seat());
        }
        self.frame_ticks - before
    }

    /// `add_session_thing`: a new thing of `class` in the running world, for
    /// this session (Stop takes it out). `Err`: why there is none.
    pub fn spawn_thing(
        &mut self,
        world: &mut World,
        class: &str,
        pos: [f64; 3],
        mut props: fio_json::Map,
    ) -> Result<Handle, String> {
        if !self.gameplay.state.room_for_another() {
            return Err(crate::io_host::NO_ROOM.into());
        }
        // (It is given a UUID of its own.)
        props.remove("id");
        match self.spawn_factory().build(class, pos, props)? {
            Some(rec) => Ok(self.add_map_record(world, &rec)),
            None => Err(format!("unknown type '{class}'")),
        }
    }

    /// The UUIDs of what is made from now on come from `key`.
    pub(crate) fn ids_from(&mut self, key: [u8; 16]) {
        self.spawn_factory().ids_from(key);
        self.explosions.ids_from(&self.root, key);
    }

    fn spawn_factory(&mut self) -> &mut crate::io_world_inputs::SpawnFactory {
        let root = &self.root;
        let made = &mut self.gameplay.state.spawn_factory;
        made.get_or_insert_with(|| Box::new(crate::io_world_inputs::SpawnFactory::new(root)))
    }

    /// A thing the console adds to the map (`spawn`).
    fn add_map_record(&mut self, world: &mut World, rec: &fio_json::Map) -> Handle {
        let h = self.add_session_body(world, rec);
        self.map_edits.made.push(h);
        h
    }

    /// A thing for this session alone (Python's `add_session_thing`), with a
    /// body if it is a physics model.
    pub(crate) fn add_session_body(&mut self, world: &mut World, rec: &fio_json::Map) -> Handle {
        let h = self.add_session_record(world, rec);
        self.embodies(world, h);
        h
    }

    /// `h` has a body from now on, if it is a physics model.
    pub(crate) fn embodies(&mut self, world: &mut World, h: Handle) {
        if !world.physics_off {
            let mut parts = parts!(self, world);
            crate::explosions::BlastPush::sync_bodies(
                &mut self.props,
                &mut parts,
                &self.grid,
                &[h],
                &[],
                &[],
            );
        }
    }

    /// Take away things added for this session ([`PlaySession::clone_thing`]),
    /// as a tick does with a blast's debris: they go from the World, the
    /// index and the bodies, and whoever lists them hears of it in the next tick.
    pub fn remove_session_things(&mut self, world: &mut World, gone: &[Handle]) {
        let own = &mut self.gameplay.state.session_things;
        let gone: Vec<Handle> = gone.iter().copied().filter(|h| own.contains(h)).collect();
        own.retain(|h| !gone.contains(h));
        for &h in &gone {
            self.props.remove_thing(h);
        }
        self.index.remove_things(world, &self.write_log, &gone);
        self.gameplay.state.things_touched = true;
    }

    fn add_session_record(&mut self, world: &mut World, rec: &fio_json::Map) -> Handle {
        self.write_log.flush(world);
        let h = world.add_thing_record(rec);
        self.gameplay.state.session_things.push(h);
        self.gameplay.state.things_touched = true;
        self.index.added(world, h);
        h
    }

    /// The console's `pick` `clone`: a copy of `h` as it is now, `offset`
    /// along x, with its own name and id, for this session. Its name and id.
    pub fn clone_thing(
        &mut self,
        world: &mut World,
        h: Handle,
        offset: f64,
    ) -> Option<(String, String)> {
        self.write_log.flush(world);
        let row = world.things.row(h)?;
        let mut pos = world.things.pos[row];
        pos.x += offset;
        let props = world.things.props[row].clone();
        self.copy_thing(world, row, pos, props)
    }

    /// The console's `clone`: another `h` as `h` began this Play, and shown,
    /// at `at`. Its name and id.
    pub fn clone_as_began(
        &mut self,
        world: &mut World,
        h: Handle,
        at: [f64; 3],
    ) -> Option<(String, String)> {
        self.write_log.flush(world);
        let row = world.things.row(h)?;
        let mut props = self.write_log.authored(world, ObjectRef::Thing(h))?;
        props.remove("hidden");
        self.copy_thing(world, row, fio_math::DVec3::from_array(at), props)
    }

    fn copy_thing(
        &mut self,
        world: &mut World,
        row: usize,
        pos: fio_math::DVec3,
        mut props: fio_json::Map,
    ) -> Option<(String, String)> {
        if !self.gameplay.state.room_for_another() {
            return None;
        }
        let health = {
            let state = &mut self.gameplay.state;
            state
                .monster_spawn_health
                .get(&*world.things.ids[row])
                .copied()
        };
        let id = self.spawn_factory().new_id();
        props.insert("id", Value::Str(id.clone()));
        let base = props
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut name = String::new();
        if !base.is_empty() {
            let things = (0..world.things.len()).map(|r| world.things.props[r].get("name"));
            let brushes = world.brushes.records.iter().map(|r| r.get("name"));
            let taken: std::collections::HashSet<&str> = things
                .chain(brushes)
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let mut tries = std::iter::once(format!("{base} (copy)"))
                .chain((2..).map(|n| format!("{base} (copy {n})")));
            name = tries.find(|n| !taken.contains(n.as_str()))?;
            props.insert("name", Value::Str(name.clone()));
        }
        let rec = world.thing_record_with(row, pos, props);
        self.add_session_body(world, &rec);
        // What its Respawn gives it back is what the original's does.
        if let Some(health) = health {
            self.gameplay
                .state
                .monster_spawn_health
                .insert(id.clone(), health);
        }
        Some((name, id))
    }

    /// The console's `pick` `save` (`save_play_placement`): where `h` stands
    /// now is its authored place, which Stop leaves it in. Where that is.
    pub fn save_placement(&mut self, world: &mut World, h: Handle) -> Option<fio_math::DVec3> {
        self.write_log.flush(world);
        self.write_log.keep_placement(h);
        world.things.row(h).map(|r| world.things.pos[r])
    }

    /// The console's `pick` `freeze` (`prop_runtime.freeze`): hold a physics
    /// Prop's body where it is until Play stops or it is let go; a held one
    /// is put down first. False when it has no body.
    pub fn freeze_prop(&mut self, world: &mut World, h: Handle) -> bool {
        if self.props.row_of(h).is_none() {
            return false;
        }
        for place in 0..self.players.len() {
            if self.players[place].hands.held == Some(ObjectRef::Thing(h)) {
                self.players.act_as(place);
                self.let_go(world);
                self.players.act_as(0);
            }
        }
        let (props, log) = (&mut self.props, &mut self.write_log);
        self.pickups.frozen.freeze(props, &mut None, world, log, h)
    }

    /// `prop_runtime.unfreeze`: a frozen Prop let go. False when it was not
    /// frozen.
    pub fn unfreeze_prop(&mut self, world: &mut World, h: Handle) -> bool {
        let (props, log) = (&mut self.props, &mut self.write_log);
        self.pickups.frozen.unfreeze(props, world, log, h)
    }

    /// The eye exactly at the latest tick.
    pub fn eye_now(&self) -> Eye {
        eye_of(&self.players.body)
    }

    /// The unspent part of a tick, 0 to 1.
    pub(crate) fn tick_part(&self) -> f64 {
        (self.accumulator / TICK_DT).clamp(0.0, 1.0)
    }

    /// The Lights on their way to another colour this frame: the colour each
    /// had, and how far it is from there to its own (`colour_fades`).
    pub fn colour_fades(&self) -> impl Iterator<Item = (Handle, [f32; 3], f32)> + '_ {
        let part = self.tick_part() as f32;
        self.gameplay.state.colour_fades.drawn(part)
    }

    /// Whether this frame had more ticks due than it may run: the time left
    /// over was dropped.
    pub(crate) fn ran_out(&self) -> bool {
        self.frame_ticks == MAX_TICKS_PER_FRAME
    }

    /// The render clock (`time.perf_counter()` as the renderer reads it):
    /// the session clock and the unspent part of a tick, so an Effect
    /// animates smoothly between ticks.
    pub fn render_clock(&self) -> f64 {
        self.clock + self.accumulator
    }

    /// The eye to render: position interpolated between the last two ticks
    /// by the unspent fraction of a tick, look including motion not yet
    /// consumed (the next tick applies exactly this), so looking is
    /// immediate at any frame rate while movement stays on the fixed tick.
    pub fn render_eye(&self) -> Eye {
        self.render_eye_of(self.seat())
    }

    /// [`Self::render_eye`] of the player at `place`.
    pub fn render_eye_of(&self, place: usize) -> Eye {
        let p = &self.players[place];
        let now = eye_of(&p.body);
        let t = self.tick_part();
        let ahead = self.eye_ahead(place);
        let mut pos = now.pos;
        // (Between the drawn lift's two places, on a lift.)
        let drawn = self.motion.eye_was(place);
        let (was, owed, spun) = drawn.unwrap_or((p.prev_eye_pos, [0.0; 3], 0.0));
        let was = p.passage.map_or(was, |w| w.on(was));
        for (at, owed) in pos.iter_mut().zip(owed) {
            *at -= owed;
        }
        for (at, was) in pos.iter_mut().zip(was) {
            // Not from one end of a portal, or of the map, to the other.
            if (*at - was).abs() < PUT_THERE {
                *at = was + (*at - was) * t;
            }
        }
        pos = ahead.unwrap_or(pos);
        let (look, next) = (self.turned_ahead(place), p.input.pending().turn);
        let turn = now.angle - spun * (1.0 - t);
        let (angle, pitch) = turned(turn, now.pitch, look, next, self.accumulator);
        // In a gravity frame the look turns about the frame's up.
        let basis = now.basis.map(|_| {
            let (_, f, u) = gravity_frame::view_basis_looking(&p.body, angle, pitch);
            [
                [f.x as f64, f.y as f64, f.z as f64],
                [u.x as f64, u.y as f64, u.z as f64],
            ]
        });
        let eye = Eye {
            pos,
            angle,
            pitch,
            basis,
        };
        // (Before the portals gone through in this tick, it is still seen
        // from there.)
        match p.passage.filter(|w| w.before(pos)) {
            Some(w) => eye_before(&eye, &w),
            None => eye,
        }
    }

    /// The window the Zoom pose of the player at `place` is fitted to, their
    /// look is counted in and Big World is fitted to from overhead (the app sets it as their view changes size).
    pub fn set_gui_view(&mut self, place: usize, shape: crate::gui_runtime::ViewShape) {
        if let Some(p) = self.players.get_mut(place) {
            p.gui.view = shape;
        }
    }

    /// Tab: leave the engaged Zoom screen.
    pub fn leave_gui(&mut self) {
        self.players.gui.request_leave();
    }

    /// The HUD's use prompt while a Zoom screen is aimed at.
    pub fn gui_prompt(&self) -> Option<&'static str> {
        self.players.gui.prompt()
    }

    /// Whether a Zoom screen holds the player (the app then draws through
    /// [`PlaySession::gui_camera`] and does not invert the mouse).
    pub fn gui_holds_player(&self) -> bool {
        self.players.gui.holds_player()
    }

    /// The camera while a Zoom screen holds the player, or `None`.
    pub fn gui_camera(&self) -> Option<Eye> {
        self.gui_camera_of(self.seat())
    }

    pub fn gui_camera_of(&self, place: usize) -> Option<Eye> {
        self.players[place]
            .gui
            .camera(self.view_of(place).eye, self.tick_part())
    }

    /// `published_focus()`: the focused screen's cursor, hover and press.
    pub fn gui_focus(&self) -> Option<crate::gui_runtime::Published> {
        self.players.gui.published_focus(self.clock)
    }

    /// What every GUI screen shows now, resolved against the session's
    /// stores and live state (only screens that read values, or changed,
    /// are worked out again).
    pub fn refresh_gui_views(&mut self, world: &World) -> &crate::gui_runtime::GuiViews {
        let carriers = self.gui.carriers(world).to_vec();
        let mut faces = Vec::new();
        for c in carriers {
            for f in self.gui.gui_faces(world, c) {
                faces.push((c, f));
            }
        }
        if !self.gui.on_screen.is_empty() {
            faces.retain(|(c, f)| {
                let layout = crate::gui_runtime::GuiRuntime::record(world, *c)
                    .and_then(|r| crate::gui::layout_for(r, f));
                !layout.is_some_and(crate::gui_on_screen::is_on_screen)
            });
        }
        self.refresh_gui_views_of(world, &faces)
    }

    /// [`Self::refresh_gui_views`] of `faces` alone (`(carrier, face)`): those
    /// near enough to be read.
    pub fn refresh_gui_views_of(
        &mut self,
        world: &World,
        faces: &[(fio_world::ObjectRef, String)],
    ) -> &crate::gui_runtime::GuiViews {
        let live = crate::gui_runtime::Live {
            movers: &self.gameplay.state.movers,
            portals: Some(&self.portals),
            player: Some(&self.players),
            rolls: Some(&self.gameplay.io.rolls),
        };
        let lookup = crate::gui::WorldLookup {
            world,
            stores: Some(&self.index.registry),
            names: Some(&self.index),
            live: &live,
            solver: &self.solver,
        };
        self.gui_views.refresh(world, faces, &lookup);
        &self.gui_views
    }

    /// The GUIs on the screen of the player at `place` now, the lowest
    /// first, with that player's own values (`crate::gui_on_screen`); in a
    /// cinematic none.
    pub fn screen_guis(
        &mut self,
        world: &World,
        place: usize,
    ) -> &[crate::gui_on_screen::ScreenGui] {
        self.gui.carriers(world);
        let Some(me) = self.players.get(place) else {
            return &[];
        };
        if self.gui.on_screen.is_empty() || self.cutscene.active() {
            return &[];
        }
        let focus = me
            .gui
            .pointer
            .and_then(|_| me.gui.published_focus(self.clock));
        let live = crate::gui_runtime::Live {
            movers: &self.gameplay.state.movers,
            portals: Some(&self.portals),
            player: Some(me),
            rolls: Some(&self.gameplay.io.rolls),
        };
        let lookup = crate::gui::WorldLookup {
            world,
            stores: Some(&self.index.registry),
            names: Some(&self.index),
            live: &live,
            solver: &self.solver,
        };
        let mut screens = std::mem::take(&mut self.gui.on_screen);
        screens.refresh(world, &self.players, place, &lookup);
        for g in screens.shown_mut(place) {
            let motion =
                |i: usize| Some((i as u32, self.gui.board(g.carrier, &g.face, i)?.clone()));
            g.boards = (0..g.views.len()).filter_map(motion).collect();
            g.focus = focus
                .clone()
                .filter(|p| p.carrier == g.carrier && p.face == g.face);
        }
        self.gui.on_screen = screens;
        self.gui.on_screen.shown(place)
    }

    /// Escape: hide the GUI that has the pointer of the player at `place`.
    /// Whether there is one.
    pub fn close_screen_gui(&mut self, place: usize) -> bool {
        self.players
            .get_mut(place)
            .is_some_and(|p| p.gui.request_close())
    }

    /// The system's own pointer over the view of the player at `place`, for a
    /// GUI that takes it ([`crate::gui_runtime::GuiHand::point`]).
    pub fn point_at_gui(&mut self, place: usize, at: Option<(f64, f64)>, held: bool) {
        if let Some(p) = self.players.get_mut(place) {
            p.gui.point(at, held);
        }
    }

    /// An arrow key, for the GUI that has the pointer of the player at
    /// `place`: `way` right and down.
    pub fn arrow_in_gui(&mut self, place: usize, way: (i8, i8)) {
        if let Some(p) = self
            .players
            .get_mut(place)
            .filter(|p| p.gui.pointer.is_some())
        {
            p.gui.arrow(way);
        }
    }

    /// The mouse wheel, `notches` down, for that GUI.
    pub fn scroll_in_gui(&mut self, place: usize, notches: i32) {
        let p = self.players.get_mut(place);
        if let Some(p) = p.filter(|p| p.gui.pointer.is_some()) {
            p.gui.scroll(notches);
        }
    }

    /// Whether Escape opens a GUI of the player at `place` now: the game's
    /// own menu ([`crate::gui_on_screen::ESCAPE_OPENS`]), not up yet.
    pub fn escape_opens_gui(&self, place: usize) -> bool {
        self.gui.on_screen.opens(&self.players, place)
    }

    /// Whether the game has a menu of its own, one that Escape opens, up or
    /// not.
    pub fn has_own_menu(&self) -> bool {
        self.gui.on_screen.has_opener()
    }

    /// Escape, when no GUI has the pointer: show the one it opens.
    pub fn open_screen_gui(&mut self, place: usize) {
        if let Some(p) = self.players.get_mut(place) {
            p.gui.request_open();
        }
    }

    /// A split-flap board's motion ([`crate::gui_runtime::GuiRuntime::board`]),
    /// by [`render_clock`](Self::render_clock).
    pub fn gui_board(
        &self,
        carrier: ObjectRef,
        face: &str,
        index: usize,
    ) -> Option<&crate::splitflap::BoardMotion> {
        self.gui.board(carrier, face, index)
    }

    /// Feet height (bottom of the hull).
    pub fn feet(&self) -> f64 {
        self.players.body.pos.y as f64 - self.players.body.half.y as f64
    }

    /// How deep the hull is inside any box it collides with as a box (0
    /// when clear).
    pub fn penetration(&self) -> f64 {
        let p = &self.players.body;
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
    let low = (0..grid.len() as u32)
        .map(|r| grid.row_bounds(r)[1])
        .filter(|v| v.is_finite())
        .fold(start_y, f64::min);
    low - KILL_MARGIN
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What [`PlaySession::make_aboard`] costs in a Big World with 5,000
    /// bodies not made yet, none of them over a mover: in a tick in which no
    /// mover moves, in the one in which 1 or 100 leave their places, and in
    /// a later one of their way. Middle of 201, in microseconds.
    /// `cargo test --release -p fio-sim --lib make_aboard_timed -- --ignored
    /// --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn make_aboard_timed() {
        for lifts in [1, 100] {
            let mut b = vec![r#"{"pos":[0,-8,0],"size":[256,16,256]}"#.to_string()];
            let mut t = vec![
                r#"{"type":"playerstart","pos":[0,48,0],"properties":{"primary":true}}"#
                    .to_string(),
                r#"{"type":"bigworldsettings","pos":[0,0,0],"properties":{"enabled":true,"disk_streaming":false}}"#
                    .to_string(),
            ];
            for i in 0..lifts {
                b.push(format!(
                    r#"{{"name":"lift{i}","pos":[{},0,20000],"size":[96,16,96],"is_mover":true,"speed":60,"distance":200,"direction":[0,1,0]}}"#,
                    i * 512
                ));
            }
            for i in 0..5000 {
                t.push(format!(
                    r#"{{"type":"prop_physics","pos":[{},8,{}],"properties":{{"model_path":"m.obj","mass":20,"physics_enabled":true,"no_collision":false,"collision_size":[16,16,16]}}}}"#,
                    i % 100 * 512 + 256,
                    20256 + i / 100 * 64
                ));
            }
            let doc = format!(
                r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
                b.join(","),
                t.join(",")
            );
            let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
            let mut s = PlaySession::start(&mut w).unwrap();
            s.step(&mut w, &TickInput::default());
            assert_eq!(s.unmade().1, 5000);
            let middle = |s: &mut PlaySession, w: &mut World| {
                let one = |_| {
                    let t = std::time::Instant::now();
                    s.make_aboard(w);
                    t.elapsed().as_secs_f64() * 1e6
                };
                let mut all: Vec<f64> = (0..201).map(one).collect();
                all.sort_by(f64::total_cmp);
                all[100]
            };
            let still = middle(&mut s, &mut w);
            for i in 0..lifts {
                s.fire_input(&mut w, &format!("lift{i}"), "Open", "");
            }
            s.gameplay.head(parts!(s, &mut w));
            let leaves = middle(&mut s, &mut w);
            assert_eq!(s.unmade().1, 5000, "none is over one");
            for _ in 0..10 {
                s.step(&mut w, &TickInput::default());
            }
            s.gameplay.head(parts!(s, &mut w));
            let goes = middle(&mut s, &mut w);
            println!("{lifts} movers: still {still:.2}, leaves {leaves:.2}, goes {goes:.2} us");
        }
    }

    #[test]
    fn game_angle_matches_python() {
        // radians(90 - 0) + pi = 3pi/2 (faces -x).
        assert!((game_angle(0.0) - 1.5 * PI).abs() < 1e-12);
        assert!((game_angle(90.0) - PI).abs() < 1e-12);
    }

    fn test_world() -> World {
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[],"things":[{"type":"playerstart","pos":[0,128,0],"properties":{"name":"PlayerStart","primary":true,"creation_index":0,"angle":0}},{"type":"prop","pos":[32,0,0],"properties":{"name":"Door","id":"door","door_locked":true}}]}"#,
        )
        .unwrap();
        World::from_level(&doc).unwrap()
    }

    #[test]
    fn session_owns_entity_index_and_restores_runtime_writes_on_stop() {
        let mut world = test_world();
        let authored = world.to_level();
        let mut session = PlaySession::start(&mut world).unwrap();
        assert_eq!(world.mode, Mode::Play);
        assert_eq!(session.entity_index().player_starts.len(), 1);
        assert!(session.entity_index().find_by_name("Door").is_some());

        let door = world.things.handle(1);
        let object = ObjectRef::Thing(door);
        session.write_log_mut().begin(&world, object, false);
        world
            .thing_props_mut(door)
            .unwrap()
            .insert("door_locked", Value::Bool(false));
        assert_eq!(
            world.things.props[1].get("door_locked"),
            Some(&Value::Bool(false))
        );
        // Stop must flush the outstanding in-place write before restoring it.

        session.stop(&mut world);
        assert_eq!(world.mode, Mode::Edit);
        assert_eq!(world.to_level(), authored);
    }

    #[test]
    fn with_physics_off_nothing_is_simulated() {
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[{"id":"crate","pos":[200,300,0],"size":[64,64,64],"is_physics":true}],"things":[{"type":"playerstart","pos":[0,128,0],"properties":{"name":"PlayerStart"}},{"type":"prop_physics","pos":[0,300,200],"properties":{"name":"box","id":"box","model_path":"m.obj","physics_enabled":true,"collision_size":[8,8,8]}}]}"#,
        )
        .unwrap();
        for off in [false, true] {
            let mut world = World::from_level(&doc).unwrap();
            world.physics_off = off;
            let mut session = PlaySession::start(&mut world).unwrap();
            // The prop_physics and the brush, or neither is a body (one loads
            // asleep, so nothing need move).
            assert_eq!(session.props.things.len(), if off { 0 } else { 2 });
            for _ in 0..5 {
                session.tick(&mut world, Held::default());
            }
            session.stop(&mut world);
        }
    }

    #[test]
    fn a_world_cannot_enter_two_play_sessions() {
        let mut world = test_world();
        let session = PlaySession::start(&mut world).unwrap();
        assert!(PlaySession::start(&mut world).is_none());
        session.stop(&mut world);
        assert_eq!(world.mode, Mode::Edit);
    }

    #[test]
    fn fixed_tick_trajectory_is_independent_of_frame_partition() {
        let mut world_a = test_world();
        let mut world_b = test_world();
        let mut a = PlaySession::start(&mut world_a).unwrap();
        let mut b = PlaySession::start(&mut world_b).unwrap();
        let held = Held {
            forward: true,
            left: true,
            ..Default::default()
        };

        for _ in 0..180 {
            a.advance(&mut world_a, TICK_DT * 2.0, held);
        }
        for _ in 0..360 {
            b.advance(&mut world_b, TICK_DT, held);
        }

        assert_eq!(a.ticks, 360);
        assert_eq!(b.ticks, 360);
        assert_eq!(a.players.body.pos, b.players.body.pos);
        assert_eq!(a.players.body.velocity, b.players.body.velocity);
        assert_eq!(a.players.body.angle, b.players.body.angle);
        assert_eq!(a.players.body.pitch, b.players.body.pitch);
        a.stop(&mut world_a);
        b.stop(&mut world_b);
    }

    #[test]
    fn catch_up_is_bounded_and_drops_excess_backlog() {
        let mut world = test_world();
        let mut session = PlaySession::start(&mut world).unwrap();
        assert_eq!(
            session.advance(
                &mut world,
                TICK_DT * (MAX_TICKS_PER_FRAME as f64 + 2.0),
                Held::default()
            ),
            MAX_TICKS_PER_FRAME
        );
        assert_eq!(session.ticks, MAX_TICKS_PER_FRAME as u64);
        assert_eq!(session.advance(&mut world, TICK_DT, Held::default()), 1);
        assert_eq!(session.ticks, MAX_TICKS_PER_FRAME as u64 + 1);
        session.stop(&mut world);
    }

    #[test]
    fn mouse_motion_and_action_edges_are_consumed_once() {
        let mut world = test_world();
        let mut session = PlaySession::start(&mut world).unwrap();
        let angle = session.players.body.angle;
        let pitch = session.players.body.pitch;
        session.add_mouse(10.0, -5.0);
        session.queue_use_key();
        session.queue_shot();
        session.queue_weapon_slot(2);
        session.tick(&mut world, Held::default());
        assert!((session.players.body.angle - (angle - 0.02)).abs() < 1e-12);
        assert!((session.players.body.pitch - (pitch + 0.01)).abs() < 1e-12);
        let did = &session.players.last;
        assert!(did.does(Action::Use) && did.does(Action::Fire));
        assert_eq!(did.slots, [2]);

        session.tick(&mut world, Held::default());
        assert!((session.players.body.angle - (angle - 0.02)).abs() < 1e-12);
        assert!((session.players.body.pitch - (pitch + 0.01)).abs() < 1e-12);
        assert_eq!(session.players.last, Default::default());
        session.stop(&mut world);
    }

    /// F6: the player stands on a drum, falls through it once models are
    /// not solid, and stands on one again after a second press.
    #[test]
    fn model_collision_is_switched_off_and_on() {
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[{"id":"f","pos":[0,-8,0],"size":[512,16,512],"type":"brush"}],"things":[{"type":"playerstart","pos":[0,300,0],"properties":{"name":"PlayerStart","primary":true,"angle":0}},{"type":"prop","pos":[0,60,0],"properties":{"id":"drum","name":"Drum","model_path":"assets/models/Oil_Drum.obj","scale":2.0}}]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&doc).unwrap();
        let mut s = PlaySession::start(&mut world).unwrap();
        let solid = (s.grid.scenery().len(), s.meshes.proxies.len());
        assert!(solid.0 + solid.1 > 0, "the drum is solid");
        let settle = |s: &mut PlaySession, world: &mut World| {
            for _ in 0..240 {
                s.tick(world, Held::default());
            }
            s.players.body.pos.y
        };
        let on_drum = settle(&mut s, &mut world);
        assert!(!s.toggle_model_collision(&mut world));
        assert_eq!((s.grid.scenery().len(), s.meshes.proxies.len()), (0, 0));
        let on_floor = settle(&mut s, &mut world);
        assert!(on_floor < on_drum - 20.0, "{on_drum} -> {on_floor}");
        assert!(s.toggle_model_collision(&mut world));
        assert_eq!((s.grid.scenery().len(), s.meshes.proxies.len()), solid);
        s.players.body.pos.y = 300.0;
        let again = settle(&mut s, &mut world);
        assert!((again - on_drum).abs() < 0.5, "{on_drum} / {again}");
        s.stop(&mut world);
    }

    #[test]
    fn eye_dir_is_view_matrix_dir() {
        let e = Eye {
            pos: [0.0; 3],
            angle: 0.0,
            pitch: 0.0,
            basis: None,
        };
        let d = e.dir();
        assert!((d[2] - 1.0).abs() < 1e-12 && d[0].abs() < 1e-12);
    }
}
