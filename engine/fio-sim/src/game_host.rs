//! The simulation's side of a game's own code ([`fio_game`]): what its
//! [`Host`](fio_game::Host) answers with, and when the code is called.
//!
//! A tick calls it in two places, both in `PlaySession::run_tick`:
//!
//! * before the first tick, `start` (the map's start outputs have fired);
//! * at the end of every tick, a cinematic's too, each event in the order it
//!   happened, then `tick`. The I/O, the players, the physics and the
//!   triggers of the tick have run, and what the code asks for now is in the
//!   frame the tick shows. (The monsters think after it: what comes of that
//!   is told next tick.)
//!
//! The code is out of the session while it runs, so nothing it asks for can
//! call it again: an output its own input fires is told next tick. What it
//! asks for is done as it asks, in that order; a command is only queued, for
//! the application to run as it runs a LogicCommand's, by the same gate.
//!
//! A world without a game never gets past one look at `game`.
//!
//! **Streaming.** An object paged out ([`crate::streaming::paging`]) is there
//! all the same: `find` lists it, `position` and `near` have it without the disk, and
//! asking for more (a property, an input, a walk) brings its record back,
//! waiting for it, and keeps it in memory from then on. So the answers are
//! those of a world that is all in memory.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fio_format::own_paths::OwnPaths;
use fio_format::validation::WORLD_COORDINATE_LIMIT;
use fio_game::{Event, Game, NearAnswer, RayHit};
use fio_json::{Map, Value};
use fio_logic::commands::user_only;
use fio_logic::manager::{authored_flag, set_authored_flag, IoHost, IoManager};
use fio_logic::values::{format_value, load_json_value};
use fio_logic::{player_word, PLAYER_TOKEN};
use fio_math::DVec3;
use fio_physics::grid::scenery_index;
use fio_world::reach::in_world;
use fio_world::{Handle, Kind, ObjectRef, World};

mod ground;
mod near;

use crate::io_host::{Host as LogicHost, Parts};
use crate::session::{PlaySession, TICK_DT};

/// Where a save keeps the game's part, in `runtime.rust`.
pub(crate) const GAME_KEY: &str = "game";

/// Events kept for one telling: past them the newest are lost, and said so.
const MOST_EVENTS: usize = 4096;
/// And what they hold, in bytes: a value may be long.
const MOST_EVENT_BYTES: usize = 4 << 20;
/// The latest a game's clock can be, whatever a save says: some millions of
/// years.
const LATEST: u64 = 1 << 53;
/// Pairs of a source and an output that can be listened to.
const MOST_LISTENS: usize = 16_384;
/// Commands waiting for the console, and lines for it.
const MOST_COMMANDS: usize = 1024;
const MOST_LINES: usize = 1024;
/// The longest line, in bytes.
const LONGEST_LINE: usize = 4096;
/// How far a ray goes.
pub const LONGEST_RAY: f64 = 65_536.0;

/// The outputs the game listens to, and what of them it has yet to hear.
#[derive(Debug, Default)]
pub(crate) struct Heard {
    /// By source (`""`: any), the outputs in lower case (`""`: every one).
    listens: BTreeMap<String, BTreeSet<String>>,
    /// How many pairs those are.
    pairs: usize,
    events: Vec<Event>,
    /// What those hold.
    bytes: usize,
    lost: usize,
}

/// The bytes of text `e` holds.
fn held(e: &Event) -> usize {
    match e {
        Event::Output {
            source,
            output,
            value,
            activator,
        } => source.len() + output.len() + value.len() + activator.len(),
        Event::Key { player, key, .. } => player.len() + key.len(),
    }
}

impl Heard {
    pub(crate) fn wants(&self, source: &str, output: &str) -> bool {
        [source, ""].iter().any(|s| {
            self.listens
                .get(*s)
                .is_some_and(|outputs| outputs.contains(output) || outputs.contains(""))
        })
    }

    pub(crate) fn push(
        &mut self,
        source: &str,
        output: &str,
        value: Option<&str>,
        activator: String,
    ) {
        let bytes = source.len() + output.len() + value.map_or(0, str::len) + activator.len();
        if self.events.len() >= MOST_EVENTS || self.bytes + bytes > MOST_EVENT_BYTES {
            self.lost += 1;
            return;
        }
        self.bytes += bytes;
        self.events.push(Event::Output {
            source: source.to_string(),
            output: output.to_string(),
            value: value.unwrap_or_default().to_string(),
            activator,
        });
    }

    /// False when there are too many.
    fn listen(&mut self, source: &str, output: &str) -> bool {
        let output = output.to_lowercase();
        if self
            .listens
            .get(source)
            .is_some_and(|outputs| outputs.contains(&output))
        {
            return true;
        }
        if self.pairs >= MOST_LISTENS {
            return false;
        }
        self.pairs += 1;
        self.listens
            .entry(source.to_string())
            .or_default()
            .insert(output)
    }
}

/// What the session keeps for the game besides the code itself.
#[derive(Debug, Default)]
pub(crate) struct GameRun {
    started: bool,
    /// Ticks the game has been called for: its clock.
    ticks: u64,
    /// The state of its random numbers, a stream of its own: what it draws
    /// changes nothing else in Play.
    random: u64,
    /// A loaded save's part for a game this session does not have (yet).
    kept: Option<Value>,
    ground: ground::Ground,
    /// How far from a monster's place a ray can still meet it, at most: for
    /// rays asked for one after another. Forgotten when a size may change.
    widest: Option<f64>,
    lines: Vec<(&'static str, String)>,
    /// What the session's `game_events` hold (but for the keys since).
    event_bytes: usize,
    /// How the paths of the project begin that the game is not told.
    own_paths: Option<(PathBuf, OwnPaths)>,
    /// What the game remembers from play to play, and whether that is new
    /// ([`PlaySession::take_game_memory`]). Not in a save: what was learned
    /// since is not unlearned by loading one.
    memory: Arc<str>,
    learned: bool,
    /// A save is being captured whose [`KeptApart`] is this.
    apart: Option<KeptApart>,
}

/// What a game's code has a save keep, which may be 16 MB, before it is
/// text: making it that is the larger part of its cost, and can be done on
/// the thread that writes the file ([`KeptApart::put_in`]).
#[derive(Debug, Default)]
#[must_use = "the save is not whole without it"]
pub struct KeptApart(Option<Vec<u8>>);

impl KeptApart {
    /// Into the save it was captured with.
    pub fn put_in(self, save: &mut Map) {
        let Some(state) = self.0 else { return };
        let mut at = Some(save);
        for key in ["runtime", crate::savegame::RUST_KEY, GAME_KEY] {
            at = at.and_then(|m| m.get_mut(key)?.as_object_mut());
        }
        if let Some(game) = at {
            game.insert("state", Value::Str(crate::base64::encode(&state)));
        }
    }
}

impl GameRun {
    /// `text` without where the project at `root` lies on this computer.
    fn untold(&mut self, root: &Path, text: String) -> String {
        if !text.contains(['/', '\\']) {
            return text;
        }
        if self.own_paths.as_ref().is_none_or(|(of, _)| of != root) {
            self.own_paths = Some((root.to_path_buf(), OwnPaths::new(root)));
        }
        let mut text = Value::Str(text);
        if let Some((_, own)) = &self.own_paths {
            own.inside(&mut text);
        }
        match text {
            Value::Str(text) => text,
            _ => String::new(),
        }
    }

    fn say(&mut self, category: &'static str, mut line: String) {
        if self.lines.len() >= MOST_LINES {
            return;
        }
        if line.len() > LONGEST_LINE {
            let end = (0..=LONGEST_LINE).rev().find(|&i| line.is_char_boundary(i));
            line.truncate(end.unwrap_or(0));
        }
        self.lines.push((category, line));
    }

    fn draw(&mut self) -> f64 {
        let mut random = fio_dice::Random::new(self.random);
        let drawn = random.unit();
        self.random = random.state();
        drawn
    }
}

/// The text `value` as `setprop` stores it over `current`: a flag (absent or
/// a bool) takes true/false as a bool, else `bool("false")` would hide it. A
/// number stays one (Rust only: Python leaves its text).
pub fn as_stored(current: Option<&Value>, value: &str) -> Value {
    let lower = value.to_lowercase();
    if matches!(current, None | Some(Value::Bool(_))) && (lower == "true" || lower == "false") {
        return Value::Bool(lower == "true");
    }
    let number = value.parse::<f64>().ok().filter(|v| v.is_finite());
    match (current, value.parse::<i64>(), number) {
        (Some(Value::Int(_)), Ok(n), _) => Value::Int(n),
        (Some(Value::Int(_) | Value::Float(_)), _, Some(v)) => Value::Float(v),
        _ => Value::Str(value.to_string()),
    }
}

/// Keys that are not the game's to write: what an object is and is wired
/// to, and what the engine keeps for itself.
pub fn protected(key: &str) -> bool {
    key.is_empty()
        || key.starts_with('_')
        || matches!(key, "id" | "type" | "io_connections" | "bw_active")
}

/// The list `text` gives for the list `now`: as long, and numbers.
fn list_for(now: &[Value], text: &str) -> Option<Value> {
    let v = fio_json::parse(text).ok()?;
    let sane = |v: &Value| {
        matches!(v, Value::Int(_) | Value::Float(_))
            && v.as_f64()
                .is_some_and(|v| v.abs() <= WORLD_COORDINATE_LIMIT)
    };
    let good = v
        .as_array()
        .is_some_and(|a| a.len() == now.len() && a.iter().all(sane));
    good.then_some(v)
}

/// The word for the player at `place`.
fn word_at(s: &PlaySession, place: usize) -> String {
    match place {
        0 => PLAYER_TOKEN.to_string(),
        _ => format!("{PLAYER_TOKEN}{}", s.players[place].id),
    }
}

impl PlaySession {
    /// What the game's code said since the last call, and why it stopped if
    /// it did, as console lines: `(category, text)`.
    pub fn take_game_log(&mut self) -> Vec<(&'static str, String)> {
        std::mem::take(&mut self.game_run.lines)
    }

    /// The outputs heard so far put with the other events, in their place.
    pub(crate) fn hear_outputs(&mut self) {
        let Some(h) = self.gameplay.state.heard.as_mut() else {
            return;
        };
        h.bytes = 0;
        for mut e in std::mem::take(&mut h.events) {
            if let Event::Output { value, .. } = &mut e {
                *value = self.game_run.untold(&self.root, std::mem::take(value));
            }
            let bytes = self.game_run.event_bytes + held(&e);
            if self.game_events.len() >= MOST_EVENTS || bytes > MOST_EVENT_BYTES {
                h.lost += 1;
            } else {
                self.game_run.event_bytes = bytes;
                self.game_events.push(e);
            }
        }
        if h.lost > 0 {
            let lost = std::mem::take(&mut h.lost);
            let line =
                format!("More happened in a tick than a game can be told: {lost} events were lost");
            self.game_run.say("Error", line);
        }
    }

    /// Before the first tick the game is there for: what a loaded save kept
    /// of it, else its `start`.
    pub(crate) fn game_begins(&mut self, world: &mut World) {
        if self.game.is_none() || self.game_run.started && self.game_run.kept.is_none() {
            return;
        }
        if let Some(kept) = self.game_run.kept.take() {
            self.give_back_game(world, &kept);
        }
        if self.game_run.started {
            return;
        }
        self.game_run.started = true;
        if self.game_run.random == 0 {
            self.game_run.random = self.monsters.combat.rng.clone().getrandbits(64);
        }
        self.with_game(world, |game, host| game.start(host));
    }

    /// What the game remembered in the play before: to be said before the
    /// first tick.
    pub fn set_game_memory(&mut self, text: &str) {
        self.game_run.memory = text.into();
    }

    /// What the game remembers at the moment.
    pub fn game_memory(&self) -> &Arc<str> {
        &self.game_run.memory
    }

    /// What the game has had Fio remember in this play, once; `None`:
    /// nothing new.
    pub fn take_game_memory(&mut self) -> Option<Arc<str>> {
        let new = std::mem::take(&mut self.game_run.learned);
        new.then(|| self.game_run.memory.clone())
    }

    /// The end of a tick: its events, then `tick`.
    pub(crate) fn game_turn(&mut self, world: &mut World) {
        if self.game.is_none() {
            self.game_events.clear();
            self.game_run.event_bytes = 0;
            return;
        }
        self.hear_outputs();
        self.game_run.ticks = (self.game_run.ticks + 1).min(LATEST);
        let events = std::mem::take(&mut self.game_events);
        self.game_run.event_bytes = 0;
        self.with_game(world, |game, host| {
            for event in &events {
                game.event(host, event);
                if !game.running() {
                    return;
                }
            }
            game.tick(host, TICK_DT);
        });
    }

    /// Call the game, out of the session meanwhile. One that has stopped is
    /// not called, and why it did is said once.
    fn with_game(&mut self, world: &mut World, call: impl FnOnce(&mut dyn Game, &mut Host<'_>)) {
        let Some(mut game) = self.game.take() else {
            return;
        };
        if game.running() {
            self.game_run.widest = None;
            call(&mut *game, &mut Host { s: self, world });
            self.players.act_as(0);
        }
        if let Some(why) = game.take_fault() {
            let code = fio_game::CODE_PATH;
            self.game_run.say(
                "Error",
                format!("The game's code ({code}) stopped: {why}. The world goes on without it."),
            );
        }
        if !game.running() {
            self.gameplay.state.heard = None;
        }
        // What its own calls raised comes before all that is still to happen.
        self.hear_outputs();
        self.game = Some(game);
    }

    /// `capture` (`capture_save` or `capture_cells`), with what the game's
    /// code has it keep apart from it, for [`KeptApart::put_in`].
    pub fn capture_apart<T>(&mut self, capture: impl FnOnce(&mut Self) -> T) -> (T, KeptApart) {
        self.game_run.apart = Some(KeptApart::default());
        let save = capture(self);
        (save, self.game_run.apart.take().unwrap_or_default())
    }

    /// The game's part of a save; none without a game that runs.
    pub(crate) fn capture_game(&mut self) -> Option<Value> {
        let run = &mut self.game_run;
        if run.kept.is_some() || !run.started {
            return run.kept.clone();
        }
        let game = self.game.as_mut().filter(|g| g.running())?;
        let state = game.save();
        self.hear_outputs();
        let text = |s: &str| Value::Str(s.to_string());
        let mut out = Map::new();
        out.insert("ticks", Value::Int(self.game_run.ticks as i64));
        out.insert("random", Value::Int(self.game_run.random as i64));
        let listens = self.gameplay.state.heard.iter().flat_map(|h| &h.listens);
        let listens = listens.flat_map(|(s, outputs)| {
            outputs
                .iter()
                .map(move |o| Value::Array(vec![text(s), text(o)]))
        });
        out.insert("listens", Value::Array(listens.collect()));
        let events = self.game_events.iter().map(|e| {
            Value::Array(match e {
                Event::Output {
                    source,
                    output,
                    value,
                    activator,
                } => {
                    vec![text(source), text(output), text(value), text(activator)]
                }
                Event::Key { player, key, down } => {
                    vec![text(player), text(key), Value::Bool(*down)]
                }
            })
        });
        out.insert("events", Value::Array(events.collect()));
        match self.game_run.apart.as_mut() {
            _ if state.is_empty() => {}
            Some(apart) => apart.0 = Some(state),
            None => {
                out.insert("state", Value::Str(crate::base64::encode(&state)));
            }
        }
        Some(Value::Object(out))
    }

    /// A save has been put back: its part goes to the game, or waits for
    /// one. A save without it leaves the game as it is.
    pub(crate) fn restore_game(&mut self, world: &mut World, saved: Option<&Value>) {
        self.game_events.clear();
        self.game_run.event_bytes = 0;
        if let Some(h) = self.gameplay.state.heard.as_mut() {
            (h.events.clear(), h.lost = 0, h.bytes = 0);
        }
        self.game_run.kept = None;
        match saved.filter(|v| v.as_object().is_some()) {
            Some(saved) if self.game.is_some() => self.give_back_game(world, saved),
            saved => self.game_run.kept = saved.cloned(),
        }
    }

    /// A game given back what it saved has begun: it is not started. One
    /// that saved nothing is, unless it has been.
    fn give_back_game(&mut self, world: &mut World, saved: &Value) {
        let Some(saved) = saved.as_object() else {
            return;
        };
        let int = |k: &str| saved.get(k).and_then(Value::as_i64).unwrap_or(0);
        self.game_run.ticks = (int("ticks").max(0) as u64).min(LATEST);
        self.game_run.random = int("random") as u64;
        let list = |k: &str| {
            saved
                .get(k)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_array)
        };
        let mut heard = Heard::default();
        for l in list("listens") {
            if let [Value::Str(source), Value::Str(output)] = &l[..] {
                heard.listen(source, output);
            }
        }
        self.gameplay.state.heard = (!heard.listens.is_empty()).then(|| Box::new(heard));
        let events = list("events").filter_map(|e| {
            Some(match &e[..] {
                [Value::Str(source), Value::Str(output), Value::Str(value), Value::Str(activator)] => Event::Output {
                    source: source.clone(),
                    output: output.clone(),
                    value: value.clone(),
                    activator: activator.clone(),
                },
                [Value::Str(player), Value::Str(key), Value::Bool(down)] => {
                    Event::Key { player: player.clone(), key: key.clone(), down: *down }
                }
                _ => return None,
            })
        });
        let mut bytes = 0;
        self.game_events = events
            .take(MOST_EVENTS)
            .take_while(|e| {
                bytes += held(e);
                bytes <= MOST_EVENT_BYTES
            })
            .collect();
        self.game_run.event_bytes = self.game_events.iter().map(held).sum();
        let Some(state) = saved.get("state") else {
            return;
        };
        self.game_run.started = true;
        match state.as_str().and_then(crate::base64::decode) {
            Some(state) => self.with_game(world, |game, host| game.load(host, &state)),
            None => self.game_run.say(
                "Error",
                "What the save keeps for the game's code is damaged: it was not given back".into(),
            ),
        }
    }

    /// The I/O system's view of the session, and its manager.
    pub(crate) fn logic<'a>(
        &'a mut self,
        world: &'a mut World,
    ) -> (LogicHost<'a>, &'a mut IoManager) {
        let parts = Parts {
            world,
            index: &mut self.index,
            writes: &mut self.write_log,
            players: &mut self.players,
            solver: &self.solver,
            cutscene: &mut self.cutscene,
            root: &self.root,
            grid: &self.grid,
        };
        (
            LogicHost::new(parts, &mut self.gameplay.state),
            &mut self.gameplay.io,
        )
    }

    /// The object whose UUID is `id`, its record in memory.
    fn here(&mut self, world: &mut World, id: &str) -> Option<ObjectRef> {
        let o = world.lookup_id(id)?;
        let away = match o {
            ObjectRef::Brush(h) => world.brushes.row(h).map(|r| world.brushes.is_away(r)),
            ObjectRef::Thing(h) => world.things.row(h).map(|r| world.things.is_away(r)),
        };
        if away? {
            self.stays(world, id);
        }
        Some(o)
    }

    /// Whether `who` is a player, or an object: then its record is in memory.
    fn anyone(&mut self, world: &mut World, who: &str) -> bool {
        match player_word(who) {
            Some(id) => self.players.named(id).is_some(),
            None => self.here(world, who).is_some(),
        }
    }

    /// What a unit ray meets first within `reach`.
    fn first_met(
        &mut self,
        world: &World,
        o: [f64; 3],
        d: [f64; 3],
        reach: f64,
        ignore: &str,
    ) -> Option<(f64, String)> {
        self.game_run.ground.follow(&self.grid);
        let past = world.lookup_id(ignore);
        let id_of = |o: ObjectRef| match o {
            ObjectRef::Brush(h) => world
                .brushes
                .row(h)
                .map(|r| world.brushes.ids[r].to_string()),
            ObjectRef::Thing(h) => world.things.row(h).map(|r| world.things.ids[r].to_string()),
        };
        // A row of the grid or a mesh: a brush, or a model's stand-in.
        let object = |h: Handle| match scenery_index(h) {
            Some(i) => self.scenery.get(i).map(|&t| ObjectRef::Thing(t)),
            None => Some(ObjectRef::Brush(h)),
        };
        let passed = |h: Handle| past.is_some() && object(h) == past;
        let mut far = reach;
        let mut met: Option<String> = None;
        if let Some((at, h)) = self.grid.raycast(o, d, far, passed) {
            (far, met) = (at, Some(object(h).and_then(id_of).unwrap_or_default()));
        }
        for m in self.meshes.there() {
            let (lo, hi) = m.bounds;
            let (lo, hi) = (lo.map(f64::from), hi.map(f64::from));
            if passed(m.source) || crate::combat::ray_box(o, d, lo, hi).is_none_or(|t| t >= far) {
                continue;
            }
            let at = crate::combat::ray_mesh(&m.triangles, o, d, far);
            if at < far {
                (far, met) = (
                    at,
                    Some(object(m.source).and_then(id_of).unwrap_or_default()),
                );
            }
        }
        if let Some(at) = self
            .game_run
            .ground
            .reader()
            .and_then(|mut g| g.met(DVec3::from_array(o), DVec3::from_array(d), far))
        {
            (far, met) = (at, Some(String::new()));
        }
        let body = self.props.soma.first_body_row(o, d, far, |i| {
            let e = self.props.entity(i);
            let taken = |h| {
                let row = world.things.row(h);
                row.is_none_or(|r| {
                    world.things.props[r]
                        .get("collect_collected")
                        .is_some_and(Value::truthy)
                })
            };
            !self.props.soma.held[i]
                && Some(e) != past
                && !matches!(e, ObjectRef::Thing(h) if taken(h))
        });
        if let Some((i, at)) = body.filter(|b| b.1 < far) {
            (far, met) = (at, id_of(self.props.entity(i)));
        }
        let t = &world.things;
        let widest = self.game_run.widest.unwrap_or_else(|| {
            let rows = self.monsters.handles().iter().filter_map(|&h| t.row(h));
            rows.fold(0.0, |most, r| {
                let ([_, y, _], radius) = crate::combat::hit_sphere([0.0; 3], &t.props[r]);
                f64::max(most, radius + y.abs())
            })
        });
        for &h in self.monsters.handles() {
            let Some(r) = t.row(h) else { continue };
            // Most are nowhere near the line.
            let to = t.pos[r] - DVec3::from_array(o);
            let along = to.dot(DVec3::from_array(d)).clamp(0.0, far);
            if (to - DVec3::from_array(d) * along).length_squared()
                > (widest + 1.0) * (widest + 1.0)
            {
                continue;
            }
            let p = &t.props[r];
            if past == Some(ObjectRef::Thing(h)) {
                continue;
            }
            if t.hidden(r) || p.get("dead").is_some_and(Value::truthy) {
                continue;
            }
            let (centre, radius) = crate::combat::hit_sphere(t.pos[r].to_array(), p);
            if let Some(at) = crate::combat::ray_sphere(o, d, centre, radius).filter(|at| *at < far)
            {
                (far, met) = (at, Some(t.ids[r].to_string()));
            }
        }
        let ignored = player_word(ignore)
            .and_then(|id| self.players.named(id))
            .map(|p| p.id);
        for (place, p) in self.players.iter().enumerate() {
            if p.vitals.dead || Some(p.id) == ignored {
                continue;
            }
            let (at, half) = (p.pos(), crate::portals::Portals::player_half(&p.body));
            let lo = std::array::from_fn(|k| at[k] - half[k]);
            let hi = std::array::from_fn(|k| at[k] + half[k]);
            if let Some(at) = crate::combat::ray_box(o, d, lo, hi).filter(|at| *at < far) {
                (far, met) = (at, Some(word_at(self, place)));
            }
        }
        self.game_run.widest = Some(widest);
        met.map(|what| (far, what))
    }
}

/// The session and its world, as the game's code may ask of them.
struct Host<'a> {
    s: &'a mut PlaySession,
    world: &'a mut World,
}

impl Host<'_> {
    /// A property as the map has it.
    fn property_text(&mut self, who: &str, key: &str) -> Option<String> {
        let o = self.s.here(self.world, who)?;
        // A LogicState's keys are those it keeps (`GetValue`).
        let e = self.s.index.lookup(o)?;
        if let Some(v) = self.s.index.logic_data(e).and_then(|d| d.get(key)) {
            return Some(format_value(v));
        }
        // What the engine keeps for itself.
        if key.starts_with('_') {
            return None;
        }
        let p = self.s.index.props(self.world, e)?;
        if matches!(key, "hidden" | "disabled") && p.contains_key(key) {
            // As the map has it, not as streaming parks it.
            return Some(authored_flag(Some(p), key, false).to_string());
        }
        match p.get(key)? {
            v @ (Value::Array(_) | Value::Object(_)) => Some(fio_json::dumps_compact(v)),
            v => Some(format_value(&load_json_value(v))),
        }
    }
}

impl fio_game::Host for Host<'_> {
    fn find(&mut self, kind: &str) -> Vec<String> {
        let wanted = crate::live_values::kind_word(kind);
        if wanted == "player" {
            return (0..self.s.players.len())
                .map(|place| word_at(self.s, place))
                .collect();
        }
        let (b, t) = (&self.world.brushes, &self.world.things);
        let brushes = b
            .ids
            .iter()
            .filter(|_| wanted.is_empty() || wanted == "brush");
        let is = crate::live_values::kind_test(t, &wanted);
        let things = (0..t.ids.len()).filter(|&r| wanted.is_empty() || is(r));
        brushes
            .chain(things.map(|r| &t.ids[r]))
            .take(fio_game::limits::FOUND)
            .map(|id| id.to_string())
            .collect()
    }

    fn count(&mut self, kind: &str) -> usize {
        let wanted = crate::live_values::kind_word(kind);
        let (brushes, things) = (self.world.brushes.len(), &self.world.things);
        match wanted.as_str() {
            "player" => self.s.players.len(),
            "" => brushes + things.len(),
            w => {
                let is = crate::live_values::kind_test(things, w);
                (0..things.len()).filter(|&r| is(r)).count()
                    + if w == "brush" { brushes } else { 0 }
            }
        }
    }

    fn position(&mut self, who: &str) -> Option<[f64; 3]> {
        if let Some(id) = player_word(who) {
            return self.s.players.named(id).map(|p| p.pos());
        }
        let o = self.world.lookup_id(who)?;
        self.s.position_now(self.world, o)
    }

    fn property(&mut self, who: &str, key: &str) -> Option<String> {
        if player_word(who).is_some() {
            return self.value(who, &format!("prop:{key}"));
        }
        let text = self.property_text(who, key)?;
        Some(self.s.game_run.untold(&self.s.root, text))
    }

    fn set_property(&mut self, who: &str, key: &str, value: &str) -> bool {
        self.s.game_run.widest = None;
        if protected(key) {
            return false;
        }
        let Some(o) = self.s.here(self.world, who) else {
            return false;
        };
        let Some(e) = self.s.index.lookup(o) else {
            return false;
        };
        let current = self.s.index.props(self.world, e).and_then(|p| p.get(key));
        let v = match current {
            // A list keeps its shape, and a record is no text's to replace.
            Some(Value::Array(now)) => match list_for(now, value) {
                Some(v) => v,
                None => return false,
            },
            Some(Value::Object(_)) => return false,
            _ => as_stored(current, value.trim()),
        };
        if matches!(key, "hidden" | "disabled") {
            // (What streaming has parked stays parked, and is so when back.)
            let on = v.truthy() && v.as_str() != Some("0");
            return set_authored_flag(&mut self.s.logic(self.world).0, e, key, on);
        }
        self.s
            .write_log
            .write_keys(self.world, o, &[key], false, |r| {
                r.insert(key, v);
            });
        if let ObjectRef::Thing(h) = o {
            self.s.pickups.written(self.world, h);
        }
        true
    }

    fn value(&mut self, who: &str, key: &str) -> Option<String> {
        if !self.s.anyone(self.world, who) {
            return None;
        }
        if let Some((_, of)) = key.split_once(':') {
            self.s.here(self.world, of);
        }
        let v = self.s.logic(self.world).0.live_value(who, key)?;
        Some(self.s.game_run.untold(&self.s.root, format_value(&v)))
    }

    fn input(&mut self, who: &str, input: &str, parameter: &str) -> bool {
        self.s.game_run.widest = None;
        let Some(o) = self.s.here(self.world, who) else {
            return false;
        };
        // (It may name another.)
        self.s.here(self.world, parameter);
        let Some(e) = self.s.index.lookup(o) else {
            return false;
        };
        let (mut host, io) = self.s.logic(self.world);
        let name = IoManager::entity_name(&host, e);
        io.execute_input(
            &mut host, &name, input, parameter, "game", who, None, "", "",
        );
        host.flush();
        let now = self.s.clock;
        self.s.run_requests(self.world, now);
        self.s.players.act_as(0);
        true
    }

    fn command(&mut self, line: &str) -> bool {
        let line = line.trim();
        let word = line
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_lowercase();
        let queue = &mut self.s.gameplay.state.console_commands;
        if word.is_empty()
            || user_only(&word)
            || line.len() > LONGEST_LINE
            || queue.len() >= MOST_COMMANDS
        {
            return false;
        }
        queue.push(line.to_string());
        true
    }

    fn walk(&mut self, who: &str, x: f64, z: f64, speed: f64) -> bool {
        if !(in_world([x, 0.0, z]) && speed.is_finite() && speed >= 0.0) {
            return false;
        }
        let Some(ObjectRef::Thing(h)) = self.s.here(self.world, who) else {
            return false;
        };
        let monster = self.world.things.is_a(h, Kind::Monster);
        monster && self.s.walk_thing(self.world, h, x, z, speed)
    }

    fn ray(&mut self, from: [f64; 3], to: [f64; 3], ignore: &str) -> Option<RayHit> {
        if !in_world(from) || !in_world(to) {
            return None;
        }
        let way: [f64; 3] = std::array::from_fn(|k| to[k] - from[k]);
        let length = (way[0] * way[0] + way[1] * way[1] + way[2] * way[2]).sqrt();
        if length < 1e-6 {
            return None;
        }
        let d = way.map(|v| v / length);
        let (distance, what) =
            self.s
                .first_met(self.world, from, d, length.min(LONGEST_RAY), ignore)?;
        Some(RayHit {
            at: std::array::from_fn(|k| from[k] + d[k] * distance),
            distance,
            what,
        })
    }

    fn near(
        &mut self,
        from: &[String],
        to: &[String],
        radius: f64,
        most: u32,
        sight: bool,
    ) -> NearAnswer {
        fio_prof::scope!("game: near");
        let (from, to) = (
            near::places(self.s, self.world, from),
            near::places(self.s, self.world, to),
        );
        self.s.game_run.ground.follow(&self.s.grid);
        near::answer(
            &self.s.grid,
            &self.s.game_run.ground,
            &from,
            &to,
            radius,
            most,
            sight,
        )
    }

    fn listen(&mut self, who: &str, output: &str) {
        if !self
            .s
            .gameplay
            .state
            .heard
            .get_or_insert_default()
            .listen(who, output)
        {
            let line = format!(
                "A game listens to {MOST_LISTENS} outputs at most: not to {output} of {who}"
            );
            self.s.game_run.say("Error", line);
        }
    }

    fn log(&mut self, line: &str) {
        self.s.game_run.say("Game", line.to_string());
    }

    fn random(&mut self) -> f64 {
        self.s.game_run.draw()
    }

    fn time(&mut self) -> f64 {
        self.s.game_run.ticks as f64 * TICK_DT
    }

    fn remembered(&mut self) -> String {
        self.s.game_run.memory.to_string()
    }

    fn remember(&mut self, text: &str) {
        let run = &mut self.s.game_run;
        if *run.memory != *text {
            (run.memory, run.learned) = (text.into(), true);
        }
    }
}

#[cfg(test)]
#[path = "game_host_tests.rs"]
mod tests;
