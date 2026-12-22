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

use fio_math::det;
use std::collections::VecDeque;
use std::f64::consts::PI;

use crate::index::EntityIndex;
use crate::input::{InputState, Keys, TickInput};
use crate::publish::Frame;
use crate::writes::{StopPolicy, WriteLog};
use fio_geometry::GeoCache;
use fio_json::Value;
use fio_physics::gravity_frame;
use fio_physics::gravity_volumes::AFFECTS_PLAYER;
use fio_physics::rules::SV_GRAVITY;
use fio_physics::{GravityState, MoveInput, Player, Scene, SpatialGrid, Still};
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
    })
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
        ] {
            if held {
                keys = keys | key;
            }
        }
        keys
    }

    fn from_keys(keys: Keys) -> Self {
        Held {
            forward: keys.contains(Keys::W),
            back: keys.contains(Keys::S),
            left: keys.contains(Keys::A),
            right: keys.contains(Keys::D),
            jump: keys.contains(Keys::SPACE),
            crouch: keys.contains(Keys::C),
            sprint: keys.contains(Keys::SHIFT),
        }
    }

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
    pub player: Player,
    pub grid: SpatialGrid,
    pub(crate) solver: GeoCache,
    movers: Vec<Handle>,
    doors: Vec<Handle>,
    pub start: Start,
    pub kill_height: f64,
    /// Session-local entity references, I/O connections and LogicState data.
    pub(crate) index: EntityIndex,
    pub(crate) accumulator: f64,
    pub ticks: u64,
    /// `time.perf_counter()` as the gameplay reads it: see [`CLOCK_START`].
    pub clock: f64,
    input: InputState,
    /// One-shot inputs consumed by a tick and awaiting the gameplay systems.
    pending_actions: VecDeque<TickInput>,
    pub(crate) write_log: WriteLog,
    /// Eye before and after the latest tick, for render interpolation.
    pub(crate) prev_eye_pos: [f64; 3],
    /// Movers, doors, Entity I/O, interaction and triggers (`gameplay.rs`).
    pub gameplay: crate::gameplay::Gameplay,
    /// The use key as the latest tick consumed it.
    pub(crate) last_use_key: bool,
    /// The fire button and the weapon slot keys as the latest tick consumed
    /// them.
    pub(crate) last_shot: bool,
    pub(crate) last_slots: Vec<u8>,
    /// Monster AI and the player's health (`crate::monsters`).
    pub monsters: crate::monsters::Monsters,
    /// Collectible and carried Props (`crate::pickups`).
    pub pickups: crate::pickups::Pickups,
    /// The player's weapons (`crate::combat`).
    pub arms: crate::combat::Arms,
    /// The cinematic camera (`logic.cutscene_runtime`): while one plays,
    /// the tick returns before the player and gameplay.
    pub cutscene: crate::cutscene::CutsceneRuntime,
    /// First Person, Third Person or Overhead (`logic.camera`).
    pub play_camera: crate::play_camera::PlayCamera,
    /// The physics world and its things (`session_runtime.physics_world`).
    pub props: crate::props::PropPhysics,
    /// Where bodies and monsters meet after each Soma step
    /// (`monster_ai.physics`, `crate::monster_physics`).
    pub meet: crate::monster_physics::MonsterPhysics,
    /// Scratch: the monsters the meeting pass is given.
    meet_monsters: Vec<fio_world::Handle>,
    /// Scratch: the bodies that crossed a cell on the last step, and the
    /// physics Props among them.
    crossed_bodies: Vec<ObjectRef>,
    crossed: Vec<fio_world::Handle>,
    /// Scratch: the bodies the player's collision meets this tick.
    body_colliders: Vec<fio_physics::Collider>,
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
    /// What this session took out of the map or wired anew
    /// ([`crate::map_edits`]).
    pub(crate) map_edits: crate::map_edits::MapEdits,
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
    /// Explosive Props, Effect explosions and blasts
    /// (`logic.explosion_runtime`, with the Effects' rows, the shake, the
    /// sounds and the scorch marks).
    pub explosions: crate::explosions::Explosions,
    /// `LogicPlayer._player_was_in_water` / `_waterwalk_timer`.
    pub(crate) was_in_water: bool,
    pub(crate) waterwalk_timer: f64,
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
            player: &mut $s.player,
            solver: &$s.solver,
            cutscene: &mut $s.cutscene,
            root: &$s.root,
            gameplay: &mut $s.gameplay,
            portals: &$s.portals,
            meshes: &$s.meshes,
            grid: &$s.grid,
            scenery: &$s.scenery,
            physics: &$s.props,
            combat: &$s.monsters.combat,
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
            now: $now,
        }
    };
}

/// The session's fields the gameplay systems borrow for one phase.
macro_rules! parts {
    ($s:expr, $world:expr) => {
        crate::io_host::Parts {
            world: &mut *$world,
            index: &mut $s.index,
            writes: &mut $s.write_log,
            player: &mut $s.player,
            solver: &$s.solver,
            cutscene: &mut $s.cutscene,
            root: &$s.root,
        }
    };
}

impl PlaySession {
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
        // A World may have at most one active session. This also prevents a
        // second session from replacing the first session's runtime state.
        if world.mode != Mode::Edit {
            return None;
        }
        let start = pick_start_named(world, at)?;
        fio_prof::scope!("play start");
        let stage = fio_prof::Scope::new("groups attach");
        let solver = GeoCache::new();
        // `_init_movers` -> `groups.attach()`: grouped brushes that do not
        // move are entered as movers before anything reads the brushes
        // (the physics brushes, the grid, the mover rows).
        let mut write_log = WriteLog::default();
        let groups = crate::groups::Groups::attach(world, &mut write_log, &solver);
        write_log.flush(world);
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
        let movers = (0..store.len())
            .filter(|&r| flag(r, "is_mover"))
            .map(|r| store.handle(r))
            .collect();
        let doors = (0..store.len())
            .filter(|&r| flag(r, "is_door"))
            .map(|r| store.handle(r))
            .collect();
        let kill_height = kill_height(&grid, start.pos[1]);
        let mut player = spawn(&start);
        player.kill_height = kill_height;
        drop(stage);
        let stage = fio_prof::Scope::new("entity index");
        let mut index = EntityIndex::default();
        index.rebuild(world);
        index.init_logic_states(world, false);
        index.reset_connections();
        drop(stage);
        let stage = fio_prof::Scope::new("gameplay start");
        let mut gameplay = crate::gameplay::Gameplay::start(world, &index, &solver);
        gameplay.state.groups = groups;
        // `_init_parented_lights()`, `_init_parented_decals()`,
        // `light_path_runtime.start()`.
        gameplay.state.parenting =
            crate::parenting::Parenting::start(world, &gameplay.state.movers, &solver);
        gameplay.state.light_paths = crate::light_paths::LightPaths::start(world, &index);
        let mut assets = crate::assets::Assets::new(root).holding();
        gameplay.state.rotations = crate::model_rotate::Rotations::start(world, &mut assets);
        // `logic_session`: after the movers, parented lights and light
        // paths, the sky cycle reads the lights' authored values and shows
        // its first moment (`sky_cycle_runtime.start()`).
        let texture_lights = crate::texture_light::TextureLights::start(world, root);
        let mut sky_cycle = crate::sky_cycle::SkyCycleRuntime::default();
        sky_cycle.tinting = texture_lights.things().collect();
        sky_cycle.start(world, &mut write_log, Some(start.row));
        // `logic_session`: collection is reset, the weapons, then the monsters.
        let pickups = crate::pickups::Pickups::start(world, &mut write_log);
        let arms = crate::combat::Arms::start(world, start.row);
        let monsters = crate::monsters::Monsters::start(world, &mut write_log);
        let mut s = PlaySession {
            player,
            grid,
            solver,
            movers,
            doors,
            start,
            kill_height,
            index,
            accumulator: 0.0,
            ticks: 0,
            clock: CLOCK_START,
            input: InputState::default(),
            pending_actions: VecDeque::new(),
            write_log,
            prev_eye_pos: [0.0; 3],
            gameplay,
            last_use_key: false,
            last_shot: false,
            last_slots: Vec::new(),
            monsters,
            pickups,
            arms,
            cutscene: Default::default(),
            play_camera: Default::default(),
            props: Default::default(),
            meet: Default::default(),
            meet_monsters: Vec::new(),
            crossed_bodies: Vec::new(),
            crossed: Vec::new(),
            body_colliders: Vec::new(),
            plugin_events: Default::default(),
            soma_events: Vec::new(),
            body_transits: Vec::new(),
            body_rows: Vec::new(),
            portal_events: Vec::new(),
            portal_rows: Vec::new(),
            root: root.to_path_buf(),
            texture_lights,
            meshes: fio_physics::MeshWorld::default(),
            scenery: Vec::new(),
            models_off: None,
            map_edits: Default::default(),
            portals: crate::portals::Portals::default(),
            streaming: None,
            disk_notice: None,
            terrain: crate::terrain::TerrainSet::shared(world),
            sky_cycle,
            gui: crate::gui_runtime::GuiRuntime::new(root),
            gui_views: Default::default(),
            explosions: Default::default(),
            was_in_water: false,
            waterwalk_timer: 0.0,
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
        s.prev_eye_pos = s.eye_now().pos;
        // `logic_session`: the physics world is built (bodies settled onto
        // their floors), then the spawn outputs fire (a start cutscene),
        // then `prepare_first_tick`.
        drop(stage);
        let stage = fio_prof::Scope::new("scenery");
        // Every model the scenery and the bodies will read, read now on
        // every core into the process's model cache -- none at all when the
        // editor read them ahead (`model_cache::warm`) or an earlier
        // session did.
        crate::model_cache::prefetch(&mut assets, &crate::model_cache::Want::of_world(world));
        // `build_model_collision_brushes()`: the solid scenery models, in
        // the grid (their boxes) and the mesh proxies (their triangles)
        // after the brushes and curves, before the bodies settle on them.
        let mut bounds = crate::obj_bounds::ModelBounds::default();
        let mut models = crate::model_collision::ModelCollision::default();
        let scenery = crate::model_collision::scenery(
            world,
            &mut assets,
            &mut bounds,
            &mut models,
            &s.solver,
            s.grid.cell_size,
        );
        let mut scenery = scenery;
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
        s.player.kill_height = s.kill_height;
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
        );
        // What this start did not place (a Prop moved since, a model
        // changed) is dropped from the kept placed meshes.
        crate::placed_cache::sweep();
        drop(stage);
        let stage = fio_prof::Scope::new("spawn");
        {
            let start = world.things.handle(s.start.row);
            let parts = crate::io_host::Parts {
                world,
                index: &mut s.index,
                writes: &mut s.write_log,
                player: &mut s.player,
                solver: &s.solver,
                cutscene: &mut s.cutscene,
                root: &s.root,
            };
            s.gameplay.spawn(parts, Some(start));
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
        let at = s.player.pos;
        let at = [at.x as f64, at.y as f64, at.z as f64];
        s.streaming = crate::streaming::Streaming::start(world, &mut s.write_log, &s.solver, at);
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
        let at = self.player.pos;
        let at = [at.x as f64, at.y as f64, at.z as f64];
        let Some(streaming) = self.streaming.as_mut().filter(|s| !s.config.keep_in_memory) else {
            return false;
        };
        match crate::streaming::paging::Paging::new(
            world,
            &streaming.cells,
            &self.root,
            options,
            at,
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
    fn stays(&mut self, world: &mut World, name: &str) {
        let found = self
            .index
            .find_by_id(name)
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
        self.monsters.paged(paging.take_monsters());
    }

    /// The player lets go of a Zoom screen at once.
    pub(crate) fn leave_screen(&mut self, world: &mut World) {
        let mut cx = gui_cx!(self, world);
        self.gui.drop_zoom(&mut cx);
    }

    /// `explosion_runtime.restore(saved)`.
    pub(crate) fn restore_explosions(&mut self, world: &mut World, saved: &fio_json::Value) {
        let now = self.clock;
        self.explosions
            .restore(&mut blast_cx!(self, world, now), saved);
    }

    /// `toggle_model_collision()` (F6 in Play): the scenery models are
    /// solid, or not; bodies stay bodies either way. Returns whether they
    /// are now. What was built at Play start is set aside and put back
    /// (Python builds it all again).
    pub fn toggle_model_collision(&mut self, world: &mut World) -> bool {
        let carried = &mut self.gameplay.state.groups.models.items;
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
        self.follow_models(world);
        self.grid
            .populate(world, &self.gameplay.state.movers, &self.solver);
        // What rested on one falls.
        let field = Some(&self.gameplay.state.gravity);
        self.props.soma.wake_floating(&self.grid, field, None);
        on
    }

    /// The proxies of things taken out of the map, where F6 set them aside.
    /// `curves`: how many proxies stay in the session's meshes.
    pub(crate) fn forget_models_off(
        &mut self,
        proxies: &std::collections::HashSet<Handle>,
        curves: usize,
        gone: impl Fn(Handle) -> bool,
    ) {
        let Some(off) = self.models_off.as_mut() else { return };
        off.boxes.retain(|c| !proxies.contains(&c.handle));
        off.meshes.retain(|m| !proxies.contains(&m.source));
        let mut models = crate::groups::CarriedModels { items: std::mem::take(&mut off.carried) };
        models.forget(gone, &off.meshes, curves);
        off.carried = models.items;
    }

    /// `groups.follow_models()`: the carried or turning models' collision
    /// where they are drawn now (nothing without any).
    pub(crate) fn follow_models(&mut self, world: &World) {
        let state = &mut self.gameplay.state;
        if state.groups.models.items.is_empty() {
            return;
        }
        let rotations = &state.rotations;
        state.groups.models.follow(
            &mut state.movers,
            world,
            |t| {
                rotations
                    .items()
                    .iter()
                    .find(|r| r.handle == t)
                    .map(|r| (r.motion.angle, r.axis))
            },
            &mut self.meshes,
            &mut self.grid,
            &mut self.player,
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
        self.input.clear();
        self.pending_actions.clear();
        // Commit any in-place mutation whose caller has opened a write-log
        // transaction but has not explicitly flushed it yet.
        self.write_log.flush(world);
        self.whole_world(world);
        // `explosion_runtime.stop()`: the fires' sounds stop; the barrels'
        // records come back with the write log, the fires, fireballs and
        // debris with the session's things.
        self.explosions.stop();
        self.gameplay.stop(world);
        self.pickups.stop_tidy(world, &mut self.write_log);
        self.write_log.restore(world, policy);
        let made = self.map_edits.made_records(world);
        // `remove_session_things()`: a spawner's things go with the session.
        for h in std::mem::take(&mut self.gameplay.state.session_things) {
            world.remove_thing(h);
        }
        let keep = policy == StopPolicy::KeepPlayChanges;
        let removed = self.map_edits.undo(world, keep);
        let kept = if keep { crate::map_edits::Kept { removed, made } } else { Default::default() };
        world.mode = Mode::Edit;
        // The session's own journal cursors go with it.
        self.grid.detach(world);
        self.props.detach(world);
        (self.grid.take_prep(), kept)
    }

    /// Tidy on or off (`plugins/tidy`, `set_enabled`): on at Play start for
    /// a map that uses it.
    pub fn set_tidy(&mut self, world: &mut World, on: bool) {
        if on && !self.pickups.tidy.running() {
            self.pickups.tidy.start(world);
        } else if !on {
            self.pickups.stop_tidy(world, &mut self.write_log);
        }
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

    /// Queue device motion; all deltas are consumed together by the next tick.
    pub fn add_mouse(&mut self, dx: f64, dy: f64) {
        self.input.add_mouse_delta(dx, dy);
    }

    pub fn queue_use_key(&mut self) {
        self.input.queue_use_key();
    }

    /// The fire button as the tick takes it (`game_state.queue_shot()`):
    /// no gate. A click on the Play view goes through [`Self::click`].
    pub fn queue_shot(&mut self) {
        self.input.queue_shot();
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
        if self.monsters.combat.dead {
            return false;
        }
        let holds_body = self
            .pickups
            .held
            .is_some_and(|o| self.props.row_of_body(o).is_some());
        let queued = self.gui.focus.is_some()
            || self.gui.holds_player()
            || holds_body
            || self.arms.shot_ready(self.clock);
        if queued {
            self.input.queue_shot();
        }
        queued
    }

    pub fn queue_weapon_slot(&mut self, slot: u8) {
        self.input.queue_weapon_slot(slot);
    }

    /// One-shot inputs consumed during the most recent advances. These are
    /// retained for the next simulation systems (I/O, interaction, combat).
    pub fn drain_actions(&mut self) -> Vec<TickInput> {
        self.pending_actions.drain(..).collect()
    }

    /// `portal_runtime.update(delta)`.
    fn portals_phase(&mut self, world: &mut World) {
        if std::mem::take(&mut self.gameplay.state.portal_relink) {
            self.portals.rebuild_links(world);
        }
        let p = self.player.pos;
        if !self
            .portals
            .begin_update(world, [p.x as f64, p.y as f64, p.z as f64], TICK_DT)
        {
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
        {
            let scene = Scene {
                world,
                grid: Some(&self.grid),
                movers: &self.movers,
                doors: &self.doors,
                runtime: &self.gameplay.state.movers,
                terrain: None,
                solver: &self.solver,
                gravity: None,
                zero_g: false,
            };
            self.portals.transit_player(
                world,
                &mut self.player,
                &scene,
                Some(&self.meshes),
                &mut self.gameplay.state.gravity,
                TICK_DT,
            );
        }
        // What went with the player, then `OnTeleport` / `OnPlayerEnter`.
        self.dispatch_portal_events(world);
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
                movers: &self.movers,
                doors: &self.doors,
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
    fn dispatch_portal_events(&mut self, world: &mut World) {
        use crate::plugin_events::PluginEvent as P;
        use crate::portals::PortalEvent as E;
        let mut events = std::mem::take(&mut self.portal_events);
        events.clear();
        self.portals.take_events(&mut events);
        for e in &events {
            match e {
                E::Output { portal, output } => self.fire_thing_output(world, *portal, output),
                E::Transit { from, to } => self.plugin_events.emit(P::PortalTransit {
                    portal_from: *from,
                    portal_to: *to,
                }),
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
    fn push_monsters_from_exit(
        &mut self,
        world: &World,
        portal: Handle,
        lo: [f64; 3],
        hi: [f64; 3],
        push: [f64; 3],
    ) {
        use fio_ai::props::{py_float, truthy};
        let t = &world.things;
        for &m in self.monsters.handles() {
            let Some(r) = t.row(m) else { continue };
            let mp = &t.props[r];
            if truthy(mp, "dead") || truthy(mp, "hidden") || truthy(mp, "disabled") {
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
        let Some(held) = self.pickups.held else {
            return;
        };
        let mut transits = Vec::new();
        let keep = {
            let mut bodies = crate::body_transit::SessionBodies {
                world,
                log: &mut self.write_log,
                props: &mut self.props,
                grid: &self.grid,
                movers: &self.movers,
                doors: &self.doors,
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
            let mut cx = crate::pickups::Cx {
                parts: parts!(self, world),
                gameplay: &mut self.gameplay,
                combat: &mut self.monsters.combat,
                arms: &mut self.arms,
                grid: &self.grid,
                kill_height: self.kill_height,
                physics: &mut self.props,
                portals: None,
            };
            self.pickups.drop_held(&mut cx);
            return;
        }
        self.pickups.hold_through_portal(self.player.angle);
    }

    /// The player's input and movement (`update_primary`).
    fn player_phase(&mut self, world: &mut World) {
        let input = self.input.consume_tick();
        if input.use_key || input.shoot || !input.weapon_slots.is_empty() {
            self.pending_actions.push_back(input.clone());
        }
        self.last_use_key = input.use_key;
        self.last_shot = input.shoot;
        self.last_slots.clear();
        self.last_slots.extend_from_slice(&input.weapon_slots);
        let mut held = Held::from_keys(input.keys);
        let p = &mut self.player;
        if self.gui.holds_player() {
            // A Zoom screen holds the player: no walking, and the mouse
            // moves the screen's cursor, not the view.
            held = Held::default();
            self.gui.add_cursor_motion(input.mouse.0, input.mouse.1);
        } else {
            p.angle -= input.mouse.0 * MOUSE_SENSITIVITY;
            p.pitch =
                (p.pitch - input.mouse.1 * MOUSE_SENSITIVITY).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        }
        p.kill_height = self.kill_height;
        p.respawn_point = Some(self.start.pos);
        self.prev_eye_pos = self.eye_now().pos;
        let held_body = match self.pickups.held {
            Some(o) if !self.portals.rows.is_empty() => {
                use crate::portals::BodyWorld;
                crate::body_transit::SessionBodies {
                    world,
                    log: &mut self.write_log,
                    props: &mut self.props,
                    grid: &self.grid,
                    movers: &self.movers,
                    doors: &self.doors,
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
                movers: &self.movers,
                doors: &self.doors,
                runtime: &self.gameplay.state.movers,
                terrain: self.terrain.as_deref().map(|t| t as _),
                solver: &self.solver,
                gravity: None,
                zero_g: false,
            };
            self.portals.held_body = held_body;
            self.portals.release_player_from_closed_holes(
                world,
                &mut self.player,
                &scene,
                Some(&self.meshes),
            );
        }
        // `_update_player`: the player's own path where no gravity volume
        // pulls it (as always), else the framed one (`_update_in_gravity`).
        let volumes = &self.gameplay.state.gravity;
        let framed = (volumes.active && volumes.affects & AFFECTS_PLAYER != 0)
            || gravity_frame::has_view_basis(&self.player);
        let state = if !framed {
            None
        } else if !volumes.active {
            Some(GravityState::WORLD)
        } else {
            let p = self.player.pos;
            let at = [p.x as f64, p.y as f64, p.z as f64];
            let (state, left, entered) = self
                .gameplay
                .state
                .gravity
                .player_gravity(&self.grid, at, TICK_DT);
            if left.is_some() || entered.is_some() {
                self.gameplay
                    .gravity_player_outputs(parts!(self, world), left, entered);
            }
            Some(state)
        };
        // `bodies=self._bodies_near(player)`: the Soma bodies near the
        // player (none while its own physics is off).
        let mut bodies = std::mem::take(&mut self.body_colliders);
        self.props.body_colliders(&self.player, &mut bodies);
        let scene = Scene {
            world,
            grid: Some(&self.grid),
            movers: &self.movers,
            doors: &self.doors,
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
        let p = self.player.pos;
        let before = [p.x as f64, p.y as f64, p.z as f64];
        match state {
            None => self
                .player
                .update_with(TICK_DT, held.to_move(), &scene, &extras),
            Some(state) => gravity_frame::step_player_with(
                &mut self.player,
                &state,
                TICK_DT,
                -SV_GRAVITY,
                held.to_move(),
                &scene,
                &extras,
            ),
        }
        self.body_colliders = bodies;
        if let Some((reach, extent)) = self.pickups.reach() {
            self.portals
                .hold_player_back(&mut self.player, before, reach, extent);
        }
        self.ticks += 1;
        self.clock += TICK_DT;
    }

    /// One fixed tick fed as `FioTestSession.step` feeds it: the input is
    /// written to the latch, then the tick consumes it.
    pub fn step(&mut self, world: &mut World, input: &TickInput) {
        self.input.feed(input);
        self.run_tick(world);
    }

    /// One logic tick on the input currently latched: the whole gameplay
    /// schedule of `_tick_play_mode`. Every entry point (`step`, `tick`,
    /// `advance`) runs exactly this.
    fn run_tick(&mut self, world: &mut World) {
        fio_prof::scope!("tick");
        self.play_tick(world);
        self.grid
            .sync(world, &self.gameplay.state.movers, &self.solver);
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
                &self.monsters,
                &self.root,
            );
            self.monsters.paged(paging.take_monsters());
        }
    }

    fn play_tick(&mut self, world: &mut World) {
        // The tick's `time.perf_counter()` (the clock this tick ends on).
        let now = self.clock + TICK_DT;
        self.gameplay.state.overhead =
            self.play_camera.mode() == crate::play_camera::CameraMode::Overhead;
        // `_tick`: explosions that have played go back to their type (a
        // FIRE burns again), before the play tick (`finish_explosions`).
        self.explosions
            .finish_explosions(&mut blast_cx!(self, world, now));
        // `_tick_play_mode`, in its order. The head: movers and doors (for
        // platform carrying), then the Rotate animations.
        let _span = fio_prof::Scope::new("movers");
        // What the player stands on, and how it is turned, before it moves.
        let spin = crate::ride_spin::start(&self.gameplay.state.movers, &self.player);
        self.gameplay.head(parts!(self, world));
        // `groups.update()` ends with `models.follow()`.
        self.follow_models(world);
        drop(_span);
        // What movers carry, and what moves by itself: parented lights, the
        // lights on paths, the Rotate animations (then
        // `groups.follow_models()`), parented portals and decals.
        self.gameplay.carried(parts!(self, world));
        self.follow_models(world);
        self.carry_portals(world);
        {
            let state = &mut self.gameplay.state;
            let (log, solver) = (&mut self.write_log, &self.solver);
            state
                .parenting
                .update_decals(world, log, &state.movers, solver);
        }
        // A rider turns with what turned under them (owner, 2026-12-16).
        crate::ride_spin::carry(
            spin,
            &self.gameplay.state.movers,
            world,
            &self.solver,
            &mut self.player,
        );
        // The I/O system's delayed events, the logic timers, light fades.
        let free = self.gameplay.timers(parts!(self, world), &self.grid);
        self.run_requests(world, now);
        // The time of day: after the light fades, so the lights it drives
        // are its own this tick (`sky_cycle_runtime.update(delta)`).
        self.sky_cycle.update(world, &mut self.write_log, TICK_DT);
        // The animation clock and the lights that follow a picture: after
        // the sky cycle, which tints them.
        for (thing, colour) in self.sky_cycle.tints.drain(..) {
            self.texture_lights.set_tint(thing, colour);
        }
        self.texture_lights
            .update(world, &mut self.write_log, TICK_DT);
        // The cinematic camera advances, and while it plays the tick's
        // input is consumed and nothing else runs.
        {
            let mut cx = crate::cutscene::Cx {
                world,
                index: &mut self.index,
                log: &mut self.write_log,
                root: &self.root,
            };
            let mut io = crate::io_host::CutsceneBridge {
                io: &mut self.gameplay.io,
                player: &mut self.player,
                state: &mut self.gameplay.state,
                solver: &self.solver,
            };
            self.cutscene.update(&mut cx, &mut io, TICK_DT);
        }
        // The actors a track moved: their bodies take where they are now.
        for h in self.cutscene.moved_actors.drain(..) {
            self.props.sync_entity_position(world, h, true);
        }
        // The cinematic and the level-complete screen freeze the tick.
        // The player's death does not (owner, 2026-12-16; Python freezes
        // here too): only the dead player stops, and the world goes on
        // around them (movers, monsters, bodies, triggers, I/O, portals).
        if self.cutscene.active() || !free {
            // A Zoom screen lets go of the player at once.
            if self.gui.holds_player() {
                let mut cx = gui_cx!(self, world);
                self.gui.drop_zoom(&mut cx);
            }
            self.input.consume_tick();
            self.ticks += 1;
            self.clock += TICK_DT;
            self.explosions
                .effects
                .project(world, &mut self.monsters.combat.rng);
            return;
        }
        self.grid
            .sync_in_tick(world, &self.gameplay.state.movers, &self.solver);
        let _span = fio_prof::Scope::new("player");
        let dead = self.monsters.combat.dead;
        if dead {
            // A dead player neither moves, looks, uses, shoots nor switches:
            // the latched input is spent and nothing of it is kept. The world
            // still advances, so this branch must consume the fixed tick too.
            self.input.consume_tick();
            self.last_use_key = false;
            self.last_shot = false;
            self.last_slots.clear();
            self.ticks += 1;
            self.clock += TICK_DT;
        } else {
            self.player_phase(world);
            self.water_sounds();
        }
        drop(_span);
        // `gui_runtime.tick(use_key)`: a screen aimed at takes the use key
        // before doors do.
        let use_key = {
            let mut cx = gui_cx!(self, world);
            let taken = self.gui.tick(&mut cx, self.last_use_key);
            self.last_use_key && !taken
        };
        self.gameplay.interact(parts!(self, world), use_key);
        self.run_requests(world, now);
        // `prop_runtime.tick(delta, use_key)`: pickups, respawns, carrying.
        {
            let mut cx = crate::pickups::Cx {
                parts: parts!(self, world),
                gameplay: &mut self.gameplay,
                combat: &mut self.monsters.combat,
                arms: &mut self.arms,
                grid: &self.grid,
                kill_height: self.kill_height,
                physics: &mut self.props,
                portals: Some(crate::pickups::PortalReach {
                    portals: &mut self.portals,
                    movers: &self.movers,
                    doors: &self.doors,
                    meshes: &self.meshes,
                }),
            };
            self.pickups.tick(&mut cx, TICK_DT, use_key);
        }
        // A held body the hands took through a portal
        // (`take_held_through`): its event and transit sound.
        if !self.portals.held_transits.is_empty() {
            let transits = std::mem::take(&mut self.portals.held_transits);
            self.emit_body_transits(&transits);
            self.portals.held_transits = transits;
            self.portals.held_transits.clear();
            self.dispatch_portal_events(world);
        }
        self.arms
            .take_switch_sounds(&mut self.gameplay.state.sounds);
        // `physics_world.step(delta, player)`, after the player and props.
        // (Soma reads the flags the journal names in each step itself.)
        self.gameplay.state.things_touched = false;
        let _span = fio_prof::Scope::new("physics");
        let field = Some(&self.gameplay.state.gravity);
        // A player whose own physics is off (noclip, a spectator's free
        // camera) touches no body: it pushes nothing and is pushed by nothing.
        // Events are recorded only while a plugin is subscribed to one.
        let wanted = self.plugin_events.physics_wanted();
        self.props.soma.events_wanted = wanted;
        let player = if self.player.physics_enabled {
            Some(&mut self.player)
        } else {
            None
        };
        self.props.step(
            world,
            &mut self.write_log,
            &self.grid,
            field,
            player,
            TICK_DT,
        );
        drop(_span);
        // `ExplosionRuntime._impact`: a barrel knocked hard is hurt by it.
        for (barrel, speed) in self.props.take_impacts() {
            let now = self.clock;
            self.explosions.impact(world, barrel, speed, now);
            self.explosions
                .light_fires(&mut blast_cx!(self, world, now));
        }
        // `logic_thread`: a heavy body crushed the player.
        if std::mem::take(&mut self.props.soma.player_crushed) {
            let at = crate::sounds::player_at(&self.player);
            self.monsters.combat.hurt_player(
                fio_physics::rules::CRUSH_DAMAGE as f64,
                None,
                at,
                &mut self.gameplay.state.sounds,
            );
        }
        if wanted {
            self.emit_physics_events();
        }
        // `meet.after_step(physics_world)`: bodies and monsters meet
        // (`crate::monster_physics`); nothing at all on a map without
        // monsters.
        if !self.monsters.handles().is_empty() && self.meet.begin(&self.props.soma, true) {
            let _span = fio_prof::Scope::new("monster physics");
            let mut handles = std::mem::take(&mut self.meet_monsters);
            handles.clear();
            handles.extend_from_slice(self.monsters.handles());
            let (meet, physics) = (&mut self.meet, &mut self.props);
            let now = self.clock;
            self.monsters.with_ai(
                parts!(self, world),
                &mut self.gameplay,
                &self.grid,
                now,
                |ai, cx| meet.pass(ai, cx, &handles, physics),
            );
            self.props.flush_writes(world, &mut self.write_log);
            self.meet_monsters = handles;
        }
        // `prop_runtime.sync_physics_positions()`: the Prop index takes the
        // bodies that crossed a cell back into line, and the crossed-cell
        // event goes out (Big World re-files the same bodies).
        let mut bodies = std::mem::take(&mut self.crossed_bodies);
        self.props.changed_cell(&mut bodies);
        if !bodies.is_empty() {
            // A physics brush is filed nowhere by cell.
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
            if let Some(streaming) = self.streaming.as_mut().filter(|_| !crossed.is_empty()) {
                let at = self.player.pos;
                let at = [at.x as f64, at.y as f64, at.z as f64];
                let filed = streaming.refile_things(world, &mut self.write_log, &crossed, at);
                if let Some(paging) = streaming.paging.as_mut() {
                    self.monsters.paged(paging.take_monsters());
                }
                if filed {
                    self.grid
                        .sync(world, &self.gameplay.state.movers, &self.solver);
                }
            }
            self.crossed = crossed;
        }
        self.crossed_bodies = bodies;
        let _span = fio_prof::Scope::new("triggers");
        self.gameplay.triggers(parts!(self, world), use_key);
        // A thing a trigger teleported: its body takes where it is now.
        for h in self.gameplay.state.bodies_moved.drain(..) {
            self.props.sync_entity_position(world, h, true);
        }
        drop(_span);
        self.run_requests(world, now);
        // `_apply_player_damage` of the hurt triggers, on the player's health.
        let at = crate::sounds::player_at(&self.player);
        for damage in std::mem::take(&mut self.gameplay.state.pending_player_damage) {
            self.monsters.combat.hurt_player(
                damage as f64,
                None,
                at,
                &mut self.gameplay.state.sounds,
            );
        }
        // `plugins.tick`, after the triggers and before the portals: Tidy's
        // prompt, then the streaming.
        let claimed = !self.gameplay.state.interaction.hud_message.is_empty();
        if let Some(line) = self.pickups.tidy_line(world, &self.player, claimed) {
            self.gameplay.state.interaction.set_message(&line);
        }
        if let Some(streaming) = self.streaming.as_mut() {
            let at = self.player.pos;
            let at = [at.x as f64, at.y as f64, at.z as f64];
            let switched = streaming.tick(world, &mut self.write_log, at);
            if let Some(paging) = streaming.paging.as_mut() {
                self.monsters.paged(paging.take_monsters());
            }
            if switched {
                self.grid
                    .sync(world, &self.gameplay.state.movers, &self.solver);
            }
        }
        // `portal_runtime.update(delta)`: after triggers and the plugin tick.
        let _span = fio_prof::Scope::new("portals");
        self.portals_phase(world);
        drop(_span);
        self.portals.flush(world, &mut self.write_log);
        // The player's combat (`crate::combat`), in `_tick_play_mode`'s order.
        self.arms.advance_switch(TICK_DT);
        self.arms.advance_gui_lower(
            TICK_DT,
            self.gui.focus.is_some() || self.pickups.held.is_some(),
        );
        for i in 0..self.last_slots.len() {
            self.arms.select_slot(self.last_slots[i]);
        }
        self.arms
            .take_switch_sounds(&mut self.gameplay.state.sounds);
        // Aimed at a screen, the fire button presses it (no shot); a Zoom
        // screen holding the player takes it whatever it is on.
        let mut shot = self.last_shot;
        if shot {
            let mut cx = gui_cx!(self, world);
            if self.gui.press(&mut cx) || self.gui.holds_player() {
                shot = false;
            }
        }
        debug_assert_eq!(now, self.clock);
        // Holding a body, the fire button throws it (`prop_runtime.throw()`).
        if shot && self.pickups.held.is_some() {
            let mut pcx = crate::pickups::Cx {
                parts: parts!(self, world),
                gameplay: &mut self.gameplay,
                combat: &mut self.monsters.combat,
                arms: &mut self.arms,
                grid: &self.grid,
                kill_height: self.kill_height,
                physics: &mut self.props,
                portals: None,
            };
            if self.pickups.throw(&mut pcx) {
                shot = false;
            }
        }
        let mut cx = crate::combat::Cx {
            parts: parts!(self, world),
            gameplay: &mut self.gameplay,
            monsters: &mut self.monsters,
            grid: &self.grid,
            meshes: &self.meshes,
            now,
            explosions: &mut self.explosions,
            pickups: &mut self.pickups,
            physics: &mut self.props,
            portals: &mut self.portals,
        };
        if shot {
            self.arms.handle_shooting(&mut cx);
        }
        self.arms.update_bullet_marks(now);
        cx.monsters
            .combat
            .noise
            .prune(crate::combat::NOISE_KEPT_SECONDS, now);
        self.arms.update_projectiles(&mut cx, TICK_DT);
        // Explosive Props that shots or blasts have finished off go up now
        // (`explosion_runtime.update()`).
        self.explosions.update(&mut blast_cx!(self, world, now));
        if !self.explosions.gibbed.is_empty() {
            let mut cx = crate::combat::Cx {
                parts: parts!(self, world),
                gameplay: &mut self.gameplay,
                monsters: &mut self.monsters,
                grid: &self.grid,
                meshes: &self.meshes,
                now,
                explosions: &mut self.explosions,
                pickups: &mut self.pickups,
                physics: &mut self.props,
                portals: &mut self.portals,
            };
            self.arms.bleed_blasted(&mut cx);
        }
        // The frame's projection: Effects that came this tick get their rows
        // (`EntityTable` reconcile, `effect_store.rebuild_tail`).
        self.explosions
            .effects
            .project(world, &mut self.monsters.combat.rng);
    }

    /// `update_water_sounds(delta)`: a splash going into and out of water
    /// (heard by monsters too), and the wading splash every
    /// `WATERWALK_INTERVAL` while walking through shallow water.
    fn water_sounds(&mut self) {
        use crate::sounds::*;
        let p = &self.player;
        let in_water = p.in_water;
        let at = [p.pos.x as f64, p.pos.y as f64, p.pos.z as f64];
        let sounds = &mut self.gameplay.state.sounds;
        let combat = &mut self.monsters.combat;
        if in_water && !self.was_in_water {
            sounds.push(SoundRequest::Play(Play::new(ENTER_WATER_SOUND, 1.0)));
            combat
                .noise
                .emit(at, "water_enter", WATER_LOUDNESS, self.clock);
            self.waterwalk_timer = 0.0;
        } else if !in_water && self.was_in_water {
            sounds.push(SoundRequest::Play(Play::new(EXIT_WATER_SOUND, 1.0)));
            combat
                .noise
                .emit(at, "water_exit", WATER_LOUDNESS, self.clock);
        }
        self.was_in_water = in_water;
        let wading = in_water && !p.swimming && p.on_ground;
        let (vx, vz) = (p.velocity.x as f64, p.velocity.z as f64);
        if wading && det::hypot(vx, vz) > 20.0 {
            self.waterwalk_timer -= TICK_DT;
            if self.waterwalk_timer <= 0.0 {
                sounds.push(SoundRequest::Play(Play::new(WATER_WALK_SOUND, 0.8)));
                self.waterwalk_timer = WATERWALK_INTERVAL;
            }
        } else {
            self.waterwalk_timer = 0.0;
        }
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
            movers: &self.movers,
            doors: &self.doors,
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
    fn run_requests(&mut self, world: &mut World, now: f64) {
        // Collecting and coming back fire outputs that may ask again; two
        // Props that keep each other going take a round each, this many a
        // tick (`MAX_CHAIN_DEPTH`, which stops them in Python).
        for _ in 0..fio_logic::manager::MAX_CHAIN_DEPTH {
            self.explosions
                .run_requests(&mut blast_cx!(self, world, now));
            if self.gameplay.state.prop_requests.is_empty() {
                break;
            }
            for request in std::mem::take(&mut self.gameplay.state.prop_requests) {
                let mut cx = crate::pickups::Cx {
                    parts: parts!(self, world),
                    gameplay: &mut self.gameplay,
                    combat: &mut self.monsters.combat,
                    arms: &mut self.arms,
                    grid: &self.grid,
                    kill_height: self.kill_height,
                    physics: &mut self.props,
                    portals: None,
                };
                match request {
                    crate::io_host::PropRequest::Collect(h) => {
                        self.pickups.collect_prop(&mut cx, h)
                    }
                    crate::io_host::PropRequest::Respawn(h) => {
                        self.pickups.respawn_prop(&mut cx, h)
                    }
                    crate::io_host::PropRequest::TidyReset(h) => {
                        self.pickups.tidy_reset(&mut cx, h);
                        true
                    }
                    crate::io_host::PropRequest::TidyEmpty(h) => {
                        self.pickups.tidy_empty(&mut cx, h);
                        true
                    }
                };
            }
        }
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
        fio_prof::scope!("monster ai");
        if self.ticks == 0 || (self.ticks - 1) % 2 != 0 {
            return;
        }
        let now = self.clock;
        let was_dead = self.monsters.combat.dead;
        // `MonsterAI.update`: the monsters that stood in the player's way
        // at a portal's exit are knocked out of it (a dead player's AI
        // does not run, and they wait).
        if !was_dead && !self.portals.monster_exit_pushes.is_empty() {
            for (monster, [vx, _vy, vz], _portal) in self.portals.drain_monster_exit_pushes() {
                let speed = fio_physics::num::py_hypot(vx, vz);
                if speed > 0.0 {
                    self.monsters.ai.knock_back(monster, vx, vz, speed);
                }
            }
        }
        let parts = crate::io_host::Parts {
            world,
            index: &mut self.index,
            writes: &mut self.write_log,
            player: &mut self.player,
            solver: &self.solver,
            cutscene: &mut self.cutscene,
            root: &self.root,
        };
        self.monsters.step(
            parts,
            &mut self.gameplay,
            &self.grid,
            2.0 * TICK_DT,
            now,
            Some(&mut self.explosions),
        );
        for (monster, portal_from, portal_to) in self.monsters.portal_transits.drain(..) {
            self.plugin_events
                .emit(crate::plugin_events::PluginEvent::PortalMonsterTransit {
                    monster,
                    portal_from,
                    portal_to,
                });
        }
        // `MonsterAI.update`'s death check: the start this session began
        // at reports the death (`fire_output(start, 'OnPlayerDeath')`).
        if !was_dead && self.monsters.combat.dead {
            if let Some(start) =
                (self.start.row < world.things.len()).then(|| world.things.handle(self.start.row))
            {
                self.gameplay
                    .fire_thing_output(parts!(self, world), start, "OnPlayerDeath");
            }
        }
        // The fires barrels the monsters' shots set burning catch, and any
        // explosions input their outputs delivered.
        self.explosions
            .light_fires(&mut blast_cx!(self, world, now));
        self.run_requests(world, now);
    }

    /// Project the world into `frame` as the logic thread does after its
    /// ticks (`LogicRender.prepare_render_state` + publication). Also valid
    /// outside Play (`session` is `None`: the editor's frame).
    ///
    /// Publishers are added here as they are ported; a column nobody writes
    /// is simply absent from the frame.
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
            frame,
        );
        crate::entity_table::publish(world, session, frame);
    }

    /// `LogicPlayer.player_health`.
    pub fn player_health(&self) -> f64 {
        self.monsters.combat.health
    }

    /// One fixed tick with an explicit held-key state.
    pub fn tick(&mut self, world: &mut World, held: Held) {
        self.input.set_keys(held.to_keys());
        self.run_tick(world);
        self.step_monster_ai(world);
    }

    /// Advance by `elapsed` real seconds at a fixed 60 Hz; returns the
    /// number of ticks run. Frame rate never changes the trajectory: the
    /// same total time gives the same ticks. One-shot inputs are consumed by
    /// the first tick that runs, never replayed by catch-up ticks.
    pub fn advance(&mut self, world: &mut World, elapsed: f64, held: Held) -> u32 {
        self.input.set_keys(held.to_keys());
        self.accumulator += elapsed.max(0.0);
        let mut n = 0;
        while self.accumulator >= TICK_DT {
            if n == MAX_TICKS_PER_FRAME {
                self.accumulator = 0.0;
                break;
            }
            self.accumulator -= TICK_DT;
            self.run_tick(world);
            self.step_monster_ai(world);
            n += 1;
        }
        n
    }

    /// `add_session_thing`: a new thing of `class` in the running world, for
    /// this session (Stop takes it out). `Err`: why there is none.
    pub fn spawn_thing(
        &mut self,
        world: &mut World,
        class: &str,
        pos: [f64; 3],
        props: fio_json::Map,
    ) -> Result<Handle, String> {
        match self.spawn_factory().build(class, pos, props)? {
            Some(rec) => Ok(self.add_map_record(world, &rec)),
            None => Err(format!("unknown type '{class}'")),
        }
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
    fn add_session_body(&mut self, world: &mut World, rec: &fio_json::Map) -> Handle {
        let h = self.add_session_record(world, rec);
        if !world.physics_off {
            let mut parts = parts!(self, world);
            crate::explosions::BlastPush::sync_bodies(&mut self.props, &mut parts, &self.grid, &[h], &[], &[]);
        }
        h
    }

    fn add_session_record(&mut self, world: &mut World, rec: &fio_json::Map) -> Handle {
        self.write_log.flush(world);
        let h = world.add_thing_record(rec);
        self.gameplay.state.session_things.push(h);
        self.gameplay.state.things_touched = true;
        self.index.rebuild(world);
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
        let mut props = world.things.props[row].clone();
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
        if self.pickups.held == Some(ObjectRef::Thing(h)) {
            let mut cx = crate::pickups::Cx {
                parts: parts!(self, world),
                gameplay: &mut self.gameplay,
                combat: &mut self.monsters.combat,
                arms: &mut self.arms,
                grid: &self.grid,
                kill_height: self.kill_height,
                physics: &mut self.props,
                portals: None,
            };
            self.pickups.drop_held(&mut cx);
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
        let p = &self.player;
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

    /// The render clock (`time.perf_counter()` as the renderer reads it):
    /// the session clock and the unspent part of a tick, so an Effect
    /// animates smoothly between ticks.
    pub fn render_clock(&self) -> f64 {
        self.clock + self.accumulator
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
        let pending_mouse = self.input.pending_mouse_delta();
        let angle = now.angle - pending_mouse.0 * MOUSE_SENSITIVITY;
        let pitch =
            (now.pitch - pending_mouse.1 * MOUSE_SENSITIVITY).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        // In a gravity frame the look turns about the frame's up.
        let basis = now.basis.map(|_| {
            let (_, f, u) = gravity_frame::view_basis_looking(&self.player, angle, pitch);
            [
                [f.x as f64, f.y as f64, f.z as f64],
                [u.x as f64, u.y as f64, u.z as f64],
            ]
        });
        Eye {
            pos,
            angle,
            pitch,
            basis,
        }
    }

    /// The window the Zoom pose is fitted to and mouse motion is counted in
    /// (the app sets it as the view changes size).
    pub fn set_gui_view(&mut self, shape: crate::gui_runtime::ViewShape) {
        self.gui.view = shape;
    }

    /// Tab: leave the engaged Zoom screen.
    pub fn leave_gui(&mut self) {
        self.gui.request_leave();
    }

    /// The HUD's use prompt while a Zoom screen is aimed at.
    pub fn gui_prompt(&self) -> Option<&'static str> {
        self.gui.prompt()
    }

    /// Whether a Zoom screen holds the player (the app then draws through
    /// [`PlaySession::gui_camera`] and does not invert the mouse).
    pub fn gui_holds_player(&self) -> bool {
        self.gui.holds_player()
    }

    /// The camera while a Zoom screen holds the player, or `None`.
    pub fn gui_camera(&self) -> Option<Eye> {
        let t = (self.accumulator / TICK_DT).clamp(0.0, 1.0);
        self.gui.camera(self.view().eye, t)
    }

    /// `published_focus()`: the focused screen's cursor, hover and press.
    pub fn gui_focus(&self) -> Option<crate::gui_runtime::Published> {
        self.gui.published_focus(self.clock)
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
        let live = crate::gui_runtime::Live {
            movers: &self.gameplay.state.movers,
            portals: Some(&self.portals),
            combat: Some(&self.monsters.combat),
            keys: Some(&self.gameplay.state.collected_keys),
            player: Some(&self.player),
        };
        let lookup = crate::gui::WorldLookup {
            world,
            stores: Some(&self.index.registry),
            names: Some(&self.index),
            live: &live,
            solver: &self.solver,
        };
        self.gui_views.refresh(world, &faces, &lookup);
        self.gui.show_boards(world, &mut self.gui_views, self.clock);
        &self.gui_views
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
    let low = (0..grid.len() as u32)
        .map(|r| grid.row_bounds(r)[1])
        .filter(|v| v.is_finite())
        .fold(start_y, f64::min);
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
        let m = Held {
            forward: true,
            left: true,
            ..Default::default()
        }
        .to_move();
        assert_eq!((m.x, m.z), (1.0, 1.0));
        let m = Held {
            back: true,
            right: true,
            sprint: true,
            ..Default::default()
        }
        .to_move();
        assert_eq!((m.x, m.z, m.sprint), (-1.0, -1.0, true));
        let m = Held {
            forward: true,
            back: true,
            ..Default::default()
        }
        .to_move();
        assert_eq!(m.z, 0.0);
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
        assert_eq!(a.player.pos, b.player.pos);
        assert_eq!(a.player.velocity, b.player.velocity);
        assert_eq!(a.player.angle, b.player.angle);
        assert_eq!(a.player.pitch, b.player.pitch);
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
        let angle = session.player.angle;
        let pitch = session.player.pitch;
        session.add_mouse(10.0, -5.0);
        session.queue_use_key();
        session.queue_shot();
        session.queue_weapon_slot(2);
        session.tick(&mut world, Held::default());
        assert!((session.player.angle - (angle - 0.02)).abs() < 1e-12);
        assert!((session.player.pitch - (pitch + 0.01)).abs() < 1e-12);
        let actions = session.drain_actions();
        assert_eq!(actions.len(), 1);
        assert!(actions[0].use_key && actions[0].shoot);
        assert_eq!(actions[0].weapon_slots, [2]);

        session.tick(&mut world, Held::default());
        assert!((session.player.angle - (angle - 0.02)).abs() < 1e-12);
        assert!((session.player.pitch - (pitch + 0.01)).abs() < 1e-12);
        assert!(session.drain_actions().is_empty());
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
            s.player.pos.y
        };
        let on_drum = settle(&mut s, &mut world);
        assert!(!s.toggle_model_collision(&mut world));
        assert_eq!((s.grid.scenery().len(), s.meshes.proxies.len()), (0, 0));
        let on_floor = settle(&mut s, &mut world);
        assert!(on_floor < on_drum - 20.0, "{on_drum} -> {on_floor}");
        assert!(s.toggle_model_collision(&mut world));
        assert_eq!((s.grid.scenery().len(), s.meshes.proxies.len()), solid);
        s.player.pos.y = 300.0;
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
