//! Savegames in Play (`engine/savegame.py`): a running session captured to
//! a snapshot document, and a document put back over a running session.
//!
//! Both run between ticks on whichever thread owns the World.
//! [`PlaySession::capture_save`] only copies (the level's records on every
//! core); making the delta, the JSON and the file is
//! [`fio_format::savegame`]'s, on the copy, so it can be done elsewhere.
//! [`PlaySession::restore_save`] takes a [`Plan`], which has already been
//! read, validated, classified and accepted: nothing here can refuse it.
//!
//! A restore is an overlay by UUID, as Python's: the scene is not rebuilt,
//! what the save has and the session has not is skipped, and every write to
//! an authored record goes through the session's write log, so Stop still
//! gives the map back.
//!
//! The document is Python's, key for key: Python loads a Rust save and
//! Rust a Python one. State only one of them has is either written with
//! Python's default (texture lights) or kept under `runtime.rust` ([`RUST_KEY`]), which Python
//! ignores and a restore can do without. The deviations and what neither
//! keeps are listed in PARITY.md ("Savegames").

use std::collections::HashMap;

use fio_ai::host::NoiseEvent;
use fio_ai::projectile::{owner_handle, owner_key};
use fio_ai::state::MonsterState;
use fio_format::savegame::{self as doc, Plan};
use fio_format::validation::WORLD_COORDINATE_LIMIT;
use fio_geometry::placement;
use std::borrow::Cow;

use fio_json::{Map, Value};
use fio_logic::pystr::py_str;
use fio_logic::timing::LightFade;
use fio_logic::triggers::{ActorCategory, Contact, TriggerKey, FIRST_PLAYER};
use fio_logic::PendingEvent;
use fio_math::DVec3;
use fio_physics::gravity_frame::frame_for;
use fio_physics::MoverRuntime;
use fio_world::spatial::{forget_streaming, is_streaming_key};
use fio_world::{Handle, ObjectRef, World};

use crate::players::PlayerSlot;
use crate::session::PlaySession;
use crate::writes::WriteLog;

/// `runtime["rust"]`: what a Rust session keeps besides Python's state.
pub const RUST_KEY: &str = "rust";
/// The least `speed world` slows it to: at 0 nothing could start it again.
pub const SLOWEST_WORLD: f64 = 0.05;

/// From this many records the level is copied on every core.
const PARALLEL_MIN: usize = 512;

/// No more projectiles than this are put back into the air.
const MOST_SHOTS: usize = 4096;

/// The fastest a saved player may be going on any axis, in units a second.
const MAX_SAVED_SPEED: f64 = 1.0e6;

/// `_TRANSIENT_THING_KEYS`: the `_` keys a restore takes off when the
/// record has none. (`_wounds`, the blood on somebody, is Rust only: Python
/// left it on whoever was loaded unhurt.)
const TRANSIENT: [&str; 4] = ["_aggro_target", "_vel_y", "_kill", "_wounds"];

fn floats(v: impl IntoIterator<Item = f64>) -> Value {
    Value::Array(v.into_iter().map(Value::Float).collect())
}

/// A health or armour value as Python's holds it: whole numbers as `int`.
fn whole(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        Value::Int(v as i64)
    } else {
        Value::Float(v)
    }
}

/// The largest number a save is believed to hold: past it, sums of two would
/// in the end be no numbers, and what holds one cannot be saved again.
pub(crate) const LARGEST: f64 = 1e15;

fn number(m: &Map, key: &str) -> Option<f64> {
    let n = match m.get(key)? {
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        _ => return None,
    };
    (n.abs() <= LARGEST).then_some(n)
}

fn point(m: &Map, key: &str) -> Option<[f64; 3]> {
    m.get(key)?
        .as_vec3()
        .filter(|v| v.iter().all(|c| c.abs() <= LARGEST))
}

fn truthy(m: &Map, key: &str) -> bool {
    m.get(key).is_some_and(Value::truthy)
}

fn object<'a>(m: &'a Map, key: &str) -> Option<&'a Map> {
    m.get(key).and_then(Value::as_object)
}

fn list<'a>(m: &'a Map, key: &str) -> &'a [Value] {
    m.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// `str(record.get("id") or "")`.
pub(crate) fn id_of(props: &Map) -> String {
    props
        .get("id")
        .filter(|v| v.truthy())
        .map(py_str)
        .unwrap_or_default()
}

fn thing_id(world: &World, h: Handle) -> String {
    world
        .things
        .row(h)
        .map(|r| id_of(&world.things.props[r]))
        .unwrap_or_default()
}

fn object_id(world: &World, o: ObjectRef) -> String {
    match o {
        ObjectRef::Thing(h) => thing_id(world, h),
        ObjectRef::Brush(h) => world.brushes.record(h).map(id_of).unwrap_or_default(),
    }
}

/// The switches a save says on or off, written or not.
const FLAGS: [&str; 2] = ["hidden", "disabled"];

/// Keys only the session or (in Python's saves) the streaming owns: never
/// taken from a save. The [`FLAGS`] go by what they say.
pub(crate) fn session_key(key: &str) -> bool {
    key == "_io_connections" || FLAGS.contains(&key) || is_streaming_key(key)
}

/// Have `key` say `want`, if it does not.
fn overlay_flag(live: &mut Map, key: &str, want: bool) {
    match (truthy(live, key), want) {
        (false, true) => {
            live.insert(key, Value::Bool(true));
        }
        (true, false) => {
            live.remove(key);
        }
        _ => {}
    }
}

/// A saved record; one of Python's, saved while it was parked, as unparked.
fn plain(saved: &Map) -> Cow<'_, Map> {
    if !saved.keys().any(|k| is_streaming_key(k)) {
        return Cow::Borrowed(saved);
    }
    let mut plain = saved.clone();
    forget_streaming(&mut plain);
    Cow::Owned(plain)
}

fn dropped(key: &str, saved: &Map) -> bool {
    !saved.contains_key(key)
        && !session_key(key)
        && (!key.starts_with('_') || TRANSIENT.contains(&key))
}

/// `Player`'s record (`_capture_player`).
fn capture_player(p: &fio_physics::Player) -> Value {
    let mut m = Map::new();
    m.insert(
        "pos",
        floats([p.pos.x as f64, p.pos.y as f64, p.pos.z as f64]),
    );
    m.insert("angle", Value::Float(p.angle));
    m.insert("pitch", Value::Float(p.pitch));
    m.insert(
        "velocity",
        floats([
            p.velocity.x as f64,
            p.velocity.y as f64,
            p.velocity.z as f64,
        ]),
    );
    m.insert("camera_height", Value::Float(p.camera_height));
    m.insert("physics_enabled", Value::Bool(p.physics_enabled));
    m.insert("on_ground", Value::Bool(p.on_ground));
    m.insert("in_water", Value::Bool(p.in_water));
    m.insert("swimming", Value::Bool(p.swimming));
    m.insert("ducked", Value::Bool(p.ducked));
    if let Some(frame) = &p.gravity_frame {
        m.insert("gravity_down", floats(frame.down));
    }
    if p.flies {
        m.insert("flies", Value::Bool(true));
    }
    if p.speed_scale != 1.0 {
        m.insert("speed_scale", Value::Float(p.speed_scale));
    }
    Value::Object(m)
}

/// What the console's `firing`, `trail` and `above` gave a player, and what
/// is left of the second that health over the maximum goes down by.
fn capture_haste(p: &crate::players::PlayerSlot, out: &mut Map) {
    if p.vitals.health > p.vitals.max_health {
        out.insert("over_left", Value::Float(p.vitals.over_left));
    }
    if p.arms.fires != 1.0 {
        out.insert("fires", Value::Float(p.arms.fires));
    }
    if let Some((n, at)) = p.arms.more {
        out.insert("more_shots", floats([f64::from(n), at]));
    }
    if p.smoked > 0.0 {
        out.insert("smoked", Value::Float(p.smoked));
    }
    if p.trail {
        out.insert("trail", Value::Bool(true));
    }
    if p.vitals.gibbed {
        out.insert("gibbed", Value::Bool(true));
    }
    if p.deathcam {
        out.insert("deathcam", Value::Bool(true));
    }
    if !p.above.is_empty() {
        out.insert("above", Value::Str(p.above.clone()));
    }
    for (key, colour) in [("glow", p.glow), ("overlay", p.overlay)] {
        if let Some(colour) = colour {
            let of = colour.map(|c| Value::Int((c * 255.0).round() as i64));
            out.insert(key, Value::Array(of.to_vec()));
        }
    }
}

/// (`rebase`: a saved time of the session clock, on this session's.)
fn restore_haste(
    p: &mut crate::players::PlayerSlot,
    data: &Map,
    rebase: impl Fn(f64) -> Option<f64>,
) {
    use crate::players::RUNS_DOWN;
    let over = number(data, "over_left").unwrap_or(RUNS_DOWN);
    p.vitals.over_left = over.clamp(0.0, RUNS_DOWN);
    let more = data.get("more_shots").and_then(Value::as_array);
    p.arms.more = more.and_then(|m| {
        let at = rebase(m.get(1)?.as_f64()?)?;
        Some((m[0].as_f64()?.clamp(0.0, 4.0) as u32, at))
    });
    let fires = number(data, "fires").unwrap_or(1.0);
    p.arms.fires = fires.clamp(fio_ai::props::LEAST_FIRE, fio_ai::props::MOST_SPEED);
    p.smoked = number(data, "smoked").map_or(0.0, |s| s.clamp(0.0, 3600.0));
    p.trail = truthy(data, "trail");
    p.vitals.gibbed = truthy(data, "gibbed");
    p.deathcam = truthy(data, "deathcam");
    let above = data.get("above").and_then(Value::as_str);
    p.above = above.unwrap_or_default().into();
    p.glow = data.get("glow").and_then(crate::entity_table::glow_of);
    p.overlay = data.get("overlay").and_then(crate::entity_table::glow_of);
}

/// A player's weapons and ammunition, by the names Python has for them.
fn capture_arms(arms: &crate::combat::Arms, out: &mut Map) {
    let held = arms
        .active_id()
        .map_or(Value::Null, |id| Value::Str(id.into()));
    out.insert("active_weapon", held);
    let mut weapons: Vec<String> = (0..crate::items::ITEM_IDS.len())
        .filter(|&i| arms.weapons[i])
        .map(|i| crate::items::ITEM_IDS[i].to_string())
        .collect();
    weapons.sort();
    out.insert(
        "weapons",
        Value::Array(weapons.into_iter().map(Value::Str).collect()),
    );
    out.insert("player_ammo", Value::Int(arms.ammo.max(0)));
    if arms.rockets > 0 || arms.weapons[2] {
        out.insert("player_rockets", Value::Int(arms.rockets.max(0)));
    }
}

/// The hints that have been shown, and are being.
fn capture_hints(it: &crate::interact::Interaction, out: &mut Map) {
    let hints = [it.hints_done, it.hints_before, it.hints_now];
    if hints != [0; 3] {
        out.insert(
            "hints",
            Value::Array(hints.iter().map(|&h| Value::Int(h.into())).collect()),
        );
    }
}

fn restore_hints(it: &mut crate::interact::Interaction, data: &Map) {
    let bits = |i: usize| {
        list(data, "hints")
            .get(i)
            .and_then(Value::as_i64)
            .unwrap_or(0) as u8
    };
    (it.hints_done, it.hints_before, it.hints_now) = (bits(0), bits(1), bits(2));
}

/// The `players` entry of one player: whole, by the names the runtime block
/// has for the first.
fn capture_slot(p: &PlayerSlot) -> Value {
    let mut out = Map::new();
    out.insert("id", Value::Int(p.id.into()));
    out.insert("body", capture_player(&p.body));
    let v = &p.vitals;
    out.insert("god_mode", Value::Bool(v.god_mode));
    out.insert("buddha_mode", Value::Bool(v.buddha_mode));
    out.insert("notarget", Value::Bool(v.notarget));
    out.insert("player_health", whole(v.health));
    out.insert("player_armor", whole(v.armor));
    out.insert("player_dead", Value::Bool(v.dead));
    out.insert("camera_mode", Value::Str(p.camera.mode().name().into()));
    capture_arms(&p.arms, &mut out);
    if p.arms.last_shot.is_finite() {
        out.insert("last_shot", Value::Float(p.arms.last_shot));
    }
    if p.arms.last_bite.is_finite() {
        out.insert("last_bite", Value::Float(p.arms.last_bite));
    }
    capture_haste(p, &mut out);
    let keys = p.keys.iter().cloned().map(Value::Str).collect();
    out.insert("collected_keys", Value::Array(keys));
    out.insert("current_hud_message", Value::Str(p.hud.hud_message.clone()));
    capture_hints(&p.hud, &mut out);
    Value::Object(out)
}

/// A player's health and cheats from `data` (the runtime block, or a
/// `players` entry).
fn restore_vitals(v: &mut crate::players::Vitals, data: &Map) {
    for (key, flag) in [
        ("god_mode", &mut v.god_mode),
        ("buddha_mode", &mut v.buddha_mode),
        ("notarget", &mut v.notarget),
        ("player_dead", &mut v.dead),
    ] {
        if let Some(v) = data.get(key) {
            *flag = v.truthy();
        }
    }
    v.health = number(data, "player_health").unwrap_or(v.health);
    v.armor = number(data, "player_armor").unwrap_or(v.armor).max(0.0);
}

fn text_set(data: &Map, key: &str) -> std::collections::BTreeSet<String> {
    list(data, key)
        .iter()
        .filter(|v| !v.is_null())
        .map(py_str)
        .collect()
}

/// `_apply_player`.
fn apply_player(p: &mut fio_physics::Player, data: &Map) {
    // A place or a speed no game has comes from a damaged file (Rust only):
    // it is left as it is, where walking the cells between would never end.
    let within =
        |key: &str, most: f64| point(data, key).filter(|v| v.iter().all(|c| c.abs() <= most));
    if let Some(at) = within("pos", WORLD_COORDINATE_LIMIT) {
        p.pos = DVec3::from_array(at).as_vec3();
    }
    if let Some(v) = within("velocity", MAX_SAVED_SPEED) {
        p.velocity = DVec3::from_array(v).as_vec3();
    }
    p.angle = number(data, "angle").unwrap_or(p.angle);
    p.pitch = number(data, "pitch").unwrap_or(p.pitch);
    p.speed_scale =
        number(data, "speed_scale").map_or(1.0, |v| v.clamp(0.0, fio_ai::props::MOST_SPEED));
    p.flies = truthy(data, "flies");
    // The saved position is the centre of whichever hull was in use; a
    // saved standing eye height becomes the one ducking scales from.
    let ducked = truthy(data, "ducked");
    if let (false, Some(eye)) = (ducked, number(data, "camera_height")) {
        p.stand_camera_height = eye;
    }
    p.set_ducked(ducked);
    p.view_offset = 0.0;
    for (key, flag) in [
        ("physics_enabled", &mut p.physics_enabled),
        ("on_ground", &mut p.on_ground),
        ("in_water", &mut p.in_water),
        ("swimming", &mut p.swimming),
    ] {
        if let Some(v) = data.get(key) {
            *flag = v.truthy();
        }
    }
    let frame = point(data, "gravity_down").and_then(frame_for);
    // Put back, not rolled back: the view is upright in it at once.
    p.view_up = frame.as_ref().map(|f| f.up);
    p.gravity_frame = frame;
    p.gravity_roll = None;
    // What the moment before the load left (Rust-only: Python keeps it).
    p.landing = false;
    p.pm_time = 0.0;
    p.ground_object = None;
    p.waterjump_timer = 0.0;
    p.waterjump_cooldown = 0.0;
}

impl PlaySession {
    /// `get_level_data()` in Play: every record as it is now.
    fn capture_level(&self, world: &World) -> Value {
        let all = |n: usize| (0..n).collect::<Vec<usize>>();
        let (brushes, things) = (all(world.brushes.len()), all(world.things.len()));
        let (brushes, things) = self.capture_rows(world, &brushes, &things);
        world.level_with(brushes, things)
    }

    /// The records of some rows as they are now.
    fn capture_rows(&self, world: &World, brushes: &[usize], things: &[usize]) -> (Value, Value) {
        let brushes = fio_par::map_range(brushes.len(), PARALLEL_MIN, |i| {
            let rec = world.brushes.records[brushes[i]].clone();
            Value::Object(fio_world::saved_brush(rec))
        });
        let index = &self.index;
        let things = fio_par::map_range(things.len(), PARALLEL_MIN, |i| {
            let r = things[i];
            let live = &world.things.props[r];
            if truthy(live, "_cutscene_temporary") {
                return None;
            }
            let mut rec = world.thing_record(r);
            if let Some(props) = rec.get_mut("properties").and_then(Value::as_object_mut) {
                // A handle of this session's; kept by UUID (`capture_rust`).
                props.remove("_aggro_target");
            }
            if &*world.things.kind[r] == "logicstate" {
                let o = ObjectRef::Thing(world.things.handle(r));
                if let Some(data) = index.lookup(o).and_then(|e| index.logic_data(e)) {
                    rec.insert(
                        "runtime_data",
                        Value::Object(fio_logic::values::save_store(data)),
                    );
                }
            }
            Some(Value::Object(rec))
        });
        let things = things.into_iter().flatten().collect();
        (Value::Array(brushes), Value::Array(things))
    }

    /// The rows a save of changes has to look at, ascending: what the
    /// session wrote to or added, and the stores, whose values are kept
    /// outside the records.
    fn changed_rows(&self, world: &World) -> (Vec<usize>, Vec<usize>) {
        let (mut brushes, mut things) = (Vec::new(), Vec::new());
        for o in self.write_log.written() {
            match o {
                ObjectRef::Brush(h) => brushes.extend(world.brushes.row(h)),
                ObjectRef::Thing(h) => things.extend(world.things.row(h)),
            }
        }
        let added = &self.gameplay.state.session_things;
        things.extend(added.iter().filter_map(|&h| world.things.row(h)));
        let store = |r: &usize| &*world.things.kind[*r] == "logicstate";
        things.extend((0..world.things.len()).filter(store));
        for rows in [&mut brushes, &mut things] {
            rows.sort_unstable();
            rows.dedup();
        }
        (brushes, things)
    }

    /// The rows of the things play has added: in no map.
    fn added_things(&self, world: &World) -> std::collections::HashSet<usize> {
        let added = self.gameplay.state.session_things.iter();
        let added = added.filter_map(|&h| world.things.row(h));
        let temporary = |r: &usize| truthy(&world.things.props[*r], "_cutscene_temporary");
        added
            .chain((0..world.things.len()).filter(temporary))
            .collect()
    }

    /// Whether this session streams a Big World, whose saves keep what
    /// changed by cell.
    pub fn saves_by_cell(&self) -> bool {
        self.streaming.is_some()
    }

    /// The identity of the world as authored (`base_identity`): what play
    /// adds is no part of it.
    pub fn world_identity(&self, world: &World, map: &str) -> Map {
        let added = self.added_things(world);
        let things = world.things.ids.iter().enumerate();
        let things = things.filter(|(r, _)| !added.contains(r));
        // What play took out of the map is still the map's.
        let brushes = world.brushes.ids.iter().map(|i| &**i);
        let brushes = brushes.chain(self.map_edits.removed_ids(true)).collect();
        let things = things
            .map(|(_, i)| &**i)
            .chain(self.map_edits.removed_ids(false));
        doc::identity_of_ids(things.collect(), brushes, map)
    }

    /// A Big World save in two halves, for [`doc::bigworld_save`]: the
    /// session as [`PlaySession::capture_save`] has it but with only the
    /// records play may have changed, and those records as authored. No map
    /// file is needed, and the cost is that of the changes, not the world's.
    /// With the map streaming from the disk, [`PlaySession::changes_here`]
    /// comes first.
    pub fn capture_cells(&mut self, world: &World, map: &str, saved_at: &str) -> (Map, Value, Map) {
        fio_prof::scope!("capture save");
        self.write_log_is_whole();
        debug_assert!(
            self.streaming
                .as_ref()
                .and_then(|s| s.paging.as_ref())
                .is_none_or(|p| p.changed().is_empty()),
            "changes are still on the disk"
        );
        let (brushes, things) = self.changed_rows(world);
        let added = self.added_things(world);
        let log = &self.write_log;
        let was: Vec<Value> = brushes
            .iter()
            .filter_map(|&r| log.authored(world, ObjectRef::Brush(world.brushes.handle(r))))
            .map(Value::Object)
            .collect();
        let things_was: Vec<Value> = things
            .iter()
            .filter(|r| !added.contains(r))
            .filter_map(|&r| self.authored_thing(world, r))
            .map(Value::Object)
            .collect();
        let mut base = Map::new();
        base.insert("things", Value::Array(things_was));
        base.insert("brushes", Value::Array(was));
        let (brushes, things) = self.capture_rows(world, &brushes, &things);
        let mut level = Map::new();
        level.insert("things", things);
        level.insert("brushes", brushes);
        let out = self.capture_document(world, map, saved_at, Value::Object(level));
        (out, Value::Object(base), self.world_identity(world, map))
    }

    /// One thing's whole record as authored.
    fn authored_thing(&self, world: &World, r: usize) -> Option<Map> {
        let h = world.things.handle(r);
        let props = self.write_log.authored(world, ObjectRef::Thing(h))?;
        let mut rec = world.thing_record_with(r, self.write_log.authored_pos(world, h)?, props);
        // A store's base is its authored values.
        rec.remove("runtime_data");
        Some(rec)
    }

    fn write_log_is_whole(&self) {
        debug_assert!(
            !self.write_log.has_pending(),
            "a save is taken between ticks"
        );
    }

    /// `build_snapshot(save_mode="full")`: the session as a document.
    /// `saved_at` is the local time, `%Y-%m-%dT%H:%M:%S`; `map` the map
    /// file's name. A delta is made from it and the base map by
    /// [`doc::with_mode`].
    pub fn capture_save(&mut self, world: &World, map: &str, saved_at: &str) -> Map {
        fio_prof::scope!("capture save");
        let level = self.capture_level(world);
        self.capture_document(world, map, saved_at, level)
    }

    fn capture_document(&mut self, world: &World, map: &str, saved_at: &str, level: Value) -> Map {
        let mut out = Map::new();
        out.insert(doc::MAGIC, Value::Bool(true));
        out.insert("save_version", Value::Int(doc::SAVE_VERSION));
        out.insert(
            fio_format::level::MASS_UNIT_KEY,
            Value::Str(fio_format::level::MASS_UNIT_KG.into()),
        );
        out.insert("save_mode", Value::Str(doc::SAVE_MODE_FULL.into()));
        out.insert("saved_at", Value::Str(saved_at.into()));
        out.insert("map", Value::Str(map.into()));
        out.insert("level", level);
        out.insert("player", capture_player(&self.players.body));
        let two = self
            .players
            .get(1)
            .map_or(Value::Null, |p| capture_player(&p.body));
        out.insert("player2", two);
        if self.players.len() > 1 {
            // (Python keeps no more of the second than its body and health.)
            let all = self.players.iter().map(capture_slot).collect();
            out.insert(doc::PLAYERS, Value::Array(all));
        }
        out.insert("runtime", Value::Object(self.capture_runtime(world)));
        out
    }

    fn capture_runtime(&mut self, world: &World) -> Map {
        let explosions = self.explosions.capture(world, self.clock);
        let strings = |v: Vec<String>| Value::Array(v.into_iter().map(Value::Str).collect());
        // The first player's, by Python's names.
        let (combat, arms) = (&self.players.vitals, &self.players.arms);
        let state = &self.gameplay.state;
        let io = &self.gameplay.io;
        let mut out = Map::new();
        out.insert("god_mode", Value::Bool(combat.god_mode));
        out.insert("buddha_mode", Value::Bool(combat.buddha_mode));
        out.insert("notarget", Value::Bool(combat.notarget));
        // Python takes "Third Person" (Rust-only) for First Person.
        out.insert(
            "camera_mode",
            Value::Str(self.players.camera.mode().name().into()),
        );
        out.insert(
            "overhead_height",
            Value::Float(crate::play_camera::OVERHEAD_HEIGHT),
        );
        // Python has settings for these that nothing changes.
        out.insert("overhead_tilt", Value::Float(0.0));
        out.insert("overhead_orientation", Value::Str("north".into()));
        capture_arms(arms, &mut out);
        out.insert(
            "current_hud_message",
            Value::Str(self.players.hud.hud_message.clone()),
        );
        out.insert("player_health", whole(combat.health));
        out.insert("player_max_health", Value::Int(100));
        out.insert("player_armor", whole(combat.armor));
        out.insert("player_dead", Value::Bool(combat.dead));
        let two = self.players.get(1).map_or((100.0, 100.0, false), |p| {
            (p.vitals.health, p.vitals.max_health, p.vitals.dead)
        });
        out.insert("player2_health", whole(two.0));
        out.insert("player2_max_health", whole(two.1));
        out.insert("player2_dead", Value::Bool(two.2));
        out.insert(
            "collected_keys",
            strings(self.players.keys.iter().cloned().collect()),
        );
        let mut fired: Vec<&TriggerKey> = io.triggers.fired_once.iter().collect();
        fired.sort_by_key(|k| k.py_str());
        out.insert(
            "fired_once_triggers",
            Value::Array(fired.into_iter().map(TriggerKey::to_json).collect()),
        );
        let index = |h: Handle| world.brushes.row(h);
        out.insert(
            "door_states",
            Value::Object(state.movers.capture_doors(index)),
        );
        out.insert(
            "mover_states",
            Value::Object(state.movers.capture_movers(index)),
        );
        out.insert(
            "monster_states",
            Value::Object(self.capture_monsters(world)),
        );
        let mut timers = Map::new();
        for key in io.timing.timer_keys() {
            if let Some(t) = io.timing.timer_state(key) {
                timers.insert(key, Value::Object(t.to_map()));
            }
        }
        out.insert("timer_states", Value::Object(timers));
        let pending = io.pending_events().into_iter().map(|e| {
            let mut m = Map::new();
            m.insert(
                "remaining",
                Value::Float((e.fire_time - io.current_time).max(0.0)),
            );
            for (key, text) in [
                ("target_name", &e.target_name),
                ("target_id", &e.target_id),
                ("input", &e.input_name),
                ("parameter", &e.parameter),
                ("source_name", &e.source_name),
                ("source_id", &e.source_id),
                ("activator_id", &e.activator_id),
            ] {
                m.insert(key, Value::Str(text.clone()));
            }
            if e.player > FIRST_PLAYER {
                m.insert("player", Value::Int(e.player.into()));
            }
            Value::Object(m)
        });
        out.insert("pending_io_events", Value::Array(pending.collect()));
        out.insert(
            "moving_brushes",
            Value::Object(self.capture_moving_brushes(world)),
        );
        let paths = &self.gameplay.state.light_paths;
        out.insert("light_paths", Value::Object(paths.snapshot(world)));
        out.insert("sky_cycle", self.sky_cycle.snapshot(world));
        out.insert("texture_lights", self.texture_lights.snapshot(world));
        let mut rotations = Map::new();
        for r in self.gameplay.state.rotations.items() {
            let id = thing_id(world, r.handle);
            if !id.is_empty() {
                rotations.insert(id, Value::Object(r.motion.snapshot()));
            }
        }
        out.insert("rotations", Value::Object(rotations));
        out.insert("explosions", explosions);
        out.insert(
            "mover_path_states",
            Value::Object(state.movers.capture_paths(index)),
        );
        let mut rust = self.capture_rust(world);
        if let Some(game) = self.capture_game() {
            rust.insert(crate::game_host::GAME_KEY, game);
        }
        out.insert(RUST_KEY, Value::Object(rust));
        out
    }

    /// `monster_states`, by UUID in thing order, with
    /// `_capture_sleeping_gravity`'s records for those without a state.
    fn capture_monsters(&self, world: &World) -> Map {
        let ai = &self.monsters.ai;
        let mut out = Map::new();
        for &h in self.monsters.handles() {
            let id = thing_id(world, h);
            if id.is_empty() {
                continue;
            }
            let falling = ai.saved_gravity_velocity(h);
            let mut state = match (ai.states.get(&h), falling) {
                (Some(st), _) => st.to_map(),
                (None, Some(_)) => MonsterState::new().to_map(),
                (None, None) => continue,
            };
            // Not yet under the volume's gravity again since a load.
            let waiting = ai.states.get(&h).and_then(|s| s.gravity_vel);
            if let Some(v) = falling.or(waiting) {
                state.insert("gravity_vel", floats(v));
            }
            out.insert(id, Value::Object(state));
        }
        out
    }

    /// `_capture_moving_brushes`, each entry with the brush's place in the
    /// list (Rust-only: the states of doors, movers and paths are kept by
    /// it, and a map edited since has moved them).
    fn capture_moving_brushes(&self, world: &World) -> Map {
        let movers = &self.gameplay.state.movers;
        let mut out = Map::new();
        for (r, rec) in world.brushes.records.iter().enumerate() {
            if !(truthy(rec, "is_mover") || truthy(rec, "is_door")) {
                continue;
            }
            let id = id_of(rec);
            if id.is_empty() || rec.get("pos").is_none_or(Value::is_null) {
                continue;
            }
            let runtime = movers.runtime(world.brushes.handle(r));
            let centre = runtime.map(|rt| rt.centre).unwrap_or_else(|| {
                let b = placement::authored_box(rec, &self.solver);
                [b[0], b[1], b[2]]
            });
            let mut m = Map::new();
            m.insert("pos", floats(centre));
            m.insert("rot", Value::Float(runtime.map_or(0.0, |rt| rt.angle)));
            m.insert("start_on", Value::Bool(truthy(rec, "start_on")));
            m.insert("index", Value::Int(r as i64));
            out.insert(id, Value::Object(m));
        }
        out
    }

    /// The projectiles in the air: whose, where, how fast, and what they do
    /// where they land.
    fn capture_shots(&self, world: &World) -> Map {
        let combat = &self.monsters.combat;
        let store = &combat.projectiles;
        let armed = self.gunfire.armed();
        let name = |owner: i64| match owner_handle(owner) {
            Some(h) => Value::Str(thing_id(world, h)),
            None => Value::Int(owner),
        };
        let shots = (0..store.len()).map(|i| {
            let wide = |v: [f32; 3]| floats(v.map(f64::from));
            let mut m = Map::new();
            m.insert("owner", name(store.owner_id[i]));
            m.insert("pos", wide(store.pos[i]));
            m.insert("vel", wide(store.vel[i]));
            let rest = [store.lifetime[i], store.distance[i], store.damage[i]];
            m.insert("life", wide(rest));
            m.insert("weapon", Value::Str(store.weapon[i].to_string()));
            // (Fired this very tick, a monster's rocket is not in the list yet.)
            let fresh = combat
                .armed
                .iter()
                .find(|(row, _)| *row == i)
                .map(|(_, a)| *a);
            if let Some(a) = fresh.or_else(|| armed.get(i).copied().flatten()) {
                m.insert("blast", wide(a.blast));
                if let Some((c, strength, radius)) = a.light {
                    let c = c.map(|v| v as f64);
                    m.insert("light", floats([c[0], c[1], c[2], strength, radius]));
                }
            }
            Value::Object(m)
        });
        let mut out = Map::new();
        out.insert("shots", Value::Array(shots.collect()));
        let looks = combat.projectile_sprites.iter();
        let looks =
            looks.map(|(o, sprite)| Value::Array(vec![name(*o), Value::Str(sprite.clone())]));
        out.insert("looks", Value::Array(looks.collect()));
        out
    }

    fn restore_shots(&mut self, world: &World, saved: Option<&Map>) {
        let mut armed = Vec::new();
        if let Some(saved) = saved {
            let by_id: HashMap<String, Handle> = self
                .monsters
                .handles()
                .iter()
                .map(|&h| (thing_id(world, h), h))
                .collect();
            let owner = |v: Option<&Value>| match v? {
                Value::Int(player) if *player <= 0 => Some(*player),
                Value::Str(id) => by_id.get(id.as_str()).map(|h| owner_key(*h)),
                _ => None,
            };
            let list = |key| {
                saved
                    .get(key)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
            };
            let combat = &mut self.monsters.combat;
            for shot in list("shots").take(MOST_SHOTS).filter_map(Value::as_object) {
                let some = |key, n: usize| -> Option<Vec<f64>> {
                    let v: Vec<f64> = shot
                        .get(key)?
                        .as_array()?
                        .iter()
                        .filter_map(Value::as_f64)
                        .collect();
                    (v.len() == n && v.iter().all(|v| v.abs() < LARGEST)).then_some(v)
                };
                let (Some(o), Some(p), Some(v), Some(life)) = (
                    owner(shot.get("owner")),
                    some("pos", 3),
                    some("vel", 3),
                    some("life", 3),
                ) else {
                    continue;
                };
                let row = combat.projectiles.add(
                    [p[0], p[1], p[2]],
                    [v[0], v[1], v[2]],
                    o,
                    life[2],
                    life[0],
                );
                combat.projectiles.distance[row] = life[1] as f32;
                let weapon = shot.get("weapon").and_then(Value::as_str);
                if let Some(slot) = weapon.and_then(crate::items::slot_of) {
                    combat.projectiles.weapon[row] = crate::items::ITEM_IDS[slot];
                }
                armed.push(some("blast", 3).map(|b| {
                    crate::combat::Armed {
                        blast: [b[0] as f32, b[1] as f32, b[2] as f32],
                        light: some("light", 5)
                            .map(|l| ([l[0] as i64, l[1] as i64, l[2] as i64], l[3], l[4])),
                    }
                }));
            }
            for look in list("looks").filter_map(Value::as_array) {
                if let (Some(o), Some(sprite)) =
                    (owner(look.first()), look.get(1).and_then(Value::as_str))
                {
                    combat.projectile_sprites.push((o, sprite.to_string()));
                }
            }
        }
        self.gunfire.set_armed(armed);
    }

    /// What Python forgets and a restore is better for having.
    fn capture_rust(&self, world: &World) -> Map {
        let io = &self.gameplay.io;
        let combat = &self.monsters.combat;
        let mut out = Map::new();
        out.insert("clock", Value::Float(self.clock));
        out.insert("ticks", Value::Int(self.ticks as i64));
        if !combat.projectiles.is_empty() {
            out.insert("in_the_air", Value::Object(self.capture_shots(world)));
        }
        let since = self.props.soma.since_step();
        if since != 0.0 {
            out.insert("since_step", Value::Float(since));
        }
        // Bodies come back from afar that are yet to be set onto what they
        // stand on: that waits until a player is near.
        let soma = &self.props.soma;
        let waiting = (self.props.things.iter().zip(&soma.pending_settle)).filter(|(_, w)| **w);
        let waiting: Vec<Value> = waiting
            .map(|(&h, _)| Value::Str(thing_id(world, h)))
            .collect();
        if !waiting.is_empty() {
            out.insert("to_settle", Value::Array(waiting));
        }
        // (As text: an `Int` ends at half of them.)
        let word = |n: u64| Value::Str(n.to_string());
        let random = [
            ("seed", word(self.seed)),
            ("logic", word(io.random.state())),
        ];
        let random = random.into_iter().map(|(k, v)| (k.to_string(), v));
        out.insert("random", Value::Object(random.collect()));
        // (Where what a blast throws goes.)
        if self.explosions.serial != 0 {
            out.insert("thrown", Value::Int(self.explosions.serial as i64));
        }
        let debris = self.capture_debris(world);
        if !debris.is_empty() {
            out.insert("debris", Value::Array(debris));
        }
        if let Some(smoke) = self.smoke.capture() {
            out.insert("smoke", smoke);
        }
        if self.world_speed != 1.0 {
            out.insert("world_speed", Value::Float(self.world_speed));
        }
        if self.players.iter().any(|p| !p.keys_down.is_empty()) {
            let down = |p: &PlayerSlot| {
                p.keys_down
                    .iter()
                    .map(|k| Value::Str(k.to_string()))
                    .collect()
            };
            let all = self.players.iter().map(|p| Value::Array(down(p))).collect();
            out.insert("game_keys_down", Value::Array(all));
        }
        if let Some(sections) = self.capture_sections(world) {
            out.insert("sections", sections);
        }
        // When each queued event is due, to the bit (`remaining` is a
        // difference, rounded, which can put one off by a tick).
        if !io.pending_events().is_empty() {
            out.insert("io_clock", Value::Float(io.current_time));
            out.insert(
                "fire_times",
                floats(io.pending_events().iter().map(|e| e.fire_time)),
            );
        }
        if self.players.arms.last_shot.is_finite() {
            out.insert("last_shot", Value::Float(self.players.arms.last_shot));
        }
        if self.players.arms.last_bite.is_finite() {
            out.insert("last_bite", Value::Float(self.players.arms.last_bite));
        }
        capture_haste(&self.players, &mut out);
        capture_hints(&self.players.hud, &mut out);
        let mut put = |key: &str, m: Map| {
            if !m.is_empty() {
                out.insert(key, Value::Object(m));
            }
        };
        // The signals each LogicGate holds.
        let mut gates: Vec<_> = io
            .gate_inputs
            .iter()
            .filter(|(_, s)| !s.is_empty())
            .collect();
        gates.sort();
        let mut m = Map::new();
        for (key, signals) in gates {
            m.insert(
                key.as_str(),
                Value::Array(signals.iter().cloned().map(Value::Str).collect()),
            );
        }
        put("gate_inputs", m);
        // Lights part way through a fade, and what each fades up to.
        let entity_id = |e| {
            self.index
                .object(e)
                .map(|o| object_id(world, o))
                .unwrap_or_default()
        };
        let mut m = Map::new();
        for f in io.timing.light_fades() {
            let id = entity_id(f.entity);
            if !id.is_empty() {
                let mut fade = Map::new();
                for (key, v) in [
                    ("from", f.from),
                    ("to", f.to),
                    ("elapsed", f.elapsed),
                    ("duration", f.duration),
                ] {
                    fade.insert(key, Value::Float(v));
                }
                fade.insert("end_off", Value::Bool(f.end_off));
                m.insert(id, Value::Object(fade));
            }
        }
        put("light_fades", m);
        let mut m = Map::new();
        for &(e, v) in io.timing.fade_nominals() {
            let id = entity_id(e);
            if !id.is_empty() {
                m.insert(id, Value::Float(v));
            }
        }
        put("light_nominal", m);
        put("triggers", io.triggers.to_saved(entity_id));
        // Items on their way back, and fading in.
        let (waits, fades) = self.pickups.respawns();
        let over = self.pickups.over();
        for (key, rows) in [
            ("respawns", waits),
            ("respawn_fades", fades),
            ("over_health", over),
        ] {
            let mut m = Map::new();
            for &(h, left) in rows {
                let id = thing_id(world, h);
                if !id.is_empty() {
                    m.insert(id, Value::Float(left));
                }
            }
            put(key, m);
        }
        // Connections that fire once and have.
        let mut m = Map::new();
        let brushes = self.index.brush_order.iter().map(|h| ObjectRef::Brush(*h));
        for o in brushes.chain(self.index.thing_order.iter().map(|h| ObjectRef::Thing(*h))) {
            let Some(e) = self.index.lookup(o) else {
                continue;
            };
            let conns = self.index.connections(e).iter().enumerate();
            let fired: Vec<Value> = conns
                .filter(|(_, c)| c.fire_once && c.fired)
                .map(|(i, _)| Value::Int(i as i64))
                .collect();
            let id = if fired.is_empty() {
                String::new()
            } else {
                object_id(world, o)
            };
            if !id.is_empty() {
                m.insert(id, Value::Array(fired));
            }
        }
        put("fired_connections", m);
        // A chase's way round an obstacle, a shove still pushing, a walk to
        // a pickup.
        let (stuck, shoved) = self.monsters.ai.saved_moves();
        // (What the pauses between its shots go by.)
        let mut m = Map::new();
        m.insert("steps", Value::Int(self.monsters.ai.steps_taken() as i64));
        put("ai", m);
        // The loose Props that lie still, and what each stands on.
        let mut m = Map::new();
        for (row, grounded, on) in self.props.soma.at_rest() {
            let name = |row: usize| {
                let there = self.props.brushes[row].is_none();
                there.then(|| thing_id(world, self.props.things[row]))
            };
            let on = usize::try_from(on).ok().and_then(name);
            if let Some(id) = name(row).filter(|id| !id.is_empty()) {
                let on = Value::Str(on.unwrap_or_default());
                m.insert(&id, Value::Array(vec![Value::Bool(grounded), on]));
            }
        }
        put("at_rest", m);
        let errands = self.monsters.ai.saved_errands(|h| thing_id(world, h));
        for (key, rows) in [
            ("chase_stuck", stuck),
            ("knockback", shoved),
            ("errands", errands),
        ] {
            let mut m = Map::new();
            for (h, v) in rows {
                let id = thing_id(world, h);
                if !id.is_empty() {
                    m.insert(id, v);
                }
            }
            put(key, m);
        }
        // Whom each monster is after for hitting it.
        let mut m = Map::new();
        for &h in self.monsters.handles() {
            let Some(r) = world.things.row(h) else {
                continue;
            };
            let target = world.things.props[r]
                .get("_aggro_target")
                .and_then(Value::as_i64);
            if let Some(target) = target.and_then(owner_handle) {
                let (id, target) = (thing_id(world, h), thing_id(world, target));
                if !id.is_empty() && !target.is_empty() {
                    m.insert(id, Value::Str(target));
                }
            }
        }
        put("aggro", m);
        // Where the brushes made prop_physics have got to.
        let mut m = Map::new();
        let rows = &self.props.soma.rows;
        for (row, h) in self.props.brushes.iter().enumerate() {
            let id = h
                .and_then(|h| world.brushes.record(h))
                .map(id_of)
                .unwrap_or_default();
            if !id.is_empty() {
                let mut body = Map::new();
                body.insert("centre", floats(rows.position[row]));
                body.insert("orientation", floats(rows.orientation[row]));
                m.insert(id, Value::Object(body));
            }
        }
        put("brush_bodies", m);
        if !combat.noise.events.is_empty() {
            let noises = combat.noise.events.iter().map(|n| {
                let mut m = Map::new();
                m.insert("pos", floats(n.pos));
                m.insert("time", Value::Float(n.time));
                m.insert("source", Value::Str(n.source.clone()));
                m.insert("loudness", Value::Float(n.loudness));
                Value::Object(m)
            });
            out.insert("noises", Value::Array(noises.collect()));
        }
        let navigation = self.capture_navigation(world);
        if !navigation.is_empty() {
            out.insert("navigation", Value::Object(navigation));
        }
        out
    }

    // -- restore -----------------------------------------------------------

    /// `restore_snapshot` / `restore_delta`: an accepted save put back over
    /// this session, between ticks. Applied to the session it was taken
    /// from or to a fresh one of the same map alike.
    pub fn restore_save(&mut self, world: &mut World, plan: Plan) {
        fio_prof::scope!("restore save");
        let Plan {
            levels,
            player,
            player2,
            players,
            runtime,
            brush_ids,
            rest_authored,
            ..
        } = plan;
        self.write_log.flush(world);
        self.whole_world(world);
        self.release_the_moment(world);
        let began = self.forget_swaps(world);
        if rest_authored {
            let rest = self.authored_but(world, &levels);
            self.overlay_level(world, &rest);
        }
        for level in &levels {
            self.overlay_level(world, level);
        }
        self.swap_as_saved(world, began);
        self.normalize_portals(world);
        if let Some(player) = player.as_ref().and_then(Value::as_object) {
            apply_player(&mut self.players.body, player);
            // Put back, not walked back: no portal crossing, no splash.
            self.players.portal_pos = None;
            self.players.was_in_water = self.players.body.in_water;
            self.players.waterwalk_timer = 0.0;
        }
        if let (Some(two), Some(data)) = (
            self.players.get_mut(1),
            player2.as_ref().and_then(Value::as_object),
        ) {
            apply_player(&mut two.body, data);
            two.put_there();
        }
        self.restore_runtime(world, &runtime, brush_ids.as_deref());
        self.restore_players(&players, &runtime);
        self.write_log.flush(world);
        let sections = object(&runtime, RUST_KEY).and_then(|r| object(r, "sections"));
        self.restore_sections(world, sections);
        self.settle_restored(world);
        self.sections_switched(world);
        let shots = object(&runtime, RUST_KEY).and_then(|r| object(r, "in_the_air"));
        self.restore_shots(world, shots);
        let game = object(&runtime, RUST_KEY).and_then(|r| r.get(crate::game_host::GAME_KEY));
        self.restore_game(world, game);
    }

    /// What belongs to the moment before the load and to no save: what the
    /// player holds, a screen they look into, a cinematic, a finished
    /// level, the other game's shots in the air (Rust-only: Python carries all of it into
    /// the restored game).
    fn release_the_moment(&mut self, world: &mut World) {
        let mut cx = crate::cutscene::Cx {
            world,
            index: &mut self.index,
            log: &mut self.write_log,
            root: &self.root,
        };
        self.cutscene
            .camera_stop(&mut cx, &mut crate::cutscene::NoIo);
        self.leave_screen(world);
        for place in 0..self.players.len() {
            let Some(held) = self.pickups.forget_held(&mut self.players[place].hands) else {
                continue;
            };
            if let Some(row) = self.props.row_of_body(held) {
                self.props.soma.let_go(row, Some([0.0; 3]));
            }
            if let ObjectRef::Thing(h) = held {
                self.props
                    .set_kinematic(world, &mut self.write_log, h, false);
            }
        }
        let state = &mut self.gameplay.state;
        state.level_complete_ui = None;
        state.level_change = None;
        self.cutscene.views.go_on();
        state.explosion_requests.clear();
        let combat = &mut self.monsters.combat;
        combat.projectiles = Default::default();
        combat.projectile_sprites.clear();
        combat.projectile_owner = None;
        combat.armed.clear();
        combat.noise.events.clear();
        for p in self.players.iter_mut() {
            p.keys_down.clear();
            p.input.take_game_keys();
            p.pending_damage.clear();
            p.killed_by.clear();
            p.vitals.damage_marks.clear();
        }
    }

    /// The `players` list, each entry to the player at its place: who plays
    /// is the session's matter, so one the session has not is passed over,
    /// and one the save has not stays as they are.
    fn restore_players(&mut self, saved: &[Value], runtime: &Map) {
        let none = Map::new();
        let rust = object(runtime, RUST_KEY).unwrap_or(&none);
        let saved_clock = number(rust, "clock");
        let now = self.clock;
        let ids = saved
            .iter()
            .map(|p| p.as_object().and_then(|p| number(p, "id")));
        self.players.take_ids(
            &ids.map(|id| id.map_or(0, |id| id as u32))
                .collect::<Vec<_>>(),
        );
        for (place, data) in saved.iter().enumerate() {
            let (Some(p), Some(data)) = (self.players.get_mut(place), data.as_object()) else {
                continue;
            };
            if let Some(body) = object(data, "body") {
                apply_player(&mut p.body, body);
                p.put_there();
                p.was_in_water = p.body.in_water;
                p.waterwalk_timer = 0.0;
            }
            restore_vitals(&mut p.vitals, data);
            let last = |key| {
                number(data, key)
                    .zip(saved_clock)
                    .map(|(t, was)| now - (was - t))
            };
            p.arms.restore(data, last("last_shot"));
            p.arms.last_bite = last("last_bite").unwrap_or(f64::NEG_INFINITY);
            restore_haste(p, data, |t| saved_clock.map(|was| now - (was - t)));
            p.keys = text_set(data, "collected_keys");
            if let Some(text) = data.get("current_hud_message").and_then(Value::as_str) {
                p.hud.set_message(text);
            }
            restore_hints(&mut p.hud, data);
        }
        for (place, data) in saved.iter().enumerate().take(self.players.len()) {
            let name = data
                .as_object()
                .and_then(|d| d.get("camera_mode")?.as_str());
            if let Some(name) = name {
                let mode = crate::play_camera::CameraMode::parse(name).unwrap_or_default();
                self.change_camera_of(place, mode, 0.0);
            }
        }
    }

    /// What the session has changed and `levels` say nothing about, as
    /// authored: a partial level.
    fn authored_but(&self, world: &World, levels: &[Value]) -> Value {
        let named = |key: &str, id: fn(&Value) -> Option<&str>| {
            let records = levels.iter().filter_map(move |l| l.get(key)?.as_array());
            records
                .flatten()
                .filter_map(id)
                .collect::<std::collections::HashSet<_>>()
        };
        let named_things = named("things", doc::thing_record_id);
        let named_brushes = named("brushes", |b| b.get("id")?.as_str());
        let added = self.added_things(world);
        let (brushes, things) = self.changed_rows(world);
        let things = things
            .into_iter()
            .filter(|r| !added.contains(r) && !named_things.contains(&*world.things.ids[*r]))
            .filter_map(|r| self.authored_thing(world, r).map(Value::Object));
        let brushes = brushes
            .into_iter()
            .filter(|r| !named_brushes.contains(&*world.brushes.ids[*r]))
            .filter_map(|r| {
                let o = ObjectRef::Brush(world.brushes.handle(r));
                self.write_log.authored(world, o).map(Value::Object)
            });
        let mut out = Map::new();
        out.insert("things", Value::Array(things.collect()));
        out.insert("brushes", Value::Array(brushes.collect()));
        Value::Object(out)
    }

    /// `_overlay_entities(level, complete=True)`.
    fn overlay_level(&mut self, world: &mut World, level: &Value) {
        let empty: &[Value] = &[];
        let records = |key: &str| {
            level
                .get(key)
                .and_then(Value::as_array)
                .map_or(empty, Vec::as_slice)
        };
        // The last live object of an id is the one it names.
        let live: HashMap<String, Handle> = (0..world.things.len())
            .map(|r| (id_of(&world.things.props[r]), world.things.handle(r)))
            .filter(|(id, _)| !id.is_empty())
            .collect();
        let mut placed = Vec::new();
        for rec in records("things") {
            let Some(id) = doc::thing_record_id(rec) else {
                continue;
            };
            let (Some(&h), Some(rec)) = (live.get(id), rec.as_object()) else {
                continue;
            };
            if let Some(at) = point(rec, "pos") {
                self.write_log
                    .set_thing_pos(world, h, DVec3::from_array(at), false);
                placed.push(h);
            }
            if let Some(saved) = object(rec, "properties") {
                overlay_thing(world, &mut self.write_log, h, saved);
            }
            if doc::is_store_record(rec) {
                let e = self.index.lookup(ObjectRef::Thing(h));
                let values =
                    doc::store_values(rec).map_or(Value::Null, |m| Value::Object(m.clone()));
                if let Some(e) = e {
                    self.index
                        .restore_logic_data(world, e, fio_logic::values::load_store(&values));
                }
            }
        }
        self.make_moved_bodies(world, &placed);
        self.restore_saved_placements(world, &placed);
        let live: HashMap<String, Handle> = world
            .brushes
            .records
            .iter()
            .enumerate()
            .map(|(r, rec)| (id_of(rec), world.brushes.handle(r)))
            .filter(|(id, _)| !id.is_empty())
            .collect();
        for rec in records("brushes") {
            let Some(saved) = rec.as_object() else {
                continue;
            };
            if let Some(&h) = live.get(&id_of(saved)) {
                overlay_brush(world, &mut self.write_log, h, saved);
            }
        }
    }

    /// `normalize_portal_groups`, through the write log.
    fn normalize_portals(&mut self, world: &mut World) {
        let rows = crate::portals::portal_rows(world);
        let before: Vec<(Handle, Map)> = rows
            .iter()
            .map(|&r| (world.things.handle(r), world.things.props[r].clone()))
            .collect();
        crate::portals::normalize_portal_groups(world);
        for (h, was) in before {
            self.write_log
                .record_direct(world, ObjectRef::Thing(h), &was, false);
        }
    }

    /// `_restore_runtime_and_players`' runtime half, in its order.
    fn restore_runtime(
        &mut self,
        world: &mut World,
        runtime: &Map,
        brush_ids: Option<&[Option<String>]>,
    ) {
        let none = Map::new();
        let rust = object(runtime, RUST_KEY).unwrap_or(&none);
        // A saved time of the session clock, on this session's.
        let saved_clock = number(rust, "clock");
        let now = self.clock;
        let rebase = move |t: f64| saved_clock.map(|was| now - (was - t));
        self.gameplay.state.gravity.reload(world, &self.solver);

        restore_vitals(&mut self.players.vitals, runtime);
        if let Some(two) = self.players.get_mut(1).map(|p| &mut p.vitals) {
            two.health = number(runtime, "player2_health").unwrap_or(two.health);
            two.max_health = number(runtime, "player2_max_health").unwrap_or(two.max_health);
            two.dead = runtime.get("player2_dead").map_or(two.dead, Value::truthy);
        }
        let combat = &mut self.monsters.combat;
        for n in list(rust, "noises").iter().filter_map(Value::as_object) {
            let time = number(n, "time").and_then(rebase);
            if let (Some(pos), Some(time)) = (point(n, "pos"), time) {
                combat.noise.events.push(NoiseEvent {
                    pos,
                    time,
                    source: n.get("source").and_then(Value::as_str).unwrap_or("").into(),
                    loudness: number(n, "loudness").unwrap_or(1.0),
                });
            }
        }

        if runtime.contains_key("fired_once_triggers") {
            let keys = list(runtime, "fired_once_triggers").iter();
            let keys = keys.filter(|v| matches!(v, Value::Int(_) | Value::Str(_) | Value::Bool(_)));
            self.gameplay
                .io
                .triggers
                .restore_fired_once(keys.map(TriggerKey::from_value));
        }
        if let Some(name) = runtime.get("camera_mode").and_then(Value::as_str) {
            self.set_camera_mode(crate::play_camera::CameraMode::parse(name).unwrap_or_default());
        }
        if let Some(text) = runtime.get("current_hud_message").and_then(Value::as_str) {
            self.players.hud.set_message(text);
        }
        let last_shot = number(rust, "last_shot").and_then(rebase);
        self.players.arms.restore(runtime, last_shot);
        let last_bite = number(rust, "last_bite").and_then(rebase);
        self.players.arms.last_bite = last_bite.unwrap_or(f64::NEG_INFINITY);
        restore_haste(&mut self.players, rust, rebase);
        self.players.keys = text_set(runtime, "collected_keys");

        self.restore_movers(world, runtime, brush_ids);
        self.texture_lights
            .restore(world, &mut self.write_log, runtime.get("texture_lights"));
        self.sky_cycle
            .restore(world, &mut self.write_log, runtime.get("sky_cycle"));
        // Nobody holds the game's keys now: the next tick says they are up.
        for (p, down) in self.players.iter_mut().zip(list(rust, "game_keys_down")) {
            let down = down.as_array().map_or(&[][..], Vec::as_slice);
            for key in down
                .iter()
                .filter_map(|k| crate::game_keys::named(k.as_str()?))
            {
                p.keys_down.push(key);
                p.input.game_key(key, false);
            }
        }
        self.smoke = crate::smoke::Clouds::restore(rust.get("smoke"));
        self.world_speed = number(rust, "world_speed")
            .map_or(1.0, |v| v.clamp(SLOWEST_WORLD, fio_ai::props::MOST_SPEED));
        if let Some(saved) = object(runtime, "light_paths") {
            self.gameplay.state.light_paths.restore(world, saved);
        }
        if let Some(saved) = object(runtime, "rotations") {
            for r in self.gameplay.state.rotations.items_mut() {
                if let Some(entry) = object(saved, &thing_id(world, r.handle)) {
                    r.motion.restore(entry);
                }
            }
            self.follow_models(world);
        }
        if let Some(saved) = runtime.get("explosions") {
            self.restore_explosions(world, saved);
        }
        self.restore_debris(world, list(rust, "debris"));

        if let Some(saved) = object(runtime, "monster_states") {
            let by_id: Vec<(String, Handle)> = self
                .monsters
                .handles()
                .iter()
                .map(|&h| (thing_id(world, h), h))
                .collect();
            let states = by_id
                .iter()
                .filter(|(id, _)| !id.is_empty())
                .filter_map(|(id, h)| {
                    Some((*h, MonsterState::from_map(object(saved, id)?, rebase)))
                });
            let states: Vec<_> = states.collect();
            let before = self.logged_monsters(world);
            self.monsters.ai.restore_states(world, states);
            for (h, was) in before {
                self.write_log
                    .record_direct(world, ObjectRef::Thing(h), &was, false);
            }
        }

        // Every id and list as the restored world has them.
        self.index.rebuild(world);
        let io = &mut self.gameplay.io;
        io.timing.clear_timers();
        for (key, state) in object(runtime, "timer_states").unwrap_or(&none).iter() {
            if let Some(state) = state.as_object() {
                let state = io.timing.saved_timer_state(state);
                io.timing.set_timer_state(key, state);
            }
        }
        if runtime.contains_key("pending_io_events") {
            // An empty list clears the queue too (Rust-only: Python lets
            // what was queued after the save fire into the restored game).
            let text = |m: &Map, k: &str| {
                m.get(k)
                    .filter(|v| v.truthy())
                    .map(py_str)
                    .unwrap_or_default()
            };
            let saved = list(runtime, "pending_io_events");
            let due = list(rust, "fire_times");
            let exact = number(rust, "io_clock").filter(|_| due.len() == saved.len());
            if let Some(clock) = exact {
                io.current_time = clock;
            }
            let events = saved
                .iter()
                .zip(0..)
                .filter_map(|(v, i)| Some((v.as_object()?, i)));
            let when = |m: &Map, i: usize| {
                let left = io.current_time + number(m, "remaining").unwrap_or(0.0).max(0.0);
                let due = exact.and(due.get(i)).and_then(Value::as_f64);
                due.filter(|t| (t - left).abs() < 1e-6).unwrap_or(left)
            };
            let events = events.map(|(m, i)| PendingEvent {
                fire_time: when(m, i),
                target_name: text(m, "target_name"),
                input_name: text(m, "input"),
                parameter: text(m, "parameter"),
                source_name: text(m, "source_name"),
                target_id: text(m, "target_id"),
                source_id: text(m, "source_id"),
                activator_id: text(m, "activator_id"),
                player: number(m, "player").map_or(0, |id| id as u32),
            });
            let events: Vec<PendingEvent> = events.collect();
            io.set_pending_events(events);
        }
        self.restore_rust(world, rust);
    }

    /// Doors, movers and path followers: where each is, then its state.
    fn restore_movers(
        &mut self,
        world: &mut World,
        runtime: &Map,
        brush_ids: Option<&[Option<String>]>,
    ) {
        let none = Map::new();
        let places = object(runtime, "moving_brushes").unwrap_or(&none);
        let live: HashMap<String, Handle> = world
            .brushes
            .records
            .iter()
            .enumerate()
            .filter(|(_, r)| truthy(r, "is_mover") || truthy(r, "is_door"))
            .map(|(r, rec)| (id_of(rec), world.brushes.handle(r)))
            .filter(|(id, _)| !id.is_empty())
            .collect();
        for (id, entry) in places.iter() {
            let (Some(&h), Some(entry)) = (live.get(id.as_str()), entry.as_object()) else {
                continue;
            };
            let Some(at) = point(entry, "pos") else {
                continue;
            };
            let movers = &mut self.gameplay.state.movers;
            movers.restore_placement(h, at, number(entry, "rot").unwrap_or(0.0));
            if let Some(on) = entry.get("start_on") {
                let differs = world
                    .brushes
                    .record(h)
                    .is_some_and(|r| truthy(r, "start_on") != on.truthy());
                if differs {
                    let on = Value::Bool(on.truthy());
                    self.write_log.write_keys(
                        world,
                        ObjectRef::Brush(h),
                        &["start_on"],
                        false,
                        |m| {
                            m.insert("start_on", on);
                        },
                    );
                    self.gameplay.state.movers.resync(world, &self.solver, h);
                }
            }
        }
        // Which brush a saved index was: a Rust save says so; else the
        // saved level's own brush list; else the index is the brush's.
        let by_index: HashMap<i64, &str> = places
            .iter()
            .filter_map(|(id, e)| Some((e.get("index")?.as_i64()?, id.as_str())))
            .collect();
        let brush = |key: &str| -> Option<Handle> {
            let i: i64 = key.trim().parse().ok()?;
            let id = by_index.get(&i).copied().or_else(|| {
                let ids = brush_ids?;
                ids.get(usize::try_from(i).ok()?)?.as_deref()
            });
            match id {
                Some(id) => live.get(id).copied(),
                None => {
                    let r = usize::try_from(i)
                        .ok()
                        .filter(|r| *r < world.brushes.len())?;
                    Some(world.brushes.handle(r))
                }
            }
        };
        let id = |h: Handle| world.brushes.record(h).map(id_of).unwrap_or_default();
        let placed = |h: Handle| places.contains_key(&id(h));
        let known = |h: Handle| places.is_empty() || placed(h);
        let movers = &mut self.gameplay.state.movers;
        if let Some(saved) = object(runtime, "mover_path_states") {
            movers.restore_paths(saved, brush);
        }
        movers.restore_doors(
            object(runtime, "door_states").unwrap_or(&none),
            brush,
            placed,
        );
        movers.restore_movers(
            object(runtime, "mover_states").unwrap_or(&none),
            brush,
            known,
        );
        // A door changed by the load did not just start to move: no sound.
        self.gameplay.state.door_codes = None;
    }

    fn logged_monsters(&self, world: &World) -> Vec<(Handle, Map)> {
        let rows = self
            .monsters
            .handles()
            .iter()
            .filter_map(|&h| Some((h, world.things.row(h)?)));
        rows.map(|(h, r)| (h, world.things.props[r].clone()))
            .collect()
    }

    /// The `runtime.rust` block (each entry on its own; none is needed).
    fn restore_rust(&mut self, world: &mut World, rust: &Map) {
        self.restore_navigation(world, object(rust, "navigation"));
        let since = rust.get("since_step").and_then(Value::as_f64);
        self.props.soma.set_since_step(since.unwrap_or(0.0));
        let waiting = rust.get("to_settle").and_then(Value::as_array);
        let waiting: std::collections::HashSet<&str> = (waiting.into_iter().flatten())
            .filter_map(Value::as_str)
            .collect();
        if !waiting.is_empty() {
            for (row, &h) in self.props.things.iter().enumerate() {
                if waiting.contains(thing_id(world, h).as_str()) {
                    self.props.soma.pending_settle[row] = true;
                    self.props.soma.settle_due = true;
                }
            }
        }
        let io = &mut self.gameplay.io;
        if let Some(random) = object(rust, "random") {
            let word = |k: &str| random.get(k).and_then(Value::as_str)?.parse().ok();
            self.seed = word("seed").unwrap_or(self.seed);
            if let Some(state) = word("logic") {
                io.random = fio_dice::Random::new(state);
            }
        }
        io.gate_inputs.clear();
        let none = Map::new();
        for (key, signals) in object(rust, "gate_inputs").unwrap_or(&none).iter() {
            let signals = signals.as_array().map_or(&[][..], Vec::as_slice);
            let signals = signals
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect();
            io.gate_inputs.insert(key.to_string(), signals);
        }
        if !rust.is_empty() {
            restore_hints(&mut self.players.hud, rust);
            let index = &self.index;
            io.triggers
                .restore_saved(object(rust, "triggers").unwrap_or(&none), |id| {
                    let e = index.find_by_id(world, id)?;
                    let ObjectRef::Thing(h) = index.object(e)? else {
                        return None;
                    };
                    let monster = &*world.things.kind[world.things.row(h)?] == "monster";
                    let category = if monster {
                        ActorCategory::Monsters
                    } else {
                        ActorCategory::Props
                    };
                    Some(Contact {
                        category,
                        entity: Some(e),
                        player: 0,
                    })
                });
        }
        let mut fades = Vec::new();
        for (id, f) in object(rust, "light_fades").unwrap_or(&none).iter() {
            let (Some(e), Some(f)) = (self.index.find_by_id(world, id), f.as_object()) else {
                continue;
            };
            let n = |k: &str| number(f, k);
            if let (Some(from), Some(to), Some(gone), Some(all)) =
                (n("from"), n("to"), n("elapsed"), n("duration"))
            {
                fades.push(LightFade::saved(
                    e,
                    from,
                    to,
                    gone,
                    all,
                    truthy(f, "end_off"),
                ));
            }
        }
        let nominal = object(rust, "light_nominal").unwrap_or(&none);
        let nominal = nominal
            .iter()
            .filter_map(|(id, v)| Some((self.index.find_by_id(world, id)?, v.as_f64()?)));
        io.timing.restore_fades(fades, nominal.collect());

        let things: HashMap<String, Handle> = (0..world.things.len())
            .map(|r| (id_of(&world.things.props[r]), world.things.handle(r)))
            .filter(|(id, _)| !id.is_empty())
            .collect();
        let rows = |key: &str| -> Vec<(Handle, f64)> {
            let saved = object(rust, key).unwrap_or(&none);
            let rows = saved
                .iter()
                .filter_map(|(id, left)| Some((*things.get(id.as_str())?, left.as_f64()?)));
            rows.filter(|(_, left)| left.is_finite()).collect()
        };
        let (mut waits, fades) = (rows("respawns"), rows("respawn_fades"));
        if rust.is_empty() {
            // A Python save: an item that comes back waits its whole time.
            let t = &world.things;
            waits = (0..t.len())
                .filter(|&r| truthy(&t.props[r], "collect_respawns"))
                .map(|r| {
                    (
                        t.handle(r),
                        number(&t.props[r], "collect_respawn_time").unwrap_or(20.0),
                    )
                })
                .collect();
        }
        self.pickups
            .restored(world, waits, fades, rows("over_health"));
        self.pickups.resume_goals(world);

        // Without the block every connection could fire again, as Python.
        if !rust.is_empty() {
            self.index.reset_connections();
        }
        for (id, fired) in object(rust, "fired_connections").unwrap_or(&none).iter() {
            let Some(conns) = self
                .index
                .find_by_id(world, id)
                .and_then(|e| self.index.connections_mut(e))
            else {
                continue;
            };
            for i in fired
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64)
            {
                if let Some(c) = usize::try_from(i).ok().and_then(|i| conns.get_mut(i)) {
                    c.fired = c.fire_once;
                }
            }
        }
        let moves = |key: &str| {
            let rows = object(rust, key).unwrap_or(&none).iter();
            rows.filter_map(|(id, v)| Some((*things.get(id.as_str())?, v)))
        };
        for (id, v) in object(rust, "at_rest").unwrap_or(&none).iter() {
            let row = |id: &str| self.props.row_of(*things.get(id)?);
            let Some(row_) = row(id.as_str()) else {
                continue;
            };
            let v = v.as_array().map_or(&[][..], |v| v);
            let on = v.get(1).and_then(Value::as_str).and_then(row);
            let grounded = v.first().is_some_and(Value::truthy);
            self.props.soma.lay_to_rest(row_, grounded, on);
        }
        let steps = object(rust, "ai").and_then(|m| m.get("steps"));
        if let Some(n) = steps.and_then(Value::as_i64) {
            self.monsters.ai.restore_steps(n.max(0) as u64);
        }
        self.monsters
            .ai
            .restore_moves(moves("chase_stuck"), moves("knockback"));
        self.monsters
            .ai
            .restore_errands(moves("errands"), |id| things.get(id).copied());
        for (id, target) in object(rust, "aggro").unwrap_or(&none).iter() {
            let target = target.as_str().and_then(|t| things.get(t));
            if let (Some(&h), Some(&t)) = (things.get(id.as_str()), target) {
                let o = ObjectRef::Thing(h);
                self.write_log
                    .write_keys(world, o, &["_aggro_target"], false, |m| {
                        m.insert("_aggro_target", Value::Int(owner_key(t)));
                    });
            }
        }
        for (id, body) in object(rust, "brush_bodies").unwrap_or(&none).iter() {
            let (Some(e), Some(body)) = (self.index.find_by_id(world, id), body.as_object()) else {
                continue;
            };
            let turn: Vec<f64> = list(body, "orientation")
                .iter()
                .filter_map(Value::as_f64)
                .collect();
            let (Some(centre), Ok(turn)) = (point(body, "centre"), <[f64; 4]>::try_from(turn))
            else {
                continue;
            };
            if let Some(row) = self
                .index
                .brush_handle(e)
                .and_then(|h| self.props.row_of_brush(h))
            {
                self.props.restore_brush_body(world, row, centre, turn);
            }
        }
        self.explosions.serial = number(rust, "thrown").map_or(0, |n| n as u64);
        // The monsters think every other tick: keep to the save's beat.
        if let Some(ticks) = number(rust, "ticks") {
            if (ticks as u64) % 2 != self.ticks % 2 {
                self.ticks += 1;
            }
        }
    }

    /// Everything derived from the world, once it has been put back:
    /// `build_entity_caches` and `notify_authored_visibility_changed`.
    fn settle_restored(&mut self, world: &mut World) {
        self.gameplay.relist(world, &self.index);
        self.monsters.resync(world);
        self.grid
            .sync(world, &self.gameplay.state.movers, &self.solver);
        self.props.movers_loaded = true;
        self.portals.rebuild_links(world);
        self.portals.sync(world);
        self.stream_restored(world);
        self.explosions
            .effects
            .project(world, &mut self.monsters.combat.rng);
        // Drawn where it is, not on its way there.
        self.motion.reset();
        for p in self.players.iter_mut() {
            p.prev_eye_pos = crate::session::eye_of(&p.body).pos;
            p.passage = None;
            p.last = Default::default();
        }
    }
}

/// One thing's properties as a whole record says (`complete=True`). Only
/// what differs is written, so a thing the save does not change costs a
/// comparison.
pub(crate) fn overlay_thing(world: &mut World, log: &mut WriteLog, h: Handle, saved: &Map) {
    let Some(r) = world.things.row(h) else { return };
    let live = &world.things.props[r];
    let saved = &*plain(saved);
    // A number that names a monster of another session names none here.
    let theirs = |k: &str, v: &Value| session_key(k) || (k == "_aggro_target" && !v.is_null());
    let differs = saved
        .iter()
        .any(|(k, v)| !theirs(k, v) && live.get(k) != Some(v))
        || live.keys().any(|k| dropped(k, saved))
        || live.contains_key("_aggro_target")
        || FLAGS.iter().any(|k| truthy(live, k) != truthy(saved, k));
    if !differs {
        return;
    }
    let o = ObjectRef::Thing(h);
    log.begin(world, o, false);
    if let Some(live) = world.thing_props_mut(h) {
        for (k, v) in saved.iter().filter(|(k, v)| !theirs(k, v)) {
            if live.get(k) != Some(v) {
                live.insert(k.clone(), v.clone());
            }
        }
        live.retain(|k, _| !dropped(k, saved) && k != "_aggro_target");
        for k in FLAGS {
            overlay_flag(live, k, truthy(saved, k));
        }
    }
    log.flush_one(world, o);
}

/// One brush's gameplay state: `hidden`, `tint`, a gravity volume's keys
/// and its GUI screens.
fn overlay_brush(world: &mut World, log: &mut WriteLog, h: Handle, saved: &Map) {
    let Some(live) = world.brushes.record(h) else {
        return;
    };
    let saved = &*plain(saved);
    let whole = truthy(saved, "is_gravity_volume");
    let keys = || {
        doc::BRUSH_OVERLAY_KEYS
            .into_iter()
            .filter(|k| *k != "hidden")
    };
    let goes = |k: &str| !saved.contains_key(k) && (!doc::is_gravity_key(k) || whole);
    let faces = live.get("gui_faces").filter(|v| v.truthy());
    let faces = faces
        .zip(doc::gui_state_of(saved))
        .and_then(|(faces, state)| {
            // Only a screen play has changed is written.
            if doc::gui_runtime_state(faces).as_ref() == Some(&state) {
                return None;
            }
            let mut faces = faces.clone();
            doc::restore_gui_state(&mut faces, &state).then_some(faces)
        });
    let hidden = truthy(saved, "hidden");
    let differs = faces.is_some()
        || truthy(live, "hidden") != hidden
        || keys().any(|k| match saved.get(k) {
            Some(v) => live.get(k) != Some(v),
            None => goes(k) && live.contains_key(k),
        });
    if !differs {
        return;
    }
    let o = ObjectRef::Brush(h);
    log.begin(world, o, false);
    if let Some(live) = world.brush_record_mut(h) {
        for k in keys() {
            match saved.get(k) {
                Some(v) => {
                    live.insert(k, v.clone());
                }
                None if goes(k) => {
                    live.remove(k);
                }
                None => {}
            }
        }
        overlay_flag(live, "hidden", hidden);
        if let Some(faces) = faces {
            live.insert("gui_faces", faces);
        }
    }
    log.flush_one(world, o);
}
