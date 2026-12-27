//! GUI screens in Play: what the player aims at, pressing it, and the
//! port's Zoom interaction.
//!
//! Python reference: `engine/logic_gui.py::LogicGui` (`brushes`,
//! `_blocked`, `_shape_hit_before`, `_may_reach`, `_nearest`,
//! `_portal_pairs`, `_through_portal`, `find_focus`, `tick`, `press`,
//! `_announce`, `published_focus`), the GUI half of
//! `engine/logic_thread.py::_tick_play_mode` (the screen takes the use key
//! before doors do; the fire button presses a focused screen instead of
//! shooting) and `editor/io_system.py::_gui_press` (PressElement).
//!
//! **Zoom** (this port only; not in Python). A layout with `"zoom": true`
//! is not focused by aiming: aimed at within reach it asks to be used (the
//! HUD shows a use prompt, [`GuiRuntime::prompt`]). Use engages it: the
//! camera eases ([`ZOOM_EASE`] seconds, smoothstep) from the eye to a pose
//! square on to the screen where the screen fills the view (fitted to the
//! window's aspect with [`ZOOM_MARGIN`]); the player's movement and mouse
//! look stop, the mouse moves the screen's cursor instead, and Use or the
//! fire button press what is under it. `OnGuiFocus` fires as it engages.
//! Leaving is asked for by the app (Tab, [`GuiRuntime::request_leave`]) or
//! happens by itself when the screen stops being usable (turned off,
//! hidden, removed, a cinematic, death): `OnGuiBlur` fires, the camera eases
//! back and control returns when it arrives. The pose follows the screen
//! (it is worked out again each tick from the screen's frame, at the
//! distance fitted at engage), so a screen on a mover or a moving Prop
//! stays framed. The camera does not roll: a screen on a floor or ceiling,
//! or a layout turned a quarter, is seen with the world's up (pitch held
//! within [`ZOOM_PITCH_LIMIT`]).
//!
//! **Lock screen** (this port only). A layout with `"needs_key": true` is
//! locked: it shows the key it needs ([`gui::lock_screen`]) and nothing on it
//! can be aimed at or pressed. Used by a player who has the key it opens, for
//! the rest of the session (the layout's `needs_key` is written off; saves
//! keep that, Stop puts it back); the next use works the screen.
//!
//! The beep as the cursor comes onto a button (`_beep_on_new_button`)
//! queues on the session's sounds. Split-flap boards (`_tick_boards`) turn
//! and clatter by the session clock (`splitflap`), and
//! the view draws their flaps from [`GuiRuntime::board`].
//!
//! Deviation (Rust better): Python's collision rows do not exist in a map
//! of fewer than 16 collision brushes (`DENSE_WALK_MIN_BRUSHES`), and its
//! `_blocked` then lets the aim through any wall; [`blocked`] tests every
//! blocking brush in every map.
//!
//! Parity: `fio-diff --test gui_screens` replays Python's aim, focus,
//! presses and outputs tick by tick (`diff/python/emit_gui_fixtures.py`).

use fio_math::det;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use fio_geometry::placement;
use fio_geometry::GeoCache;
use fio_json::{Map, Value};
use fio_logic::StateValue;
use fio_physics::classify::shots;
use fio_physics::grid::along::Along;
use fio_physics::{MeshWorld, MoverRuntime};
use fio_world::fasthash::FastMap;
use fio_world::journal::{Cursor, Drained, ALL};
use fio_world::{Handle, ObjectRef, World};

use crate::cutscene::CutsceneRuntime;
use crate::gameplay::Gameplay;
use crate::gui::{self, ElementView, FaceFrame, Hit, LiveValues, Lookup, WorldLookup};
use crate::gui_models::{self, ModelScreens};
use crate::index::EntityIndex;
use crate::io_host::{Host, Parts};
use crate::model_rotate::Rotations;
use crate::movers::MoverTable;
use crate::players::{PlayerSlot, Players};
use crate::portals::Portals;
use crate::session::Eye;
use crate::splitflap::{self, Board};
use crate::watch::SCREEN;
use crate::writes::WriteLog;

type V3 = [f64; 3];

/// `PRESS_SHOW`: how long a pressed button shows pressed, seconds.
pub const PRESS_SHOW: f64 = 0.15;
/// `LogicGui.THING_SCREEN_SLACK`.
pub const THING_SCREEN_SLACK: f64 = 512.0;
/// How long the Zoom camera takes to move in or out, seconds.
pub const ZOOM_EASE: f64 = 0.35;
/// How much room the zoomed screen leaves round itself (1 = edge to edge).
pub const ZOOM_MARGIN: f64 = 1.08;
/// The steepest the zoomed camera looks up or down (radians, 89 degrees):
/// a floor or ceiling screen is seen nearly square on, never through the
/// pole of the view.
pub const ZOOM_PITCH_LIMIT: f64 = 1.553343034274955;
/// What the use prompt says beside the key.
pub const ZOOM_PROMPT: &str = "Use";
pub const UNLOCK_PROMPT: &str = "Unlock";
/// `GUI_COMMON_OUTPUTS`' focus and blur.
pub const ON_FOCUS: &str = "OnGuiFocus";
pub const ON_BLUR: &str = "OnGuiBlur";

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `smoothstep(0, 1, t)`.
pub fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The screen the player aims at: `LogicGui.focus` (`(brush, face, layout,
/// u, v, hit)`, the layout read from the carrier when needed).
#[derive(Clone, Debug, PartialEq)]
pub struct Focus {
    pub carrier: ObjectRef,
    pub face: String,
    pub u: f64,
    pub v: f64,
    pub hit: Option<Hit>,
}

/// `(brush, face, layout, t, u, v)` of `_nearest`.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub carrier: ObjectRef,
    pub face: String,
    pub t: f64,
    pub u: f64,
    pub v: f64,
}

/// `published_focus()`: what the renderer draws on the focused screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Published {
    pub carrier: ObjectRef,
    pub face: String,
    pub u: f64,
    pub v: f64,
    pub hit: Option<Hit>,
    pub pressed: bool,
}

/// The window the Zoom pose is fitted to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewShape {
    /// Width over height.
    pub aspect: f64,
    /// Vertical field of view, radians.
    pub fov_y: f64,
    /// The view's height in the pixels mouse motion is counted in.
    pub height_px: f64,
}

impl Default for ViewShape {
    fn default() -> Self {
        ViewShape {
            aspect: 16.0 / 9.0,
            fov_y: std::f64::consts::FRAC_PI_2,
            height_px: 720.0,
        }
    }
}

/// An engaged Zoom screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Zoom {
    pub carrier: ObjectRef,
    pub face: String,
    /// How far in front of the screen the camera sits (fitted at engage).
    pub distance: f64,
    /// The screen as of the latest tick.
    pub frame: FaceFrame,
    /// The camera square on to it.
    pub pose: Eye,
    /// 0 at the eye, 1 at the pose (before smoothstep), now and the tick
    /// before (render interpolation).
    pub blend: f64,
    pub prev_blend: f64,
    /// Easing back to the eye (`OnGuiBlur` has fired).
    pub leaving: bool,
    /// The cursor, in GUI coordinates.
    pub cursor: (f64, f64),
}

/// `_nearest`'s `layout.get('enabled', True)`.
fn layout_on(layout: &Map) -> bool {
    layout.get("enabled").map_or(true, Value::truthy)
}

/// The world as the GUI aims through it, for one tick.
pub struct Scene<'a> {
    pub world: &'a World,
    pub solver: &'a GeoCache,
    pub movers: &'a MoverTable,
    pub portals: &'a Portals,
    pub meshes: &'a MeshWorld,
    pub rotations: &'a Rotations,
    /// The Props that collide: those standing still as rows of the grid
    /// (each one's thing by its scenery index), the others Soma's bodies.
    pub grid: &'a fio_physics::SpatialGrid,
    pub scenery: &'a [Handle],
    pub physics: &'a crate::props::PropPhysics,
}

impl Scene<'_> {
    /// Where a brush that moves is now: a mover's, or a physics brush's body.
    pub fn runtime(&self, h: Handle) -> Option<placement::Runtime> {
        self.movers
            .runtime(h)
            .or_else(|| self.physics.brush_poses.get(h))
    }
}

/// What the session lends the GUI for one tick.
pub struct Cx<'a> {
    pub world: &'a mut World,
    pub index: &'a mut EntityIndex,
    pub writes: &'a mut WriteLog,
    pub players: &'a mut Players,
    pub solver: &'a GeoCache,
    pub cutscene: &'a mut CutsceneRuntime,
    pub root: &'a Path,
    pub gameplay: &'a mut Gameplay,
    pub portals: &'a Portals,
    pub meshes: &'a MeshWorld,
    pub grid: &'a fio_physics::SpatialGrid,
    pub scenery: &'a [Handle],
    pub physics: &'a crate::props::PropPhysics,
    /// The session clock.
    pub now: f64,
}

impl Cx<'_> {
    pub fn scene(&self) -> Scene<'_> {
        Scene {
            world: self.world,
            solver: self.solver,
            movers: &self.gameplay.state.movers,
            portals: self.portals,
            meshes: self.meshes,
            rotations: &self.gameplay.state.rotations,
            grid: self.grid,
            scenery: self.scenery,
            physics: self.physics,
        }
    }

    /// `store_lookup` in play, over the session's stores, names and live
    /// state.
    pub fn with_lookup<R>(&self, f: impl FnOnce(&dyn Lookup) -> R) -> R {
        let live = Live {
            movers: &self.gameplay.state.movers,
            portals: Some(self.portals),
            player: Some(self.players),
            rolls: Some(&self.gameplay.io.rolls),
        };
        let lookup = WorldLookup {
            world: self.world,
            stores: Some(&self.index.registry),
            names: Some(&*self.index),
            live: &live,
            solver: self.solver,
        };
        f(&lookup)
    }

    /// `_fire(brush, output, value)`: `io_manager.fire_output`, the player
    /// as no entity (the Rust player has none).
    pub fn fire(&mut self, carrier: ObjectRef, output: &str, value: Option<&str>) {
        let Gameplay { io, state, .. } = &mut *self.gameplay;
        let parts = Parts {
            world: &mut *self.world,
            index: &mut *self.index,
            writes: &mut *self.writes,
            players: &mut *self.players,
            solver: self.solver,
            cutscene: &mut *self.cutscene,
            root: self.root,
            grid: self.grid,
        };
        let mut host = Host::new(parts, state);
        let e = match carrier {
            ObjectRef::Brush(h) => host.brush_ref(h),
            ObjectRef::Thing(h) => host.thing_ref(h),
        };
        io.fire_output(&mut host, e, output, value, None);
        host.flush();
    }

    /// Write `layout` as `carrier`'s layout for `face`, through the write
    /// log (Stop restores the authored layout).
    pub fn write_layout(&mut self, carrier: ObjectRef, face: &str, layout: Map) {
        self.writes.begin(self.world, carrier, false);
        let rec = match carrier {
            ObjectRef::Brush(h) => self.world.brush_record_mut(h),
            ObjectRef::Thing(h) => self.world.thing_props_mut(h),
        };
        if let Some(held) = rec
            .and_then(|r| r.get_mut(gui::LAYOUTS_KEY))
            .and_then(Value::as_object_mut)
        {
            held.insert(face, Value::Object(layout));
        }
        self.writes.flush_one(self.world, carrier);
    }
}

/// What the session knows beyond the records (`gui_bindings`' live reads).
pub struct Live<'a> {
    pub movers: &'a MoverTable,
    pub portals: Option<&'a Portals>,
    /// Whose health and keys a screen shows.
    pub player: Option<&'a PlayerSlot>,
    /// `None`: not asked for.
    pub rolls: Option<&'a fio_dice::History>,
}

/// `gui_bindings._number`.
fn number_value(n: f64) -> StateValue {
    if n.fract() == 0.0 && n.is_finite() && n.abs() < 9.0e15 {
        StateValue::Int(n as i64)
    } else {
        StateValue::Float(n)
    }
}

impl LiveValues for Live<'_> {
    fn door_state(&self, brush: Handle) -> Option<&'static str> {
        let row = self.movers.door_row(brush)?;
        Some(crate::movers::door_state_name(self.movers.doors[row].code))
    }
    fn mover_path(&self, brush: Handle) -> Option<(String, bool)> {
        self.movers
            .path_state(brush)
            .map(|s| (s.current_node.to_string(), s.waiting))
    }
    fn mover_reached(&self, brush: Handle) -> String {
        self.movers
            .reached_nodes
            .get(&brush)
            .map(|s| s.to_string())
            .unwrap_or_default()
    }
    fn portal_active(&self, thing: Handle) -> Option<bool> {
        self.portals?
            .rows
            .iter()
            .find(|r| r.handle == thing)
            .map(|r| r.active)
    }
    fn roll(&self, by: &str) -> gui::Shown {
        let last = self.rolls.and_then(|r| r.last_of(by));
        last.map_or(gui::Shown::Nothing, |r| gui::Shown::Roll(r.clone()))
    }
    fn option(&self, key: &str) -> Option<StateValue> {
        let all = &self.player?.gui.options;
        all.get(&*key.trim().to_lowercase())
            .map(|v| StateValue::Str(v.clone()))
    }
    /// `player_value(key)`.
    fn player(&self, key: &str) -> Option<StateValue> {
        let player = self.player?;
        let (combat, keys) = (&player.vitals, &player.keys);
        let key = key.trim().to_lowercase();
        match key.as_str() {
            "health" => Some(number_value(combat.health)),
            // `player_max_health`: 100 from Play start; nothing changes it.
            "max_health" => Some(StateValue::Int(100)),
            "armor" => Some(number_value(combat.armor)),
            "dead" => Some(StateValue::Bool(combat.dead)),
            "alive" => Some(StateValue::Bool(!combat.dead)),
            "keys" => {
                let held: Vec<&String> = keys.iter().collect();
                Some(StateValue::Str(
                    held.iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                ))
            }
            "key_count" => Some(StateValue::Int(keys.len() as i64)),
            "x" | "y" | "z" => {
                let p = player.body.pos;
                let v = match key.as_str() {
                    "x" => p.x,
                    "y" => p.y,
                    _ => p.z,
                } as f64;
                Some(StateValue::Float(fio_geometry::py::py_round(v, 2)))
            }
            _ => {
                let wanted = key.strip_prefix("has_")?;
                Some(StateValue::Bool(
                    keys.iter().any(|s| s.to_lowercase() == wanted),
                ))
            }
        }
    }
}

fn is_board(e: &Value) -> bool {
    e.get("type").and_then(Value::as_str) == Some("flapboard")
}

/// The screen one player aims at, presses, or is held by.
#[derive(Clone, Debug, Default)]
pub struct GuiHand {
    pub focus: Option<Focus>,
    pressed_until: f64,
    pressed_hit: Option<(ObjectRef, String, Option<Hit>)>,
    /// What the settings of whoever plays here are, by the app's word, and
    /// those they have pressed a button for ([`gui::OPTION`]) that the app
    /// has not taken yet. No part of the game: not saved, and only shown.
    pub options: std::sync::Arc<std::collections::BTreeMap<&'static str, String>>,
    pub options_pressed: Vec<String>,
    /// A Zoom screen aimed at and not engaged, or a lock screen whose key
    /// the player has: the HUD's use prompt.
    pub(crate) prompt: Option<&'static str>,
    pub zoom: Option<Zoom>,
    pub view: ViewShape,
    leave_asked: bool,
    pub(crate) cursor_motion: (f64, f64),
    /// The pointer while a GUI on the screen takes it (`gui_on_screen`), in
    /// view heights from the middle of the view's top edge: a view that
    /// changes its shape keeps it where it was on a GUI in the middle.
    pub pointer: Option<(f64, f64)>,
    /// Where the system's own pointer has moved to, for the next tick, and
    /// whether its button is held.
    pub(crate) placed: Option<(f64, f64)>,
    pub(crate) held: bool,
    /// The arrow keys pressed since the last tick.
    pub(crate) moves: Vec<(i8, i8)>,
    /// The slider that is dragged.
    pub(crate) sliding: Option<((ObjectRef, String), usize)>,
    pub(crate) close_asked: bool,
    /// Escape with none up: show the one it opens.
    pub(crate) open_asked: bool,
    /// A dead player's pointer may be taken: the map shows no death screen
    /// of Fio's.
    pub(crate) when_dead: bool,
}

impl GuiHand {
    /// Mouse motion while a Zoom screen is engaged (the tick applies it to
    /// the cursor instead of the view).
    pub fn add_cursor_motion(&mut self, dx: f64, dy: f64) {
        self.cursor_motion.0 += dx;
        self.cursor_motion.1 += dy;
    }

    /// Tab: leave the engaged Zoom screen (at the next tick).
    pub fn request_leave(&mut self) {
        if self.zoom.as_ref().is_some_and(|z| !z.leaving) {
            self.leave_asked = true;
        }
    }

    /// Whether a Zoom screen holds the player (engaged, or easing in or
    /// out), or a GUI on the screen has their pointer.
    pub fn holds_player(&self) -> bool {
        self.zoom.is_some() || self.pointer.is_some()
    }

    /// Whether a Zoom screen is engaged and taking presses.
    pub fn engaged(&self) -> bool {
        self.zoom.as_ref().is_some_and(|z| !z.leaving)
    }

    /// The use prompt's text while a Zoom screen, or a lock screen the
    /// player can open, is aimed at.
    pub fn prompt(&self) -> Option<&'static str> {
        self.prompt.filter(|_| self.zoom.is_none())
    }

    /// `published_focus()` at the session clock `now`.
    pub fn published_focus(&self, now: f64) -> Option<Published> {
        let f = self.focus.as_ref()?;
        let pressed = now < self.pressed_until
            && self.pressed_hit.as_ref() == Some(&(f.carrier, f.face.clone(), f.hit));
        Some(Published {
            carrier: f.carrier,
            face: f.face.clone(),
            u: f.u,
            v: f.v,
            hit: f.hit,
            pressed,
        })
    }

    /// The camera while a Zoom screen holds the player: `eye` (the player's
    /// render eye) eased toward the pose; `frac` the unspent fraction of a
    /// tick. `None` when no Zoom screen holds the player.
    pub fn camera(&self, eye: Eye, frac: f64) -> Option<Eye> {
        let z = self.zoom.as_ref()?;
        let b = z.prev_blend + (z.blend - z.prev_blend) * frac.clamp(0.0, 1.0);
        Some(blend_eye(eye, z.pose, smoothstep(b)))
    }
}

/// The GUI faces of one session.
pub struct GuiRuntime {
    /// `brushes()`: brushes and Props holding layouts, and the world's
    /// `brush_epoch` and `thing_epoch` they were found at.
    carriers: Vec<ObjectRef>,
    carriers_at: Option<(u64, u64)>,
    /// Moves when they are others.
    carriers_stamp: u64,
    /// Where each stands, in their order, as of that stamp.
    stands: Vec<Stand>,
    stands_stamp: u64,
    /// Their places in that order by the cells they may be used from.
    reach: crate::reach::Reach,
    /// A brush carrier's place in that order by its slot, and a Prop's.
    brush_rows: FastMap<u32, u32>,
    thing_rows: FastMap<u32, u32>,
    /// What has been written to brushes since they were filed, and when the
    /// movers and the brushes with a body were last asked what had moved.
    cursor: Option<Cursor>,
    movers_at: Option<u64>,
    bodies_at: Option<u64>,
    /// Scratch: those that moved.
    told: Vec<Handle>,
    /// Scratch: those a look may reach.
    near: Vec<ObjectRef>,
    screens: ModelScreens,
    assets: crate::assets::Assets,
    /// `board_carriers()`, with the stamp of those they were found among.
    board_carriers: Vec<ObjectRef>,
    board_key: u64,
    /// `_boards`: each split-flap board's motion, by carrier, face and
    /// element.
    boards: HashMap<(ObjectRef, String, usize), Board>,
    /// The GUIs shown on the players' screens.
    pub on_screen: crate::gui_on_screen::OnScreen,
}

/// Where a GUI carrier stands, and how far from there its screens may be:
/// what every look asks of a carrier, so that its record is opened only
/// when it was written to.
#[derive(Clone, Copy, Debug, Default)]
struct Stand {
    /// A brush's own middle; a Prop's is the World's column.
    centre: V3,
    slack: f64,
    /// A brush something may move: its place is asked each time.
    moves: bool,
}

impl Stand {
    fn read(scene: &Scene<'_>, carrier: ObjectRef) -> Stand {
        let mut stand = Stand {
            centre: [0.0; 3],
            slack: THING_SCREEN_SLACK,
            moves: false,
        };
        if let ObjectRef::Brush(h) = carrier {
            if let Some(r) = scene.world.brushes.row(h) {
                let rec = &scene.world.brushes.records[r];
                let b = placement::authored_box(rec, scene.solver);
                stand.centre = [b[0], b[1], b[2]];
                stand.slack = (b[3] * b[3] + b[4] * b[4] + b[5] * b[5]).sqrt();
                stand.moves = placement::is_dynamic(rec);
            }
        }
        stand
    }
}

impl GuiRuntime {
    pub fn new(root: &Path) -> Self {
        GuiRuntime {
            carriers: Vec::new(),
            carriers_at: None,
            carriers_stamp: 0,
            stands: Vec::new(),
            stands_stamp: 0,
            reach: Default::default(),
            brush_rows: FastMap::default(),
            thing_rows: FastMap::default(),
            cursor: None,
            movers_at: None,
            bodies_at: None,
            told: Vec::new(),
            near: Vec::new(),
            screens: ModelScreens::default(),
            assets: crate::assets::Assets::new(root),
            board_carriers: Vec::new(),
            board_key: 0,
            boards: HashMap::new(),
            on_screen: Default::default(),
        }
    }

    /// `_tick_boards()`: follow every split-flap board, and clatter while
    /// its flaps fall.
    pub fn tick_boards(&mut self, cx: &mut Cx<'_>) {
        let key = {
            self.carriers(cx.world);
            self.carriers_stamp
        };
        if self.board_key != key {
            self.board_key = key;
            let has = |c: &ObjectRef| {
                let held = Self::record(cx.world, *c).and_then(gui::layouts);
                held.into_iter()
                    .flat_map(Map::values)
                    .filter_map(Value::as_object)
                    .any(|l| gui::elements(l).iter().any(is_board))
            };
            self.board_carriers = self.carriers.iter().copied().filter(has).collect();
        }
        if self.board_carriers.is_empty() {
            self.boards.clear();
            return;
        }
        let mut bursts = Vec::new();
        for &carrier in &self.board_carriers {
            let Some(rec) = Self::record(cx.world, carrier) else {
                continue;
            };
            let id = match carrier {
                ObjectRef::Brush(h) => cx.world.brushes.row(h).map(|r| &*cx.world.brushes.ids[r]),
                ObjectRef::Thing(h) => cx.world.things.row(h).map(|r| &*cx.world.things.ids[r]),
            };
            for (face, layout) in gui::layouts(rec).into_iter().flat_map(Map::iter) {
                let Some(layout) = layout.as_object().filter(|l| layout_on(l)) else {
                    continue;
                };
                for (index, e) in gui::elements(layout).iter().enumerate() {
                    let Some(e) = Some(e).filter(|e| is_board(e)).and_then(Value::as_object) else {
                        continue;
                    };
                    let (rows, cols, align, rate) = splitflap::board_shape(e);
                    let text = e
                        .get("text")
                        .map(fio_geometry::py::py_str)
                        .unwrap_or_default();
                    // Only a text with a {binding} reads the stores.
                    let text = if text.contains('{') {
                        cx.with_lookup(|inner| {
                            let lk = gui::LayoutLookup { layout, inner };
                            gui::format_text(&text, Some(&lk))
                        })
                    } else {
                        text
                    };
                    let cells = splitflap::board_cells(&text, rows, cols, &align);
                    let key = (carrier, face.to_string(), index);
                    let Some(board) = self.boards.get_mut(&key) else {
                        self.boards.insert(key, Board::new(cells, cx.now));
                        continue;
                    };
                    let name = splitflap::board_key(id.unwrap_or(""), face, index);
                    if let Some(burst) = board.tick(e, cells, rate, &name, cx.now) {
                        let (u, v) = splitflap::centre(layout, e);
                        bursts.push((carrier, face.to_string(), u, v, burst));
                    }
                }
            }
        }
        for (carrier, face, u, v, (file, volume)) in bursts {
            use crate::sounds::{Play, SoundRequest};
            // (On the screen, it is heard as the player's own.)
            let flat = Self::layout(cx.world, carrier, &face)
                .is_some_and(crate::gui_on_screen::is_on_screen);
            let frame = if flat {
                None
            } else {
                let scene = cx.scene();
                self.frame(&scene, carrier, &face)
            };
            let mut play = Play::new(file, volume);
            if let Some(f) = frame {
                play = play.at(f.point(u, v), Some(splitflap::SOUND_RADIUS));
            }
            cx.gameplay.state.sounds.push(SoundRequest::Play(play));
        }
    }

    /// The motion of the split-flap board that is element `index` of
    /// `carrier`'s `face` (`None` before its first tick).
    pub fn board(
        &self,
        carrier: ObjectRef,
        face: &str,
        index: usize,
    ) -> Option<&splitflap::BoardMotion> {
        self.boards
            .get(&(carrier, face.to_string(), index))
            .map(|b| &b.motion)
    }

    /// `brushes()`: the world's GUI carriers, found again when the world's
    /// structure changes.
    pub fn carriers(&mut self, world: &World) -> &[ObjectRef] {
        let at = (world.brush_epoch(), world.thing_epoch);
        if self.carriers_at != Some(at) {
            // Those that came and went, if things alone did.
            let before = self.carriers_at.filter(|before| before.0 == at.0);
            let passed = before.map(|before| world.things_since(before.1));
            let first = self.carriers_at.replace(at).is_none();
            let had = self.carriers.len();
            let t = &world.things;
            let carrier =
                |r: usize| gui::carries_layouts(&t.props[r]).then(|| ObjectRef::Thing(t.handle(r)));
            let others = if let Some(passed) = passed.flatten() {
                let (came, went): (Vec<_>, Vec<_>) = passed.into_iter().partition(|p| p.1);
                let gone = |c: &ObjectRef| went.iter().any(|p| *c == ObjectRef::Thing(p.0));
                self.carriers.retain(|c| !gone(c));
                let kept = self.carriers.len();
                let came = came.into_iter().filter_map(|p| t.row(p.0));
                self.carriers.extend(came.filter_map(carrier));
                kept != had || self.carriers.len() != kept
            } else {
                self.carriers.clear();
                for r in 0..world.brushes.len() {
                    if gui::carries_layouts(&world.brushes.records[r]) {
                        self.carriers
                            .push(ObjectRef::Brush(world.brushes.handle(r)));
                    }
                }
                self.carriers.extend((0..t.len()).filter_map(carrier));
                true
            };
            if first || others {
                self.carriers_stamp += 1;
                self.on_screen.follow(world, &self.carriers);
            }
        }
        &self.carriers
    }

    /// The model screens of a Prop's model.
    pub fn model_screens(&mut self, props: &Map) -> Arc<Vec<gui_models::Screen>> {
        let path = gui_models::model_path_of(props);
        if path.is_empty() {
            return Arc::new(Vec::new());
        }
        self.screens.get(&mut self.assets, &path)
    }

    /// `gui_faces(carrier)`: its faces (materials) that show a GUI.
    pub fn gui_faces(&mut self, world: &World, carrier: ObjectRef) -> Vec<String> {
        match carrier {
            ObjectRef::Brush(h) => world
                .brushes
                .record(h)
                .map(gui::brush_gui_faces)
                .unwrap_or_default(),
            ObjectRef::Thing(h) => {
                let Some(r) = world.things.row(h) else {
                    return Vec::new();
                };
                let props = &world.things.props[r];
                if gui::layouts(props).is_none() {
                    return Vec::new();
                }
                let screens = self.model_screens(props);
                gui_models::thing_gui_faces(props, &screens)
            }
        }
    }

    /// The carrier's record (a brush's) or properties (a Prop's).
    pub fn record(world: &World, carrier: ObjectRef) -> Option<&Map> {
        match carrier {
            ObjectRef::Brush(h) => world.brushes.record(h),
            ObjectRef::Thing(h) => world.things.row(h).map(|r| &world.things.props[r]),
        }
    }

    /// `face_frame(carrier, face, layout)` where it is now.
    pub fn frame(
        &mut self,
        scene: &Scene<'_>,
        carrier: ObjectRef,
        face: &str,
    ) -> Option<FaceFrame> {
        let world = scene.world;
        match carrier {
            ObjectRef::Brush(h) => {
                let rec = world.brushes.record(h)?;
                let runtime = scene.runtime(h);
                gui::brush_face_frame(
                    rec,
                    face,
                    gui::layout_for(rec, face),
                    scene.solver,
                    runtime.as_ref(),
                )
            }
            ObjectRef::Thing(h) => {
                let r = world.things.row(h)?;
                let props = &world.things.props[r];
                let screens = self.model_screens(props);
                let screen = screens.iter().find(|s| s.material == face)?;
                let turn = scene
                    .rotations
                    .items()
                    .iter()
                    .find(|i| i.handle == h)
                    .map(|i| i.turn())
                    .unwrap_or_default();
                let (basis, pos) =
                    gui_models::placement_of(props, world.things.pos[r].to_array(), turn);
                gui_models::screen_frame(screen, basis, pos, gui::layout_for(props, face))
            }
        }
    }

    /// `_may_reach(carrier, origin, reach)`, from its record: what
    /// [`Self::near`] is checked against.
    #[cfg(debug_assertions)]
    fn may_reach(scene: &Scene<'_>, carrier: ObjectRef, origin: V3, reach: f64) -> bool {
        let world = scene.world;
        let (centre, slack) = match carrier {
            ObjectRef::Thing(h) => {
                let Some(r) = world.things.row(h) else {
                    return false;
                };
                if world.things.hidden(r) {
                    return false;
                }
                (world.things.pos[r].to_array(), THING_SCREEN_SLACK)
            }
            ObjectRef::Brush(h) => {
                let Some(r) = world.brushes.row(h) else {
                    return false;
                };
                if world.brushes.hidden(r) {
                    return false;
                }
                let rec = &world.brushes.records[r];
                let b = placement::placed_box(rec, scene.solver, scene.runtime(h).as_ref());
                (
                    [b[0], b[1], b[2]],
                    (b[3] * b[3] + b[4] * b[4] + b[5] * b[5]).sqrt(),
                )
            }
        };
        let d = sub(centre, origin);
        let limit = reach + slack;
        dot(d, d) <= limit * limit
    }

    /// The carriers written or moved since the last call are filed where they
    /// are now: before a look ([`Self::near`]).
    fn file_moved(&mut self, cx: &mut Cx<'_>) {
        if self.carriers(cx.world).is_empty() {
            return;
        }
        let watch = &mut cx.gameplay.state.watch;
        watch.sync(cx.world);
        let mut told = std::mem::take(&mut self.told);
        let mut all = !watch.take(SCREEN, &mut told);
        let mut rows: Vec<u32> = Vec::new();
        let cursor = *self
            .cursor
            .get_or_insert_with(|| cx.world.subscribe_brushes(ALL));
        if !cx.world.brush_cursor_caught_up(cursor) {
            match cx.world.drain_brushes(cursor) {
                Drained::Rows(slots) => {
                    rows.extend(slots.iter().filter_map(|s| self.brush_rows.get(&s.0)))
                }
                Drained::Overflow => all = true,
            }
        }
        rows.extend(told.iter().filter_map(|h| self.thing_rows.get(&h.slot)));
        let table = &cx.gameplay.state.movers;
        all |= !table.take_moved_since(&mut self.movers_at, &mut told);
        let poses = &cx.physics.brush_poses;
        let asked = self.bodies_at.replace(poses.generation());
        match asked.and_then(|g| poses.moved_since(g)) {
            Some(moved) => told.extend(moved),
            None => all = true,
        }
        rows.extend(told.iter().filter_map(|h| self.brush_rows.get(&h.slot)));
        self.told = told;
        if self.stands_stamp != self.carriers_stamp {
            self.stands_stamp = self.carriers_stamp;
            all = true;
            self.reach = Default::default();
            self.brush_rows.clear();
            self.thing_rows.clear();
            self.stands.clear();
            for (i, &c) in (0..).zip(&self.carriers) {
                self.stands.push(Stand::default());
                match c {
                    ObjectRef::Brush(h) => self.brush_rows.insert(h.slot, i),
                    ObjectRef::Thing(h) => {
                        watch.add(SCREEN, h);
                        self.thing_rows.insert(h.slot, i)
                    }
                };
            }
        }
        if all {
            rows = (0..self.carriers.len() as u32).collect();
        }
        let scene = cx.scene();
        for i in rows {
            self.file(&scene, i);
        }
    }

    /// The carrier in place `i` is filed by where it is now.
    fn file(&mut self, scene: &Scene<'_>, i: u32) {
        let carrier = self.carriers[i as usize];
        let stand = Stand::read(scene, carrier);
        let at = match carrier {
            ObjectRef::Thing(h) => {
                let row = scene.world.things.row(h);
                row.map(|r| scene.world.things.pos[r].to_array())
            }
            ObjectRef::Brush(h) => {
                let placed = scene.runtime(h).filter(|_| stand.moves);
                placed.map(|p| p.centre)
            }
        };
        let at = at.unwrap_or(stand.centre);
        let half = gui::USE_REACH + stand.slack;
        self.reach.file(i, [at[0], at[2]], [half; 2]);
        self.stands[i as usize] = stand;
    }

    /// Stop: the World keeps nothing more for this.
    pub(crate) fn detach(&mut self, world: &mut World) {
        if let Some(c) = self.cursor.take() {
            world.unsubscribe_brushes(c);
        }
    }

    /// The carriers [`Self::may_reach`] says may be reached, in their order:
    /// a compare of the kept rows of those filed in the cell `origin` is in.
    /// (To be given back.)
    fn near(&mut self, scene: &Scene<'_>, origin: V3, reach: f64) -> Vec<ObjectRef> {
        debug_assert!(reach <= gui::USE_REACH, "they are filed for no more");
        let world = scene.world;
        let mut near = std::mem::take(&mut self.near);
        near.clear();
        let here = self.reach.at(origin[0], origin[2]);
        fio_prof::tally::rows(here.len());
        for &i in here {
            let carrier = self.carriers[i as usize];
            let stand = &self.stands[i as usize];
            let centre = match carrier {
                ObjectRef::Thing(h) => match world.things.row(h) {
                    Some(r) if !world.things.hidden(r) => world.things.pos[r].to_array(),
                    _ => continue,
                },
                ObjectRef::Brush(h) => match world.brushes.row(h) {
                    Some(r) if !world.brushes.hidden(r) => {
                        let placed = scene.runtime(h).filter(|_| stand.moves);
                        placed.map_or(stand.centre, |p| p.centre)
                    }
                    _ => continue,
                },
            };
            let d = sub(centre, origin);
            let limit = reach + stand.slack;
            if dot(d, d) <= limit * limit {
                near.push(carrier);
            }
        }
        #[cfg(debug_assertions)]
        fio_prof::tally::aside(|| {
            let may = |c: &&ObjectRef| Self::may_reach(scene, **c, origin, reach);
            assert!(
                self.carriers.iter().filter(may).eq(&near),
                "a carrier moved untold"
            );
        });
        near
    }

    /// `_nearest(origin, direction, reach)`.
    pub fn nearest(&mut self, scene: &Scene<'_>, origin: V3, dir: V3, reach: f64) -> Option<Found> {
        let mut best: Option<Found> = None;
        let near = self.near(scene, origin, reach);
        for &carrier in &near {
            for face in self.gui_faces(scene.world, carrier) {
                let on = Self::record(scene.world, carrier)
                    .and_then(|r| gui::layout_for(r, &face))
                    .is_some_and(|l| layout_on(l) && !crate::gui_on_screen::is_on_screen(l));
                if !on {
                    continue;
                }
                let Some(frame) = self.frame(scene, carrier, &face) else {
                    continue;
                };
                let Some((t, u, v)) = frame.ray_uv(origin, dir, Some(reach)) else {
                    continue;
                };
                if best.as_ref().map_or(true, |b| t < b.t) {
                    best = Some(Found {
                        carrier,
                        face,
                        t,
                        u,
                        v,
                    });
                }
            }
        }
        self.near = near;
        let best = best?;
        if blocked(scene, Some(best.carrier), origin, dir, best.t) {
            return None;
        }
        Some(best)
    }

    /// `_through_portal(origin, direction, reach, nearer_than)`.
    fn through_portal(
        &mut self,
        scene: &Scene<'_>,
        origin: V3,
        dir: V3,
        reach: f64,
        nearer_than: Option<f64>,
    ) -> Option<Found> {
        let mut best: Option<Found> = None;
        for (portal, target) in scene.portals.open_pairs() {
            let normal = portal.basis[2];
            let denom = dot(dir, normal);
            let ahead = dot(sub(origin, portal.pos), normal);
            if denom >= -1e-9 || ahead <= 0.0 {
                continue;
            }
            let t = ahead / -denom;
            if t > reach || nearer_than.is_some_and(|n| t >= n) {
                continue;
            }
            let hit = add(origin, mul(dir, t));
            if !crate::portals::contains_point(
                portal.pos,
                &portal.basis,
                portal.width,
                portal.height,
                hit,
                0.01,
            ) {
                continue;
            }
            if blocked(scene, None, origin, dir, t) {
                continue;
            }
            let out_origin = crate::portals::map_point(
                portal.pos,
                &portal.basis,
                target.pos,
                &target.basis,
                hit,
            );
            let out_dir = crate::portals::map_direction(&portal.basis, &target.basis, dir);
            let length = norm(out_dir);
            if length <= 1e-9 {
                continue;
            }
            let Some(found) =
                self.nearest(scene, out_origin, mul(out_dir, 1.0 / length), reach - t)
            else {
                continue;
            };
            let total = t + found.t;
            if best.as_ref().map_or(true, |b| total < b.t) {
                best = Some(Found { t: total, ..found });
            }
        }
        best
    }

    /// `find_focus()` along the ray `origin`, `dir` (the player's `_aim()`).
    pub fn find_focus(&mut self, scene: &Scene<'_>, origin: V3, dir: V3) -> Option<Found> {
        if self.carriers(scene.world).is_empty() {
            return None;
        }
        let direct = self.nearest(scene, origin, dir, gui::USE_REACH);
        let through = self.through_portal(
            scene,
            origin,
            dir,
            gui::USE_REACH,
            direct.as_ref().map(|d| d.t),
        );
        through.or(direct)
    }

    /// The layout of `carrier`'s `face` now.
    fn layout<'w>(world: &'w World, carrier: ObjectRef, face: &str) -> Option<&'w Map> {
        Self::record(world, carrier).and_then(|r| gui::layout_for(r, face))
    }

    /// `_announce(previous, current)`.
    pub(crate) fn announce(cx: &mut Cx<'_>, previous: Option<&Focus>, current: Option<&Focus>) {
        let before = previous.map(|f| (f.carrier, f.face.clone()));
        let after = current.map(|f| (f.carrier, f.face.clone()));
        if before.is_some() && before == after {
            return;
        }
        if let Some((c, _)) = before {
            cx.fire(c, ON_BLUR, None);
        }
        if let Some((c, _)) = after {
            cx.fire(c, ON_FOCUS, None);
        }
    }

    /// `_beep_on_new_button(previous, current)`: a gentle beep as the
    /// cursor comes onto a usable button -- one it was not on the tick
    /// before (a greyed-out button stays silent; a list row never beeps).
    pub(crate) fn beep_on_new_button(
        cx: &mut Cx<'_>,
        previous: Option<&Focus>,
        current: Option<&Focus>,
    ) {
        let Some(cur) = current else { return };
        let Some(hit) = cur.hit else { return };
        if hit.1 >= 0 {
            return;
        }
        if let Some(p) = previous {
            if p.carrier == cur.carrier && p.face == cur.face && p.hit.is_some_and(|h| h.0 == hit.0)
            {
                return;
            }
        }
        let Some(layout) = Self::layout(cx.world, cur.carrier, &cur.face).cloned() else {
            return;
        };
        let Some(item) = gui::elements(&layout).get(hit.0).and_then(Value::as_object) else {
            return;
        };
        if item.get("type").and_then(Value::as_str) != Some("button") {
            return;
        }
        let enabled = cx.with_lookup(|lk| {
            let lk = gui::LayoutLookup {
                layout: &layout,
                inner: lk,
            };
            gui::element_enabled(item, Some(&lk))
        });
        if enabled {
            use crate::sounds::{Play, SoundRequest, GUI_BEEP_SOUND, GUI_BEEP_VOLUME};
            cx.gameplay.state.sounds.push(SoundRequest::Play(Play::new(
                GUI_BEEP_SOUND,
                GUI_BEEP_VOLUME,
            )));
        }
    }

    /// `tick(use_pressed)`: aim, hover, press, and the Zoom screen; returns
    /// whether the use key was the screen's (and so not the doors').
    pub fn tick(&mut self, cx: &mut Cx<'_>, use_pressed: bool) -> bool {
        self.carriers(cx.world);
        if let Some(taken) = crate::gui_on_screen::tick_pointer(self, cx, use_pressed) {
            return taken;
        }
        if cx.players.gui.zoom.is_some() {
            return self.tick_zoom(cx, use_pressed);
        }
        cx.players.gui.leave_asked = false;
        cx.players.gui.cursor_motion = (0.0, 0.0);
        let (o, d) = crate::combat::aim(&cx.players.body);
        let origin = [o.x as f64, o.y as f64, o.z as f64];
        let dir = [d.x as f64, d.y as f64, d.z as f64];
        self.file_moved(cx);
        let found = {
            let scene = cx.scene();
            self.find_focus(&scene, origin, dir)
        };
        let previous = cx.players.gui.focus.take();
        cx.players.gui.prompt = None;
        let mut aimed_zoom: Option<Found> = None;
        let mut aimed_lock: Option<(Found, bool)> = None;
        if let Some(f) = found {
            let layout = Self::layout(cx.world, f.carrier, &f.face).cloned();
            match layout {
                Some(l) if gui::key_needed(&l).is_some() && gui::full_image(&l).is_none() => {
                    let has = gui::key_needed(&l).is_some_and(|k| cx.players.keys.contains(&k));
                    cx.players.gui.prompt = has.then_some(UNLOCK_PROMPT);
                    aimed_lock = Some((f, has));
                }
                Some(l) if gui::zoom_of(&l) => {
                    cx.players.gui.prompt = Some(ZOOM_PROMPT);
                    aimed_zoom = Some(f);
                }
                Some(l) => {
                    let hit = cx.with_lookup(|lk| gui::element_at(&l, f.u, f.v, lk));
                    cx.players.gui.focus = Some(Focus {
                        carrier: f.carrier,
                        face: f.face,
                        u: f.u,
                        v: f.v,
                        hit,
                    });
                }
                None => {}
            }
        }
        let current = cx.players.gui.focus.clone();
        Self::announce(cx, previous.as_ref(), current.as_ref());
        Self::beep_on_new_button(cx, previous.as_ref(), current.as_ref());
        if use_pressed {
            if cx.players.gui.focus.is_some() {
                self.press(cx);
                return true;
            }
            if let Some((f, has)) = aimed_lock {
                if has {
                    self.unlock(cx, &f);
                } else {
                    cx.fire(f.carrier, "OnLockedUse", None);
                }
                return true;
            }
            if let Some(f) = aimed_zoom {
                self.engage(cx, f);
                return true;
            }
        }
        false
    }

    /// The player's key opens the lock screen `found`.
    fn unlock(&mut self, cx: &mut Cx<'_>, found: &Found) {
        let Some(mut layout) = Self::layout(cx.world, found.carrier, &found.face).cloned() else {
            return;
        };
        layout.insert(gui::NEEDS_KEY, Value::Bool(false));
        cx.write_layout(found.carrier, &found.face, layout);
        cx.players.gui.prompt = None;
        use crate::sounds::{Play, SoundRequest, GUI_BEEP_SOUND, GUI_BEEP_VOLUME};
        cx.gameplay.state.sounds.push(SoundRequest::Play(Play::new(
            GUI_BEEP_SOUND,
            GUI_BEEP_VOLUME,
        )));
        cx.fire(found.carrier, "OnUnlocked", None);
    }

    /// Engage the Zoom screen `found`: the pose, the cursor where the
    /// player aimed, `OnGuiFocus`.
    fn engage(&mut self, cx: &mut Cx<'_>, found: Found) {
        let frame = {
            let scene = cx.scene();
            self.frame(&scene, found.carrier, &found.face)
        };
        let Some(frame) = frame else {
            return;
        };
        let distance = fit_distance(&frame, &cx.players.gui.view);
        let pose = pose_for(&frame, distance);
        cx.players.gui.prompt = None;
        cx.players.gui.zoom = Some(Zoom {
            carrier: found.carrier,
            face: found.face.clone(),
            distance,
            frame,
            pose,
            blend: 0.0,
            prev_blend: 0.0,
            leaving: false,
            cursor: (found.u, found.v),
        });
        cx.players.gui.leave_asked = false;
        cx.players.gui.cursor_motion = (0.0, 0.0);
        let layout = Self::layout(cx.world, found.carrier, &found.face)
            .cloned()
            .unwrap_or_default();
        let hit = cx.with_lookup(|lk| gui::element_at(&layout, found.u, found.v, lk));
        cx.players.gui.focus = Some(Focus {
            carrier: found.carrier,
            face: found.face,
            u: found.u,
            v: found.v,
            hit,
        });
        let current = cx.players.gui.focus.clone();
        Self::announce(cx, None, current.as_ref());
    }

    /// Whether the engaged screen can still be used: its carrier is there
    /// and shown, its layout there and on, its frame worked out.
    fn usable(&mut self, cx: &Cx<'_>) -> Option<FaceFrame> {
        let z = cx.players.gui.zoom.as_ref()?;
        let (carrier, face) = (z.carrier, z.face.clone());
        let rec = Self::record(cx.world, carrier)?;
        if cx.world.is_hidden(carrier) {
            return None;
        }
        if !gui::layout_for(rec, &face).is_some_and(layout_on) {
            return None;
        }
        if !self.gui_faces(cx.world, carrier).contains(&face) {
            return None;
        }
        let scene = cx.scene();
        self.frame(&scene, carrier, &face)
    }

    /// Start leaving the Zoom screen now: `OnGuiBlur`, the camera eases
    /// back.
    pub fn leave(&mut self, cx: &mut Cx<'_>) {
        let Some(z) = cx.players.gui.zoom.as_mut() else {
            return;
        };
        if z.leaving {
            return;
        }
        z.leaving = true;
        cx.players.gui.leave_asked = false;
        let previous = cx.players.gui.focus.take();
        Self::announce(cx, previous.as_ref(), None);
    }

    /// A cinematic, death or the level-complete screen took the player:
    /// the Zoom screen is left at once (`OnGuiBlur` if it was engaged), and
    /// so is the pointer of a GUI on the screen.
    pub fn drop_zoom(&mut self, cx: &mut Cx<'_>) {
        if cx.players.gui.zoom.is_some() {
            self.leave(cx);
            cx.players.gui.zoom = None;
        }
        if cx.players.gui.pointer.take().is_some() {
            let previous = cx.players.gui.focus.take();
            Self::announce(cx, previous.as_ref(), None);
        }
        cx.players.gui.prompt = None;
    }

    fn tick_zoom(&mut self, cx: &mut Cx<'_>, use_pressed: bool) -> bool {
        let step = crate::TICK_DT / ZOOM_EASE;
        let leaving = cx.players.gui.zoom.as_ref().is_some_and(|z| z.leaving);
        if !leaving {
            match self.usable(cx) {
                Some(frame) if !cx.players.gui.leave_asked => {
                    let z = cx.players.gui.zoom.as_mut().expect("zoom");
                    z.pose = pose_for(&frame, z.distance);
                    z.frame = frame;
                }
                _ => self.leave(cx),
            }
        }
        let hand = &mut cx.players.me().gui;
        let motion = std::mem::take(&mut hand.cursor_motion);
        let z = hand.zoom.as_mut().expect("zoom");
        z.prev_blend = z.blend;
        if z.leaving {
            z.blend -= step;
            if z.blend <= 0.0 {
                hand.zoom = None;
            }
            return use_pressed;
        }
        z.blend = (z.blend + step).min(1.0);
        // The cursor follows the mouse at the rate the screen moves on the
        // view: a pixel of motion is a pixel across the screen's picture.
        let (du, dv) = cursor_step(&z.frame, &z.pose, z.distance, &hand.view, motion);
        z.cursor.0 = (z.cursor.0 + du).clamp(0.0, 1.0);
        z.cursor.1 = (z.cursor.1 + dv).clamp(0.0, 1.0);
        let (carrier, face, (u, v)) = (z.carrier, z.face.clone(), z.cursor);
        let layout = Self::layout(cx.world, carrier, &face)
            .cloned()
            .unwrap_or_default();
        let hit = cx.with_lookup(|lk| gui::element_at(&layout, u, v, lk));
        cx.players.gui.focus = Some(Focus {
            carrier,
            face,
            u,
            v,
            hit,
        });
        if use_pressed {
            self.press(cx);
            return true;
        }
        false
    }

    /// `press()`: press what the cursor is on, if a screen is focused;
    /// returns whether one was (the press is then the screen's).
    pub fn press(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(f) = cx.players.gui.focus.clone() else {
            return false;
        };
        cx.players.gui.pressed_until = cx.now + PRESS_SHOW;
        cx.players.gui.pressed_hit = Some((f.carrier, f.face.clone(), f.hit));
        let Some((index, row)) = f.hit else {
            return true;
        };
        let Some(mut layout) = Self::layout(cx.world, f.carrier, &f.face).cloned() else {
            return true;
        };
        if gui::elements(&layout)
            .get(index)
            .and_then(Value::as_object)
            .is_some_and(gui::is_slider)
        {
            let face = (f.carrier, f.face);
            self.slide(cx, &face, index, crate::gui_on_screen::Slide::To(f.u, f.v));
            cx.players.gui.sliding = Some((face, index));
            return true;
        }
        let before = layout.clone();
        let option = gui::elements(&layout)
            .get(index)
            .and_then(|e| e.get(gui::OPTION));
        let option = option
            .and_then(Value::as_str)
            .filter(|o| !o.trim().is_empty())
            .map(String::from);
        let fired = cx.with_lookup(|lk| gui::press_element(&mut layout, index, row, lk));
        if let Some(option) = option.filter(|_| !fired.is_empty()) {
            cx.players.gui.options_pressed.push(option);
        }
        if layout != before {
            cx.write_layout(f.carrier, &f.face, layout);
        }
        for (output, value) in fired {
            if !output.is_empty() {
                cx.fire(f.carrier, &output, value.as_deref());
            }
        }
        true
    }
}

impl GuiRuntime {
    /// The slider `index` of `face` is set, and says so.
    pub(crate) fn slide(
        &mut self,
        cx: &mut Cx<'_>,
        face: &(ObjectRef, String),
        index: usize,
        to: crate::gui_on_screen::Slide,
    ) {
        use crate::gui_on_screen::Slide;
        let Some(mut layout) = Self::layout(cx.world, face.0, &face.1).cloned() else {
            return;
        };
        let (w, h) = gui::canvas_size(&layout);
        let fired = cx.with_lookup(|lk| {
            let Some((full, now)) = gui::slider_now(&layout, index, lk) else {
                return Vec::new();
            };
            let Some(e) = gui::elements(&layout)[index].as_object() else {
                return Vec::new();
            };
            let value = match to {
                Slide::To(u, v) => gui::slider_value(e, full, u * w as f64, v * h as f64),
                Slide::By(steps) => {
                    // (With no step of its own: a twentieth of it.)
                    let step = gui::number(e.get(gui::STEP), 1.0, Some(0.0), None);
                    let step = if step > 0.0 { step } else { full / 20.0 };
                    (now + steps * step).clamp(0.0, full)
                }
            };
            gui::set_slider(&mut layout, index, value, lk)
        });
        // A setting of the player's own: only that changes.
        let option = gui::elements(&layout)[index].get(gui::OPTION);
        let option = option.and_then(Value::as_str).map(str::trim);
        if let (Some(option), Some((_, Some(value)))) =
            (option.filter(|o| !o.is_empty()), fired.first())
        {
            let asked = format!("{option} {value}");
            cx.players.gui.options_pressed.push(asked);
            return;
        }
        if fired.is_empty() {
            return;
        }
        cx.write_layout(face.0, &face.1, layout);
        for (output, value) in fired.into_iter().filter(|f| !f.0.is_empty()) {
            cx.fire(face.0, &output, value.as_deref());
        }
    }
}

/// `eye` moved toward `pose` by `s` (0..1), the turn the short way round.
pub fn blend_eye(eye: Eye, pose: Eye, s: f64) -> Eye {
    let tau = std::f64::consts::TAU;
    let mut turn = (pose.angle - eye.angle).rem_euclid(tau);
    if turn > std::f64::consts::PI {
        turn -= tau;
    }
    Eye {
        pos: add(eye.pos, mul(sub(pose.pos, eye.pos), s)),
        angle: eye.angle + turn * s,
        pitch: eye.pitch + (pose.pitch - eye.pitch) * s,
        // (The tween runs on angle and pitch: from a rolled view it
        // starts level.)
        basis: None,
    }
}

/// How far in front of `frame` the camera must be for the whole GUI to fit
/// the view with [`ZOOM_MARGIN`] round it.
pub fn fit_distance(frame: &FaceFrame, view: &ViewShape) -> f64 {
    let half = det::tan(view.fov_y * 0.5).max(1e-6);
    let aspect = view.aspect.max(1e-6);
    let (w, h) = (
        frame.width * ZOOM_MARGIN * 0.5,
        frame.height * ZOOM_MARGIN * 0.5,
    );
    (h / half).max(w / (half * aspect))
}

/// The camera square on to `frame` at `distance`, looking at its centre.
pub fn pose_for(frame: &FaceFrame, distance: f64) -> Eye {
    let centre = frame.centre();
    let look = mul(frame.normal, -1.0);
    let pitch = det::asin(look[1].clamp(-1.0, 1.0)).clamp(-ZOOM_PITCH_LIMIT, ZOOM_PITCH_LIMIT);
    let angle = if look[0].abs() < 1e-9 && look[2].abs() < 1e-9 {
        // Straight down or up: face along the GUI's up (minus `down`).
        let up = mul(frame.down, -1.0);
        let up = if look[1] < 0.0 { up } else { mul(up, -1.0) };
        det::atan2(up[0], up[2])
    } else {
        det::atan2(look[0], look[2])
    };
    // Held off the pole, the camera still looks at the centre.
    let dir = [
        det::sin(angle) * det::cos(pitch),
        det::sin(pitch),
        det::cos(angle) * det::cos(pitch),
    ];
    Eye {
        pos: sub(centre, mul(dir, distance)),
        angle,
        pitch,
        basis: None,
    }
}

/// The view's right and down (world units per unit), as the app's camera
/// has them (`normalize(cross(dir, Y))`, `cross(right, dir)` is up).
pub fn view_axes(eye: &Eye) -> (V3, V3) {
    let dir = eye.dir();
    let r = cross(dir, [0.0, 1.0, 0.0]);
    let r = mul(r, 1.0 / norm(r).max(1e-12));
    let up = cross(r, dir);
    let up = mul(up, 1.0 / norm(up).max(1e-12));
    (r, mul(up, -1.0))
}

/// The cursor step `(du, dv)` for mouse motion `(dx, dy)` pixels with the
/// camera at `pose`, `distance` from `frame`.
pub fn cursor_step(
    frame: &FaceFrame,
    pose: &Eye,
    distance: f64,
    view: &ViewShape,
    motion: (f64, f64),
) -> (f64, f64) {
    if motion == (0.0, 0.0) {
        return (0.0, 0.0);
    }
    let per_px = 2.0 * distance * det::tan(view.fov_y * 0.5) / view.height_px.max(1.0);
    let (right, down) = view_axes(pose);
    let world = add(mul(right, motion.0 * per_px), mul(down, motion.1 * per_px));
    (
        dot(world, frame.right) / dot(frame.right, frame.right).max(1e-12),
        dot(world, frame.down) / dot(frame.down, frame.down).max(1e-12),
    )
}

/// `_blocked(brush, origin, direction, distance)`: whether a blocking
/// brush other than `carrier`, a curve's mesh or a Prop is nearer than
/// `distance` along the ray. A Prop's own collision is not in the way of
/// its screen. A physics Prop is in the way where it is now; Python asks
/// the box it had at Play start (`crate::combat`, "What stops a shot").
pub fn blocked(
    scene: &Scene<'_>,
    carrier: Option<ObjectRef>,
    origin: V3,
    dir: V3,
    distance: f64,
) -> bool {
    let world = scene.world;
    let store = &world.brushes;
    let own = match carrier {
        Some(ObjectRef::Brush(h)) => Some(h),
        _ => None,
    };
    let own_id = own
        .and_then(|h| store.record(h))
        .and_then(|r| r.get("id"))
        .filter(|v| v.truthy())
        .cloned();
    let limit = distance - 0.5;
    let read = |row| Along { row, filed: None };
    let along = scene
        .grid
        .brushes_along(world, scene.movers.generation(), origin, dir, distance)
        .unwrap_or_else(|| (0..store.len()).map(read).collect());
    for Along { row: r, filed } in along {
        let stops = |row| scene.grid.row_shots(row) & shots::RAY != 0;
        if store.hidden(r) || !filed.is_none_or(stops) {
            continue;
        }
        let h = store.handle(r);
        let rec = &store.records[r];
        if Some(h) == own || (own_id.is_some() && rec.get("id") == own_id.as_ref()) {
            continue;
        }
        if gui::carries_layouts(rec) && gui::brush_has_gui(rec) {
            continue;
        }
        if !crate::combat::blocks_hitscan(rec) {
            continue;
        }
        let b = placement::world_box(rec, scene.solver, scene.runtime(h).as_ref());
        let aabb = [
            b[0] - b[3],
            b[1] - b[4],
            b[2] - b[5],
            b[0] + b[3],
            b[1] + b[4],
            b[2] + b[5],
        ];
        let Some(dist) = crate::combat::intersect_ray_aabb(origin, dir, &aabb, distance) else {
            continue;
        };
        if dist >= limit {
            continue;
        }
        if !shape_hit_before(rec, origin, dir, limit) {
            continue;
        }
        return true;
    }
    let thing = match carrier {
        Some(ObjectRef::Thing(h)) => Some(h),
        _ => None,
    };
    let own_proxy = |h: Handle| {
        let i = fio_physics::grid::scenery_index(h);
        thing.is_some() && i.and_then(|i| scene.scenery.get(i)).copied() == thing
    };
    let near = |b: &[f64; 6]| {
        crate::combat::intersect_ray_aabb(origin, dir, b, distance).is_some_and(|d| d < limit)
    };
    if scene
        .grid
        .scenery_along(origin, dir, distance)
        .iter()
        .any(|&row| !own_proxy(scene.grid.handle(row)) && near(scene.grid.row_aabb(row)))
    {
        return true;
    }
    let past: Vec<Handle> = thing.into_iter().collect();
    if let Some(d) = scene
        .physics
        .stops_shot(world, origin, dir, distance, &past)
    {
        if d < limit {
            return true;
        }
    }
    for proxy in scene.meshes.there() {
        if own_proxy(proxy.source) {
            continue;
        }
        let (lo, hi) = proxy.bounds;
        let aabb = [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]];
        match crate::combat::intersect_ray_aabb(origin, dir, &aabb, distance) {
            Some(dist) if dist < limit => {}
            _ => continue,
        }
        if crate::combat::ray_mesh(&proxy.triangles, origin, dir, distance) < limit {
            return true;
        }
    }
    false
}

/// `_shape_hit_before(brush, origin, direction, distance)`.
pub fn shape_hit_before(rec: &Map, origin: V3, dir: V3, distance: f64) -> bool {
    let planes = match rec
        .get("geometry")
        .and_then(Value::as_object)
        .and_then(|g| g.get("planes"))
    {
        Some(Value::Array(p)) if !p.is_empty() => p,
        _ => return true,
    };
    let pos = rec.get("pos").and_then(Value::as_vec3).unwrap_or([0.0; 3]);
    let (mut near, mut far) = (0.0f64, distance);
    for plane in planes {
        let Some(p) = plane.as_object() else {
            return true;
        };
        let (Some(n), Some(d)) = (
            p.get("n").and_then(Value::as_vec3),
            p.get("d").and_then(gui::float_of),
        ) else {
            return true;
        };
        let offset = d + dot(n, pos);
        let denom = dot(n, dir);
        let outside = dot(n, origin) - offset;
        if denom.abs() < 1e-12 {
            if outside > 0.0 {
                return false;
            }
            continue;
        }
        let t = -outside / denom;
        if denom < 0.0 {
            near = near.max(t);
        } else {
            far = far.min(t);
        }
        if near > far {
            return false;
        }
    }
    true
}

// ---------------------------------------------------------------------------
// What each screen shows now, for the renderer
// ---------------------------------------------------------------------------

/// One GUI face as the renderer reads it: the layout's values filled in.
#[derive(Clone, Debug)]
pub struct FaceView {
    /// The carrier's revision the layout was read at.
    revision: u32,
    /// Whether its text or conditions read stores or entities (then it is
    /// resolved again every refresh).
    dynamic: bool,
    pub views: Arc<Vec<ElementView>>,
}

/// `[ElementView]` per GUI face, kept up to date by [`GuiViews::refresh`]:
/// a face is resolved again only when its carrier changed or its text
/// reads a value; `version` moves when any face's views changed.
#[derive(Default)]
pub struct GuiViews {
    pub faces: HashMap<(ObjectRef, String), FaceView>,
    pub version: u64,
}

pub(crate) fn reads_values(layout: &Map) -> bool {
    if !gui::layout_bindings(layout).is_empty() {
        return true;
    }
    gui::elements(layout).iter().any(|e| {
        e.as_object().is_some_and(|e| {
            gui::is_dice(e)
                || ["enabled_if", "visible_if"].iter().any(|k| {
                    e.get(*k)
                        .is_some_and(|v| v.as_str().is_some_and(|s| !s.trim().is_empty()))
                })
        })
    })
}

impl GuiViews {
    /// Resolve the faces `faces` (`(carrier, face)`) of `world` with
    /// `lookup`; faces not named are dropped.
    pub fn refresh(&mut self, world: &World, faces: &[(ObjectRef, String)], lookup: &dyn Lookup) {
        let mut changed = false;
        if self.faces.len() != faces.len() || faces.iter().any(|k| !self.faces.contains_key(k)) {
            let keep: std::collections::HashSet<&(ObjectRef, String)> = faces.iter().collect();
            let before = self.faces.len();
            self.faces.retain(|k, _| keep.contains(k));
            changed |= self.faces.len() != before;
        }
        for key in faces {
            let (carrier, face) = key;
            let revision = match *carrier {
                ObjectRef::Brush(h) => world.brushes.row(h).map(|r| world.brushes.revision[r]),
                ObjectRef::Thing(h) => world.things.row(h).map(|r| world.things.revision[r]),
            };
            let Some(revision) = revision else {
                continue;
            };
            // (The record is opened only for what may be another by now.)
            let held = self.faces.get(key);
            let stale = held.map_or(true, |f| f.revision != revision);
            if !stale && !held.is_some_and(|f| f.dynamic) {
                continue;
            }
            let Some(layout) =
                GuiRuntime::record(world, *carrier).and_then(|r| gui::layout_for(r, face))
            else {
                continue;
            };
            let views = gui::resolve(layout, lookup);
            match self.faces.get_mut(key) {
                Some(f) if !stale && *f.views == views => {}
                Some(f) => {
                    f.revision = revision;
                    f.dynamic = reads_values(layout);
                    f.views = Arc::new(views);
                    changed = true;
                }
                None => {
                    self.faces.insert(
                        key.clone(),
                        FaceView {
                            revision,
                            dynamic: reads_values(layout),
                            views: Arc::new(views),
                        },
                    );
                    changed = true;
                }
            }
        }
        if changed {
            self.version += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_xy() -> FaceFrame {
        // A 160 x 120 screen facing +z at z = 0, its top left at (-80, 60).
        gui::frame_from_parts(
            vec![
                [-80.0, 60.0, 0.0],
                [80.0, 60.0, 0.0],
                [80.0, -60.0, 0.0],
                [-80.0, -60.0, 0.0],
            ],
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            [-80.0, 60.0, 0.0],
            [160.0, 0.0, 0.0],
            [0.0, -120.0, 0.0],
            [0.0, 0.0, 1.0],
        )
    }

    #[test]
    fn the_zoom_pose_frames_the_screen_square_on() {
        let f = frame_xy();
        let view = ViewShape {
            aspect: 2.0,
            fov_y: std::f64::consts::FRAC_PI_2,
            height_px: 600.0,
        };
        let d = fit_distance(&f, &view);
        // Height decides: 120 * 1.08 / 2 / tan(45 deg) = 64.8; width needs
        // 160 * 1.08 / 2 / 2 = 43.2.
        assert!((d - 64.8).abs() < 1e-9, "{d}");
        let pose = pose_for(&f, d);
        assert!(
            (pose.pos[0]).abs() < 1e-9
                && (pose.pos[1]).abs() < 1e-9
                && (pose.pos[2] - 64.8).abs() < 1e-9
        );
        let dir = pose.dir();
        assert!((dir[2] + 1.0).abs() < 1e-9, "{dir:?}");
        // Looking down -z the view's right is the screen's right (+x) and
        // its down the screen's down.
        let (r, dn) = view_axes(&pose);
        assert!(
            (r[0] - 1.0).abs() < 1e-9 && (dn[1] + 1.0).abs() < 1e-9,
            "{r:?} {dn:?}"
        );
        // The whole view is 2 * 64.8 = 129.6 high over 600 px: 300 px right
        // is 64.8 units, 0.405 of the screen's width.
        let (du, dv) = cursor_step(&f, &pose, d, &view, (300.0, -150.0));
        assert!((du - 0.405).abs() < 1e-9, "{du}");
        assert!((dv + 32.4 / 120.0).abs() < 1e-9, "{dv}");
    }

    #[test]
    fn blending_turns_the_short_way() {
        let eye = Eye {
            pos: [0.0; 3],
            angle: 3.0,
            pitch: 0.0,
            basis: None,
        };
        let pose = Eye {
            pos: [10.0, 0.0, 0.0],
            angle: -3.0,
            pitch: 0.5,
            basis: None,
        };
        let half = blend_eye(eye, pose, 0.5);
        assert!((half.pos[0] - 5.0).abs() < 1e-12);
        // 3 -> -3 the short way is +0.283 through pi.
        let short = std::f64::consts::TAU - 6.0;
        assert!(
            (half.angle - (3.0 + short / 2.0)).abs() < 1e-12,
            "{}",
            half.angle
        );
        assert_eq!(blend_eye(eye, pose, 0.0), eye);
        assert!((smoothstep(0.5) - 0.5).abs() < 1e-12 && smoothstep(2.0) == 1.0);
    }

    #[test]
    fn a_floor_screen_is_seen_from_above_with_its_top_away() {
        // Facing up, the GUI's top toward +z (as `brush_face_frame` lays a
        // floor: right is -x).
        let f = gui::frame_from_parts(
            vec![[0.0; 3]; 3],
            vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            [50.0, 0.0, 50.0],
            [-100.0, 0.0, 0.0],
            [0.0, 0.0, -100.0],
            [0.0, 1.0, 0.0],
        );
        let pose = pose_for(&f, 100.0);
        assert!((pose.pitch + ZOOM_PITCH_LIMIT).abs() < 1e-12);
        // The camera faces along +z (the GUI's up) and still looks at the
        // centre.
        assert!(pose.angle.abs() < 1e-12, "{}", pose.angle);
        let dir = pose.dir();
        let back = add(pose.pos, mul(dir, 100.0));
        assert!(norm(sub(back, f.centre())) < 1e-9);
        // The view's right is the GUI's right.
        let (r, _) = view_axes(&pose);
        assert!((r[0] + 1.0).abs() < 1e-6, "{r:?}");
    }
}

/// The GUI in a Play session: a control panel like `maps/gui_control_test.json`'s
/// (its Door button toggles `Door_A`; focusing it opens `Door_B` and
/// leaving it closes `Door_B`, so the focus events can be seen).
#[cfg(test)]
mod play_tests {
    use super::*;
    use crate::input::TickInput;
    use crate::movers::{CLOSED, CLOSING, OPENING};
    use crate::session::{Held, PlaySession};

    fn world(zoom: bool) -> World {
        world_with(zoom, "")
    }

    /// [`world`] with the brushes `extra` (JSON objects, each followed by
    /// a comma) added.
    fn world_with(zoom: bool, extra: &str) -> World {
        let layout = format!(
            r#"{{"size":[512,384],"enabled":true,"zoom":{zoom},"elements":[
            {{"type":"text","name":"Title","rect":[0,0,512,52],"text":"CONTROL ROOM"}},
            {{"type":"button","name":"Portals","rect":[16,66,236,64],"text":"PORTALS","enabled":true}},
            {{"type":"button","name":"Door","rect":[16,300,236,64],"text":"DOOR","enabled":true}}]}}"#
        );
        let door = |name: &str, x: i32| {
            format!(
                r#"{{"id":"{name}","name":"{name}","pos":[{x},64,0],"size":[128,128,16],"is_door":true,"door_direction":"up","door_distance":100,"door_speed":100}}"#
            )
        };
        let doc = format!(
            r#"{{"version":5,"brushes":[
            {{"id":"floor","pos":[0,-8,0],"size":[4096,16,4096]}},
            {{"id":"panel","name":"Control_Panel","pos":[0,100,145.5],"size":[160,120,3],
              "textures":{{"north":"tools/gui.png","south":"default.png"}},
              "io_connections":[
                {{"output":"OnDoor","target":"Door_A","input":"Toggle","parameter":"","delay":0.0,"fire_once":false}},
                {{"output":"OnGuiFocus","target":"Door_B","input":"Open","parameter":"","delay":0.0,"fire_once":false}},
                {{"output":"OnGuiBlur","target":"Door_B","input":"Close","parameter":"","delay":0.0,"fire_once":false}}],
              "gui_faces":{{"north":{layout}}}}},
            {extra}{},{}],
            "things":[{{"type":"playerstart","pos":[0,48,230],"properties":{{"name":"PlayerStart","primary":true,"creation_index":0,"angle":0}}}}]}}"#,
            door("Door_A", -1000),
            door("Door_B", 1000)
        );
        World::from_level(&fio_json::parse(&doc).unwrap()).unwrap()
    }

    fn door(s: &PlaySession, w: &World, name: &str) -> u8 {
        let r = (0..w.brushes.len())
            .find(|&r| w.brushes.records[r].get("name").and_then(Value::as_str) == Some(name))
            .unwrap();
        let row = s
            .gameplay
            .state
            .movers
            .door_row(w.brushes.handle(r))
            .unwrap();
        s.gameplay.state.movers.doors[row].code
    }

    /// Point the player's view at `target`.
    fn aim_at(s: &mut PlaySession, target: V3) {
        let e = s.eye_now();
        let d = sub(target, e.pos);
        s.players.body.angle = det::atan2(d[0], d[2]);
        s.players.body.pitch = det::asin(d[1] / norm(d));
    }

    /// The middle of the Door button: rect [16, 300, 236, 64] of 512 x 384
    /// on the panel's north face (GUI (0, 0) at (-80, 160, 147), right
    /// (160, 0, 0), down (0, -120, 0)).
    const DOOR_BUTTON: V3 = [
        -80.0 + 134.0 / 512.0 * 160.0,
        160.0 - 332.0 / 384.0 * 120.0,
        147.0,
    ];

    fn step(s: &mut PlaySession, w: &mut World, input: TickInput) {
        s.step(w, &input);
    }

    fn use_key() -> TickInput {
        TickInput {
            use_key: true,
            ..Default::default()
        }
    }

    /// Whatever moves, writes, adds or takes away a screen, a look finds the
    /// ones in reach (debug builds compare each look with all the carriers).
    #[test]
    fn a_screen_that_moves_is_filed_where_it_is() {
        let layout = r#""gui_faces":{"south":{"size":[64,64],"enabled":true,"elements":[]}}"#;
        let more = format!(
            r#"{{"id":"lift","name":"lift","pos":[3000,60,60],"size":[80,80,8],"is_mover":true,"speed":600,"target_pos":[0,0,0],"distance":3000,"direction":[-1,0,0],{layout}}},
            {{"id":"box","name":"box","pos":[200,900,230],"size":[32,32,32],"is_physics":true,{layout}}},"#
        );
        let mut w = world_with(false, &more);
        let prop = format!(
            r#"{{"type":"prop","pos":[5000,40,0],"properties":{{"id":"p","name":"p",{layout}}}}}"#
        );
        let prop = fio_json::parse(&prop).unwrap();
        let prop = w.add_thing_record(prop.as_object().unwrap());
        let mut s = PlaySession::start(&mut w).unwrap();
        let panel = (0..w.brushes.len()).map(|r| w.brushes.handle(r));
        let panel = panel.clone().find(|&h| {
            let rec = w.brushes.record(h).unwrap();
            rec.get("id").and_then(Value::as_str) == Some("panel")
        });
        let panel = panel.unwrap();
        aim_at(&mut s, DOOR_BUTTON);
        let near = |s: &mut PlaySession, w: &World, o: ObjectRef| {
            let origin = s.eye_now().pos;
            s.gui.reach.at(origin[0], origin[2]);
            let at = s.gui.carriers(w).iter().position(|c| *c == o);
            let i = at.unwrap() as u32;
            s.gui.reach.at(origin[0], origin[2]).contains(&i)
        };
        let tick = |s: &mut PlaySession, w: &mut World| step(s, w, TickInput::default());
        tick(&mut s, &mut w);
        assert_eq!(s.gui.carriers(&w).len(), 4);
        assert!(s.players.gui.focus.is_some());
        assert!(near(&mut s, &w, ObjectRef::Brush(panel)));
        assert!(!near(&mut s, &w, ObjectRef::Thing(prop)));
        // A Prop is put beside the player, the panel far off by its record.
        w.set_thing_pos(prop, fio_math::DVec3::new(0.0, 60.0, 100.0));
        w.set_brush_field(panel, "pos", Value::vec3([4000.0, 100.0, 145.5]));
        tick(&mut s, &mut w);
        assert!(s.players.gui.focus.is_none());
        assert!(near(&mut s, &w, ObjectRef::Thing(prop)));
        assert!(!near(&mut s, &w, ObjectRef::Brush(panel)));
        w.set_brush_field(panel, "pos", Value::vec3([0.0, 100.0, 145.5]));
        tick(&mut s, &mut w);
        assert!(s.players.gui.focus.is_some());
        // The lift comes by and the box falls; the Prop goes.
        s.fire_input(&mut w, "lift", "Enable", "");
        for i in 0..300 {
            if i == 100 {
                w.remove_thing(prop);
            }
            tick(&mut s, &mut w);
        }
        assert_eq!(s.gui.carriers(&w).len(), 3);
        let place = |id: &str| {
            let mut all = (0..w.brushes.len()).map(|r| w.brushes.handle(r));
            let is = |h: &Handle| {
                w.brushes.record(*h).unwrap().get("id") == Some(&Value::Str(id.into()))
            };
            let h = all.find(is).unwrap();
            let bodies = &s.props.brush_poses;
            let table = &s.gameplay.state.movers;
            table.runtime(h).or_else(|| bodies.get(h)).unwrap().centre
        };
        assert!(
            (place("lift")[0] - 3000.0).abs() > 500.0,
            "{:?}",
            place("lift")
        );
        assert!(place("box")[1] < 800.0, "{:?}", place("box"));
        s.stop(&mut w);
    }

    #[test]
    fn a_lock_screen_opens_when_used_with_its_key() {
        for zoom in [false, true] {
            let mut w = world(zoom);
            let r = (0..w.brushes.len())
                .find(|&r| w.brushes.records[r].contains_key(gui::LAYOUTS_KEY))
                .unwrap();
            let h = w.brushes.handle(r);
            let layout = |w: &World| {
                gui::layout_for(w.brushes.record(h).unwrap(), "north")
                    .unwrap()
                    .clone()
            };
            let mut locked = layout(&w);
            locked.insert(gui::NEEDS_KEY, Value::Bool(true));
            locked.insert(gui::KEY_NAME, Value::Str("red_key".into()));
            w.brush_record_mut(h)
                .and_then(|r| r.get_mut(gui::LAYOUTS_KEY))
                .and_then(Value::as_object_mut)
                .unwrap()
                .insert("north", Value::Object(locked));
            let mut s = PlaySession::start(&mut w).unwrap();
            step(&mut s, &mut w, TickInput::default());
            aim_at(&mut s, DOOR_BUTTON);
            // Without its key, or with another, it stays locked.
            s.players.keys.insert("blue_key".into());
            for _ in 0..3 {
                step(&mut s, &mut w, use_key());
                step(&mut s, &mut w, TickInput::default());
                assert_eq!((s.players.gui.focus.clone(), s.gui_prompt()), (None, None));
                assert!(gui::key_needed(&layout(&w)).is_some() && !s.gui_holds_player());
            }
            assert_eq!(door(&s, &w, "Door_A"), CLOSED);
            // With it, a use opens it and presses nothing.
            s.players.keys.insert("red_key".into());
            step(&mut s, &mut w, TickInput::default());
            assert_eq!(s.gui_prompt(), Some(UNLOCK_PROMPT));
            step(&mut s, &mut w, use_key());
            assert_eq!(gui::key_needed(&layout(&w)), None);
            assert_eq!(door(&s, &w, "Door_A"), CLOSED);
            step(&mut s, &mut w, TickInput::default());
            // The next use works the screen.
            assert_eq!(s.gui_prompt(), zoom.then_some(ZOOM_PROMPT));
            step(&mut s, &mut w, use_key());
            assert_eq!(s.gui_holds_player(), zoom);
            assert_eq!(door(&s, &w, "Door_A") == OPENING, !zoom);
            s.stop(&mut w);
            assert_eq!(gui::key_needed(&layout(&w)).as_deref(), Some("red_key"));
        }
    }

    #[test]
    fn aiming_focuses_the_panel_and_use_presses_the_button_under_the_cursor() {
        let mut w = world(false);
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, TickInput::default());
        assert_eq!(s.players.gui.focus, None);
        aim_at(&mut s, DOOR_BUTTON);
        step(&mut s, &mut w, TickInput::default());
        let f = s.players.gui.focus.clone().expect("focused");
        // element_at(layout, u, v): the Door button, (2, -1).
        assert_eq!(f.hit, Some((2, -1)));
        assert!(
            (f.u - 134.0 / 512.0).abs() < 1e-3 && (f.v - 332.0 / 384.0).abs() < 1e-3,
            "{f:?}"
        );
        // OnGuiFocus opened Door_B; the use key has not been pressed.
        assert_eq!(
            (door(&s, &w, "Door_B"), door(&s, &w, "Door_A")),
            (OPENING, CLOSED)
        );
        assert_eq!(s.gui_prompt(), None);
        // Use presses the button: OnDoor toggles Door_A; it shows pressed.
        step(&mut s, &mut w, use_key());
        assert_eq!(door(&s, &w, "Door_A"), OPENING);
        assert!(s.gui_focus().unwrap().pressed);
        for _ in 0..12 {
            step(&mut s, &mut w, TickInput::default());
        }
        assert!(!s.gui_focus().unwrap().pressed);
        // (A door toggles only at rest: let it open.)
        for _ in 0..70 {
            step(&mut s, &mut w, TickInput::default());
        }
        // Fire presses it too (no shot): Door_A turns back.
        step(
            &mut s,
            &mut w,
            TickInput {
                shoot: true,
                ..Default::default()
            },
        );
        assert_eq!(door(&s, &w, "Door_A"), CLOSING);
        // Looking away blurs it: OnGuiBlur closes Door_B.
        s.players.body.angle += 1.5;
        step(&mut s, &mut w, TickInput::default());
        assert_eq!(s.players.gui.focus, None);
        assert_eq!(door(&s, &w, "Door_B"), CLOSING);
        s.stop(&mut w);
    }

    /// `maps/gui_control_test.json` as shipped (the player start moved up
    /// to the panel): every button on its control panel works. Each is
    /// aimed at and pressed with Use, and checked twice: in the World and
    /// the session, and in the panel's own status texts (what the player
    /// reads beside each button).
    #[test]
    fn every_button_of_gui_control_test_works() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../maps/gui_control_test.json");
        let mut doc = fio_json::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
        // Within reach of the panel, facing it.
        if let Some(Value::Array(things)) = doc.as_object_mut().and_then(|d| d.get_mut("things")) {
            for t in things.iter_mut().filter_map(Value::as_object_mut) {
                if t.get("type").and_then(Value::as_str) == Some("playerstart") {
                    t.insert(
                        "pos",
                        Value::from(vec![
                            Value::from(0.0),
                            Value::from(32.0),
                            Value::from(230.0),
                        ]),
                    );
                }
            }
        }
        let mut w = World::from_level(&doc).unwrap();
        let things_before = w.things.len();
        let authored = (w.brushes.records.clone(), w.things.props.clone());
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, TickInput::default());

        let panel = (0..w.brushes.len())
            .find(|&r| {
                w.brushes.records[r].get("name").and_then(Value::as_str) == Some("Control_Panel")
            })
            .map(|r| ObjectRef::Brush(w.brushes.handle(r)))
            .unwrap();
        // The panel's north face: GUI (0, 0) at (-80, 100, 147), 160 x 120
        // world units for its 512 x 384.
        let centre = |x: f64, y: f64, wd: f64, h: f64| -> V3 {
            [
                -80.0 + (x + wd / 2.0) / 512.0 * 160.0,
                100.0 - (y + h / 2.0) / 384.0 * 120.0,
                147.0,
            ]
        };
        let portals = centre(16.0, 66.0, 236.0, 64.0);
        let spawn = centre(16.0, 144.0, 236.0, 64.0);
        let gravity = centre(16.0, 222.0, 236.0, 64.0);
        let door_button = centre(16.0, 300.0, 236.0, 64.0);
        // Elements: 1 Portals, 2 Spawn, 3 Gravity, 4 Door, 5 OPEN, 6 CLOSED,
        // 7 spawned / max, 8 PULL ..., 9 the door's state.
        let views = |s: &mut PlaySession, w: &World| -> Vec<gui::ElementView> {
            let v = s.refresh_gui_views(w);
            v.faces[&(panel, "north".to_string())]
                .views
                .as_ref()
                .clone()
        };
        let press = |s: &mut PlaySession, w: &mut World, at: V3, name: &str| {
            aim_at(s, at);
            step(s, w, TickInput::default());
            let f = s
                .players
                .gui
                .focus
                .clone()
                .unwrap_or_else(|| panic!("{name}: the panel is not focused"));
            assert_eq!(f.carrier, panel, "{name}: the control panel is focused");
            let ObjectRef::Brush(h) = panel else {
                unreachable!()
            };
            let layout =
                gui::layout_for(&w.brushes.records[w.brushes.row(h).unwrap()], "north").unwrap();
            let hit = f
                .hit
                .unwrap_or_else(|| panic!("{name}: no element under the cursor"));
            let el = gui::elements(layout)[hit.0].as_object().unwrap();
            assert_eq!(gui::name_of(el), name, "the cursor is on {name}");
            step(s, w, use_key());
            for _ in 0..5 {
                step(s, w, TickInput::default());
            }
        };

        let v = views(&mut s, &w);
        assert!(
            v[1..5].iter().all(|e| e.shown && e.enabled),
            "all four buttons enabled"
        );
        assert_eq!((v[5].shown, v[6].shown), (false, true), "portals CLOSED");
        assert_eq!(v[7].text, "0 / 3");
        assert_eq!(v[8].text, "PULL down");
        assert_eq!(v[9].text, "closed");

        // PORTALS: Portal_A toggles open (and back).
        press(&mut s, &mut w, portals, "Portals");
        let v = views(&mut s, &w);
        assert_eq!((v[5].shown, v[6].shown), (true, false), "portals OPEN");
        let open: Vec<bool> = (0..w.things.len())
            .filter(|&r| &*w.things.kind[r] == "portal")
            .map(|r| crate::portals::is_active(&w.things.props[r]))
            .collect();
        assert!(
            open.len() == 2 && open.iter().all(|&a| a),
            "both linked portals open: {open:?}"
        );
        press(&mut s, &mut w, portals, "Portals");
        let v = views(&mut s, &w);
        assert_eq!(
            (v[5].shown, v[6].shown),
            (false, true),
            "portals CLOSED again"
        );

        // SPAWN: one Prop a press, up to the spawner's 3; then the button
        // is disabled (`!Spawner.full`) and a press spawns nothing.
        for n in 1..=3 {
            press(&mut s, &mut w, spawn, "Spawn");
            let v = views(&mut s, &w);
            assert_eq!(v[7].text, format!("{n} / 3"));
            assert_eq!(w.things.len(), things_before + n, "a Prop spawned");
        }
        let v = views(&mut s, &w);
        assert!(!v[2].enabled, "Spawn disabled when full");
        aim_at(&mut s, spawn);
        step(&mut s, &mut w, TickInput::default());
        step(&mut s, &mut w, use_key());
        step(&mut s, &mut w, TickInput::default());
        assert_eq!(
            w.things.len(),
            things_before + 3,
            "nothing spawned past the max"
        );

        // FLIP GRAVITY: the zone's pull turns over (and back).
        press(&mut s, &mut w, gravity, "Gravity");
        assert_eq!(views(&mut s, &w)[8].text, "PULL up");
        press(&mut s, &mut w, gravity, "Gravity");
        assert_eq!(views(&mut s, &w)[8].text, "PULL down");

        // DOOR: the door opens; at rest, a second press closes it.
        press(&mut s, &mut w, door_button, "Door");
        assert_eq!(door(&s, &w, "door"), OPENING);
        assert_eq!(views(&mut s, &w)[9].text, "opening");
        for _ in 0..200 {
            step(&mut s, &mut w, TickInput::default());
        }
        assert_eq!(views(&mut s, &w)[9].text, "open");
        press(&mut s, &mut w, door_button, "Door");
        assert_eq!(door(&s, &w, "door"), CLOSING);
        assert_eq!(views(&mut s, &w)[9].text, "closing");

        s.stop(&mut w);
        assert_eq!(
            w.things.len(),
            things_before,
            "Stop takes the spawned props away"
        );
        assert!(
            w.brushes.records == authored.0,
            "Stop restores the gravity zone and the door"
        );
        assert!(
            w.things.props == authored.1,
            "Stop restores the portals and the spawner's count"
        );
    }

    /// `_tick_play_mode`: with a weapon in hand, the fire button aimed at
    /// a screen presses it and no shot goes off; aimed away (the weapon
    /// back up), it shoots.
    #[test]
    fn the_fire_button_on_a_screen_presses_it_and_fires_no_shot() {
        let mut w = world(false);
        let mut s = PlaySession::start(&mut w).unwrap();
        s.players.arms.give_weapon(0, false);
        let shoot = TickInput {
            shoot: true,
            ..Default::default()
        };
        for _ in 0..30 {
            step(&mut s, &mut w, TickInput::default());
        }
        aim_at(&mut s, DOOR_BUTTON);
        step(&mut s, &mut w, TickInput::default());
        assert!(s.players.gui.focus.is_some());
        step(&mut s, &mut w, shoot.clone());
        assert_eq!(door(&s, &w, "Door_A"), OPENING, "the press is the screen's");
        assert!(s.gui_focus().unwrap().pressed);
        assert_eq!(
            s.players.arms.shots, 0,
            "no shot while a screen takes the click"
        );
        s.players.body.angle += 1.5;
        for _ in 0..40 {
            step(&mut s, &mut w, TickInput::default());
        }
        assert_eq!(s.players.gui.focus, None);
        assert!(s.players.arms.shot_ready(s.clock), "the weapon is back up");
        step(&mut s, &mut w, shoot);
        assert_eq!(s.players.arms.shots, 1, "off the screen, the weapon fires");
        s.stop(&mut w);
    }

    /// `QtGameView.mousePressEvent`, as `PlaySession::click` judges it:
    /// unarmed, a click goes in only while a screen is focused, and the
    /// tick presses the screen with it.
    #[test]
    fn an_unarmed_click_on_a_focused_screen_presses_it() {
        let mut w = world(false);
        let mut s = PlaySession::start(&mut w).unwrap();
        for _ in 0..30 {
            step(&mut s, &mut w, TickInput::default());
        }
        assert!(s.players.arms.active_id().is_none());
        assert!(!s.click(), "no screen, nothing in hand: not queued");
        aim_at(&mut s, DOOR_BUTTON);
        step(&mut s, &mut w, TickInput::default());
        assert!(s.players.gui.focus.is_some());
        assert!(s.click());
        step(&mut s, &mut w, TickInput::default());
        assert_eq!(door(&s, &w, "Door_A"), OPENING, "the click pressed it");
        s.stop(&mut w);
    }

    /// `_blocked`: a wall between the eye and the screen keeps it from
    /// being aimed at. In every map: Python's `collision_rows()` is None
    /// below `DENSE_WALK_MIN_BRUSHES` (16) brushes, and its `_blocked` then
    /// lets the ray through anything (a deviation, see PARITY.md).
    #[test]
    fn a_wall_in_front_of_the_screen_blocks_the_aim_in_a_small_map() {
        let glass = r#"{"id":"wall","name":"wall","pos":[0,100,190],"size":[400,200,8]},"#;
        let mut w = world_with(false, glass);
        assert!(w.brushes.len() < 16, "a map below DENSE_WALK_MIN_BRUSHES");
        let mut s = PlaySession::start(&mut w).unwrap();
        aim_at(&mut s, DOOR_BUTTON);
        step(&mut s, &mut w, TickInput::default());
        assert_eq!(s.players.gui.focus, None, "the wall is in the way");
        step(&mut s, &mut w, use_key());
        assert_eq!(door(&s, &w, "Door_A"), CLOSED, "nothing pressed");
        s.stop(&mut w);
    }

    #[test]
    fn a_disabled_screen_is_not_aimed_at_and_inputs_drive_it() {
        let mut w = world(false);
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, TickInput::default());
        aim_at(&mut s, DOOR_BUTTON);
        s.fire_input(&mut w, "Control_Panel", "GuiOff", "");
        step(&mut s, &mut w, use_key());
        assert_eq!(s.players.gui.focus, None);
        assert_eq!(door(&s, &w, "Door_A"), CLOSED);
        s.fire_input(&mut w, "Control_Panel", "GuiOn", "");
        // An image over the whole screen: nothing under it to press.
        s.fire_input(
            &mut w,
            "Control_Panel",
            "ShowGuiImage",
            "effects/fire01.gif",
        );
        step(&mut s, &mut w, TickInput::default());
        step(&mut s, &mut w, use_key());
        assert_eq!(s.players.gui.focus.as_ref().map(|f| f.hit), Some(None));
        assert_eq!(door(&s, &w, "Door_A"), CLOSED);
        s.fire_input(&mut w, "Control_Panel", "HideGuiImage", "");
        // PressElement presses by name and fires what the press fires.
        s.fire_input(&mut w, "Control_Panel", "PressElement", "Door");
        assert_eq!(door(&s, &w, "Door_A"), OPENING);
        s.fire_input(&mut w, "Control_Panel", "SetGuiText", "Title,HELLO");
        let text = |w: &World| {
            let rec = &w.brushes.records[1];
            let l = gui::layout_for(rec, "north").unwrap();
            gui::elements(l)[0]
                .as_object()
                .unwrap()
                .get("text")
                .cloned()
        };
        assert_eq!(text(&w), Some(Value::from("HELLO")));
        s.stop(&mut w);
        // Stop restores the authored layout.
        assert_eq!(text(&w), Some(Value::from("CONTROL ROOM")));
    }

    #[test]
    fn a_zoom_screen_asks_to_be_used_then_holds_the_player_until_tab() {
        let mut w = world(true);
        let mut s = PlaySession::start(&mut w).unwrap();
        s.set_gui_view(
            0,
            ViewShape {
                aspect: 16.0 / 9.0,
                fov_y: std::f64::consts::FRAC_PI_2,
                height_px: 720.0,
            },
        );
        step(&mut s, &mut w, TickInput::default());
        aim_at(&mut s, DOOR_BUTTON);
        step(&mut s, &mut w, TickInput::default());
        // Aimed at: a prompt, no focus, no cursor, no OnGuiFocus.
        assert_eq!(s.gui_prompt(), Some(ZOOM_PROMPT));
        assert_eq!((s.players.gui.focus.clone(), s.gui_focus()), (None, None));
        assert_eq!(door(&s, &w, "Door_B"), CLOSED);
        assert!(s.gui_camera().is_none());
        // Use engages: OnGuiFocus, nothing pressed, the cursor where the
        // player aimed.
        step(&mut s, &mut w, use_key());
        assert!(s.gui_holds_player());
        assert_eq!(s.gui_prompt(), None);
        assert_eq!(
            (door(&s, &w, "Door_B"), door(&s, &w, "Door_A")),
            (OPENING, CLOSED)
        );
        assert_eq!(s.players.gui.focus.as_ref().unwrap().hit, Some((2, -1)));
        let eye = s.eye_now();
        // The camera eases in over ZOOM_EASE seconds to the pose.
        let ticks = (ZOOM_EASE / crate::TICK_DT).ceil() as usize;
        let held = Held {
            forward: true,
            ..Default::default()
        };
        // (The camera is drawn a tick behind, as the eye is: one more.)
        for _ in 0..ticks + 1 {
            s.tick(&mut w, held);
        }
        let z = s.players.gui.zoom.clone().unwrap();
        assert_eq!(z.blend, 1.0);
        let cam = s.gui_camera().unwrap();
        // Square on to the face (looking -z) at the fitted distance: the
        // 120 high panel fills 1/1.08 of a 90 degree view: 64.8 away.
        assert!((cam.pos[2] - (147.0 + 64.8)).abs() < 1e-6, "{cam:?}");
        assert!(
            (cam.pos[0]).abs() < 1e-6 && (cam.pos[1] - 100.0).abs() < 1e-6,
            "{cam:?}"
        );
        assert!((cam.dir()[2] + 1.0).abs() < 1e-9);
        // Held W did not move the player, and the view did not turn.
        let now = s.eye_now();
        assert!(
            (now.pos[0] - eye.pos[0]).abs() < 1e-3 && (now.pos[2] - eye.pos[2]).abs() < 1e-3,
            "{eye:?} {now:?}"
        );
        // The mouse moves the cursor: up 200 px from the Door button is
        // 200 * 129.6 / 720 = 36 units, 0.3 of the panel: onto nothing.
        let before = z.cursor;
        let angle = s.players.body.angle;
        step(
            &mut s,
            &mut w,
            TickInput {
                mouse: (0.0, -200.0),
                ..Default::default()
            },
        );
        let after = s.players.gui.zoom.as_ref().unwrap().cursor;
        assert!(
            (after.1 - (before.1 - 0.3)).abs() < 1e-9 && (after.0 - before.0).abs() < 1e-9,
            "{before:?} {after:?}"
        );
        assert_eq!(s.players.body.angle, angle);
        step(
            &mut s,
            &mut w,
            TickInput {
                mouse: (0.0, 200.0),
                ..Default::default()
            },
        );
        // Use presses under the cursor; so does the fire button (no shot).
        step(&mut s, &mut w, use_key());
        assert_eq!(door(&s, &w, "Door_A"), OPENING);
        for _ in 0..70 {
            step(&mut s, &mut w, TickInput::default());
        }
        step(
            &mut s,
            &mut w,
            TickInput {
                shoot: true,
                ..Default::default()
            },
        );
        assert_eq!(door(&s, &w, "Door_A"), CLOSING);
        // Tab leaves: OnGuiBlur, the camera eases back, then control returns.
        s.leave_gui();
        step(&mut s, &mut w, TickInput::default());
        assert_eq!(door(&s, &w, "Door_B"), CLOSING);
        assert!(s.gui_holds_player() && s.players.gui.focus.is_none());
        for _ in 0..ticks {
            step(&mut s, &mut w, TickInput::default());
        }
        assert!(!s.gui_holds_player() && s.gui_camera().is_none());
        // Aimed at again it asks again.
        assert_eq!(s.gui_prompt(), Some(ZOOM_PROMPT));
        let z0 = s.eye_now().pos;
        for _ in 0..10 {
            s.tick(&mut w, held);
        }
        assert!(
            (s.eye_now().pos[2] - z0[2]).abs() > 1.0,
            "the player walks again"
        );
        s.stop(&mut w);
    }

    #[test]
    fn a_zoom_screen_turned_off_lets_go_of_the_player() {
        let mut w = world(true);
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, TickInput::default());
        aim_at(&mut s, DOOR_BUTTON);
        step(&mut s, &mut w, TickInput::default());
        step(&mut s, &mut w, use_key());
        assert!(s.players.gui.engaged());
        s.fire_input(&mut w, "Control_Panel", "GuiOff", "");
        step(&mut s, &mut w, TickInput::default());
        assert!(!s.players.gui.engaged());
        assert_eq!(door(&s, &w, "Door_B"), CLOSING);
        s.stop(&mut w);
    }

    /// A Prop showing a model with a GUI screen (`Flat_Panel_Monitor.obj`,
    /// material `screen`: GUI (0, 0) at (-14.77896, 25.62705, 0.5556) in
    /// model space, right (29.55792, 0, 0), down (0, -16.62633, 0)).
    #[test]
    fn a_props_model_screen_is_aimed_at_and_pressed() {
        let layout = r#"{"size":[512,384],"elements":[{"type":"button","name":"Door","rect":[0,0,512,384],"text":"DOOR"}]}"#;
        let doc = format!(
            r#"{{"version":5,"brushes":[{{"id":"floor","pos":[0,-8,0],"size":[4096,16,4096]}},
            {{"id":"Door_A","name":"Door_A","pos":[-1000,64,0],"size":[128,128,16],"is_door":true,"door_direction":"up","door_distance":100,"door_speed":100}}],
            "things":[{{"type":"playerstart","pos":[0,48,230],"properties":{{"name":"PlayerStart","primary":true,"creation_index":0,"angle":0}}}},
            {{"type":"prop","pos":[0,60,150],"properties":{{"name":"Monitor","model_path":"Flat_Panel_Monitor.obj","gui_faces":{{"screen":{layout}}}}},
              "io_connections":[{{"output":"OnDoor","target":"Door_A","input":"Toggle","parameter":"","delay":0.0,"fire_once":false}}]}}]}}"#
        );
        let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, TickInput::default());
        let (u, v) = (0.25, 0.75);
        let target = [
            -14.77896 + 29.55792 * u,
            60.0 + 25.62705 - 16.62633 * v,
            150.5556,
        ];
        aim_at(&mut s, target);
        step(&mut s, &mut w, use_key());
        let f = s.players.gui.focus.clone().expect("focused");
        assert!(matches!(f.carrier, ObjectRef::Thing(_)) && f.face == "screen");
        assert!((f.u - u).abs() < 1e-3 && (f.v - v).abs() < 1e-3, "{f:?}");
        assert_eq!(f.hit, Some((0, -1)));
        assert_eq!(door(&s, &w, "Door_A"), OPENING);
        s.stop(&mut w);
    }

    #[test]
    fn a_split_flap_board_turns_and_clatters_until_it_shows_its_text() {
        use crate::sounds::SoundRequest;
        let board = r#"{"id":"board","name":"Board","pos":[0,300,-400],"size":[400,100,4],
            "textures":{"north":"tools/gui.png"},"gui_faces":{"north":{"size":[400,100],"enabled":true,
            "elements":[{"type":"flapboard","name":"Flaps","rect":[0,0,400,100],"rows":1,"cols":8,"text":"AB"}]}}},"#;
        let mut w = world_with(false, board);
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, TickInput::default());
        let c = ObjectRef::Brush(
            w.brushes
                .handle(w.brushes.ids.iter().position(|i| &**i == "board").unwrap()),
        );
        let shows = |s: &mut PlaySession, _: &World| {
            let b = s.gui_board(c, "north", 0).unwrap();
            let cells: Vec<u8> = b.cells(s.clock).map(|c| c.0).collect();
            splitflap::cells_text(&cells, 8).trim_end().to_string()
        };
        assert_eq!(shows(&mut s, &w), "AB");
        let mut layout = GuiRuntime::layout(&w, c, "north").unwrap().clone();
        let Some(Value::Array(e)) = layout.get_mut("elements") else {
            panic!()
        };
        e[0].as_object_mut()
            .unwrap()
            .insert("text", Value::Str("DEF".into()));
        let ObjectRef::Brush(h) = c else { panic!() };
        let mut faces = Map::new();
        faces.insert("north", Value::Object(layout));
        w.set_brush_field(h, "gui_faces", Value::Object(faces));
        let (mut bursts, mut between) = (0, 0);
        for _ in 0..120 {
            step(&mut s, &mut w, TickInput::default());
            for r in std::mem::take(&mut s.gameplay.state.sounds) {
                if let SoundRequest::Play(p) = r {
                    if p.file.starts_with("splitflap_few_") {
                        assert_eq!(p.radius, Some(splitflap::SOUND_RADIUS));
                        assert!((p.position.unwrap()[1] - 300.0).abs() < 1e-6);
                        bursts += 1;
                    }
                }
            }
            let t = shows(&mut s, &w);
            between += usize::from(t != "AB" && t != "DEF");
        }
        assert!((2..=6).contains(&bursts), "{bursts}");
        assert!(between > 10, "{between}");
        assert_eq!(shows(&mut s, &w), "DEF");
    }
}
