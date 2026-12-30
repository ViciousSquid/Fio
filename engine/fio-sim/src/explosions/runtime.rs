//! `ExplosionRuntime`: explosive Props in a running game -- the damage they
//! have taken, the barrels burning and the explosions waiting to go off,
//! husks, debris and the projectiles' fireballs -- and the blast every
//! exploding Effect applies.
//!
//! Python reference: `engine/explosions.py::ExplosionRuntime` (method by
//! method, named in each doc comment) and the module functions
//! `explode_effect`, `preview_explosion`, `finish_explosions`,
//! `shake_for_explosion`, `queue_explosion_sound`.
//!
//! Python keys its dicts by `id(prop)`; here a [`Handle`]. Its dicts'
//! insertion order is kept (small `Vec`s), because a saved game lists them
//! in it and the blast walks them.
//!
//! Everything is per session: the authored records a barrel changes
//! (`hidden`, `tint`, an Effect's `effect_type`) are written through the
//! session's write log, so Stop puts them back, and the Effects and debris
//! spawned are session things (`GameState::session_things`), removed at
//! Stop. A map without explosive Props pays a length compare per call.

use fio_math::det;
use std::f64::consts::PI;

use fio_ai::rng::PyRandom;
use fio_entities::{EntityContext, EntityEnv, RandomIds, Registry};
use fio_geometry::kinds::PASS_SHOTS;
use fio_json::{Map, Value};
use fio_logic::pystr::{py_float_of, py_str};
use fio_physics::num::{py_hypot, v3};
use fio_world::spatial::TIER_DISTANT;
use fio_world::{Handle, ObjectRef, World};

use super::effects::{authored_type, EffectStore};
use super::feedback::{Scorch, ShakeRuntime};
use super::*;
use crate::assets::Assets;
use crate::io_host::Parts;
use crate::obj_bounds::ModelBounds;
use crate::props::Knock;
use crate::sounds::{Owner, Play, SoundRequest};

/// A burning barrel (`burning[id(prop)] = [prop, when it goes, fire]`).
#[derive(Clone, Debug, PartialEq)]
pub struct Burning {
    pub prop: Handle,
    /// When it explodes (the session clock).
    pub when: f64,
    /// Its fire Effect (`None` until [`Explosions::light_fires`] makes it).
    pub fire: Option<Handle>,
    /// Caught without `OnBurn` (a restored game).
    quiet: bool,
    /// Its fire's constructor draw is taken ([`Explosions::predraw`]).
    drawn: bool,
}

/// A husk (`husks[id(prop)] = [prop, when it goes, tint before]`).
#[derive(Clone, Debug, PartialEq)]
pub struct Husk {
    pub prop: Handle,
    pub when: f64,
    pub tint: Option<Value>,
}

/// The entity classes spawned things are built with (`Effect(...)`,
/// `prop_physics(...)`), made on the first spawn.
struct Factory {
    registry: Registry,
    cx: EntityContext,
}

impl Factory {
    fn new(root: &std::path::Path, ids: Box<dyn fio_entities::naming::IdGen>) -> Box<Factory> {
        let registry = Registry::core(EntityEnv::from_project_root(root));
        let cx = EntityContext::new(ids);
        Box::new(Factory { registry, cx })
    }
}

/// The session's explosions (`logic.explosion_runtime`), with the Effects'
/// execution rows, the shake, the sounds and the scorch marks.
pub struct Explosions {
    /// `damage_taken`.
    pub damage_taken: Vec<(Handle, f64)>,
    /// `pending`: `(when, prop)`.
    pub pending: Vec<(f64, Handle)>,
    /// `exploded`: `(prop, hidden before)`.
    pub exploded: Vec<(Handle, bool)>,
    /// Those of them that come back, and when (`explosive_respawn`).
    pub coming: Vec<(Handle, f64)>,
    /// `burning`.
    pub burning: Vec<Burning>,
    /// `husks`.
    pub husks: Vec<Husk>,
    /// `tinted`: `(prop, tint before)`.
    pub tinted: Vec<(Handle, Option<Value>)>,
    /// `debris`: `(piece, when it goes)`.
    pub debris: Vec<(Handle, f64)>,
    /// `blame`.
    pub blame: Vec<(Handle, Blame)>,
    /// Props no one is to blame for, but which someone set going.
    thrown: Vec<(Handle, By)>,
    /// The Props that are landing, when each began to, and the damage of its
    /// hardest knock so far, as a share of its health.
    landing: Vec<(Handle, f64, f64)>,
    scald_due: Option<f64>,
    clock: Option<f64>,
    /// `_serial`: the debris', husks' and scorches' fixed sequence.
    pub serial: u64,
    /// `_explosives`: the `World::thing_epoch` and the thing count it was
    /// read at, and the standing ones. (Python goes by the count alone: one
    /// gone and another come in one step left it stale.)
    standing: Option<(u64, usize, Vec<Handle>)>,
    /// The husks and debris: none is to go before this.
    wrecks_due: f64,
    /// `scans`, `sight_tests`.
    pub scans: u64,
    pub sight_tests: u64,
    /// `transient`, `transient_due`.
    pub transient: Vec<Handle>,
    pub transient_due: Vec<(f64, Handle)>,
    /// The Effects' execution rows (`session_runtime.effect_store`).
    pub effects: EffectStore,
    /// `logic.shake_runtime`.
    pub shake: ShakeRuntime,
    /// Sounds queued (`game_state.queue_sound`), for the audio layer to
    /// drain.
    pub sounds: Vec<SoundRequest>,
    /// Scorch marks (the combat decal table's scorch rows).
    pub scorches: Vec<Scorch>,
    /// `session_runtime.physics_enabled` (the setting is not Off).
    pub physics_enabled: bool,
    /// With `Some`, every output explosions fire is noted here
    /// (`(source's name, output, value)`), for tests and tools.
    pub outputs: Option<Vec<(String, &'static str, Option<String>)>>,
    /// Where the monsters blasts have killed stood, for the blood.
    pub gibbed: Vec<[f64; 3]>,
    /// Where somebody was blown to pieces of late ([`Explosions::gib`]), and
    /// when.
    pub gibs: Vec<([f64; 3], f64)>,
    /// The one player a blast going off now may hurt (`None`: all of them).
    pub(crate) only_player: Option<u32>,
    /// Barrels lit whose fire is still to be made (in the order they caught).
    unlit: Vec<Handle>,
    /// `_heard`: the bodies and the standing explosives when their impacts
    /// were last listened for.
    heard: Option<(usize, usize, usize)>,
    bounds: ModelBounds,
    assets: Option<Assets>,
    factory: Option<Box<Factory>>,
}

impl Default for Explosions {
    fn default() -> Self {
        Explosions {
            damage_taken: Vec::new(),
            pending: Vec::new(),
            exploded: Vec::new(),
            coming: Vec::new(),
            burning: Vec::new(),
            husks: Vec::new(),
            tinted: Vec::new(),
            debris: Vec::new(),
            blame: Vec::new(),
            thrown: Vec::new(),
            landing: Vec::new(),
            scald_due: None,
            clock: None,
            serial: 0,
            standing: None,
            wrecks_due: f64::INFINITY,
            scans: 0,
            sight_tests: 0,
            transient: Vec::new(),
            transient_due: Vec::new(),
            effects: EffectStore::default(),
            shake: ShakeRuntime::default(),
            sounds: Vec::new(),
            scorches: Vec::new(),
            physics_enabled: true,
            outputs: None,
            gibbed: Vec::new(),
            gibs: Vec::new(),
            only_player: None,
            unlit: Vec::new(),
            heard: None,
            bounds: ModelBounds::default(),
            assets: None,
            factory: None,
        }
    }
}

impl std::fmt::Debug for Explosions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Explosions")
            .field("exploded", &self.exploded)
            .field("burning", &self.burning)
            .field("pending", &self.pending)
            .finish_non_exhaustive()
    }
}

fn props_of(world: &World, h: Handle) -> Option<&Map> {
    world.things.row(h).map(|r| &world.things.props[r])
}

fn pos_of(world: &World, h: Handle) -> [f64; 3] {
    world
        .things
        .row(h)
        .map_or([0.0; 3], |r| world.things.pos[r].to_array())
}

fn truthy(p: &Map, key: &str) -> bool {
    p.get(key).is_some_and(Value::truthy)
}

/// `tier_of(prop) >= TIER_DISTANT`.
fn distant(world: &World, h: Handle) -> bool {
    let row = world.things.row(h);
    row.is_some_and(|r| world.things.tier_of(r) >= TIER_DISTANT)
}

/// One authored record written through the write log.
fn edit(parts: &mut Parts<'_>, h: Handle, f: impl FnOnce(&mut Map)) {
    let o = ObjectRef::Thing(h);
    parts.writes.begin(parts.world, o, false);
    if let Some(p) = parts.world.thing_props_mut(h) {
        f(p);
    }
    parts.writes.flush_one(parts.world, o);
}

/// `set_authored_flag(prop, 'hidden', value)`.
fn set_hidden(parts: &mut Parts<'_>, h: Handle, value: bool) {
    edit(parts, h, |p| {
        p.insert("hidden", Value::Bool(value));
    });
}

/// `_set_tint(prop, tint)`.
fn set_tint(parts: &mut Parts<'_>, h: Handle, tint: Option<Value>) {
    edit(parts, h, |p| match tint {
        None => {
            p.remove("tint");
        }
        Some(t) => {
            p.insert("tint", t);
        }
    });
}

impl Explosions {
    // -- session ----------------------------------------------------------

    /// `start()`, with what Play start does beside it: the Effects' rows
    /// afresh (`effect_store.begin_session`) and no shake
    /// (`shake_runtime.stop()`).
    pub fn start(&mut self, world: &World, rng: &mut PyRandom) {
        self.reset();
        self.effects.begin_session(world, rng);
        self.shake.stop();
    }

    /// `start()` itself: no barrel state.
    fn reset(&mut self) {
        self.damage_taken.clear();
        self.pending.clear();
        self.exploded.clear();
        self.coming.clear();
        self.burning.clear();
        self.husks.clear();
        self.tinted.clear();
        self.debris.clear();
        self.gibs.clear();
        self.blame.clear();
        self.thrown.clear();
        self.unlit.clear();
        self.landing.clear();
        self.scald_due = None;
        self.clock = None;
        self.serial = 0;
        self.standing = None;
        self.wrecks_due = f64::INFINITY;
        self.transient.clear();
        self.transient_due.clear();
    }

    /// `stop()`: the fires put out (their sounds stopped) and the state
    /// dropped. The barrels' records come back with the write log
    /// (`_set_tint`, `set_authored_flag` there), and the fires, fireballs
    /// and debris with the session's things. Returns whether any changed.
    pub fn stop(&mut self) -> bool {
        let changed = !self.exploded.is_empty() || !self.burning.is_empty();
        for b in std::mem::take(&mut self.burning) {
            self.sounds.push(SoundRequest::Stop(Owner::Fire(b.prop)));
        }
        self.reset();
        self.shake.stop();
        self.effects.clear();
        changed
    }

    fn note_output(&mut self, world: &World, h: Handle, output: &'static str, value: Option<&str>) {
        if let Some(o) = self.outputs.as_mut() {
            let name = props_of(world, h)
                .and_then(|p| p.get("name"))
                .filter(|v| v.truthy())
                .map(py_str)
                .unwrap_or_default();
            o.push((name, output, value.map(str::to_string)));
        }
    }

    /// `io_manager.fire_output(thing, output, value)`; the explosions
    /// inputs it delivers run at once, as Python's handlers do.
    fn fire_output(
        &mut self,
        cx: &mut Cx<'_>,
        h: Handle,
        output: &'static str,
        value: Option<&str>,
    ) {
        self.note_output(cx.parts.world, h, output, value);
        cx.gameplay
            .fire_thing_output_value(cx.parts.reborrow(), h, output, value);
        self.run_requests(cx);
    }

    /// Run the explosions inputs the I/O host took, in the order they came:
    /// `effect_explode` (`explode_effect`), `prop_explode` (an explosive
    /// Prop not yet blown up goes now), `prop_damage` (`damage_prop`), an
    /// Effect's new type and the shakes;
    /// after each, what its chain of connections had still to do.
    pub fn run_requests(&mut self, cx: &mut Cx<'_>) {
        if !cx.gameplay.state.explosion_requests.is_empty() {
            self.take_requests(cx);
            cx.gameplay.io.end_chain();
        }
    }

    fn take_requests(&mut self, cx: &mut Cx<'_>) {
        while !cx.gameplay.state.explosion_requests.is_empty() {
            let request = cx.gameplay.state.explosion_requests.remove(0);
            let rest = cx.gameplay.io.resume();
            // Whoever's doing the chain was, its outputs are.
            cx.parts.players.act_as_id(request.context.player());
            let before = cx.gameplay.io.swap_context(request.context);
            self.run_request(cx, request.what);
            cx.gameplay.io.swap_context(before);
            cx.parts.players.act_as(0);
            for piece in rest {
                cx.gameplay.replay(cx.parts.reborrow(), piece);
                self.take_requests(cx);
            }
        }
    }

    fn run_request(&mut self, cx: &mut Cx<'_>, what: Asked) {
        match what {
            Asked::ExplodeEffect(h) => {
                if cx.parts.world.things.row(h).is_some() {
                    self.explode_effect(cx, h, Origin::default());
                }
            }
            Asked::ExplodeProp(h) => {
                if thing_is_explosive(cx.parts.world, h) && !self.is_exploded(h) {
                    self.explode_prop(cx, h);
                }
            }
            Asked::EffectType(h) => {
                if let Some(p) = props_of(cx.parts.world, h) {
                    let kind = authored_type(p);
                    let rng = &mut cx.monsters.combat.rng;
                    self.effects.set_type(cx.parts.world, h, &kind, rng);
                }
            }
            Asked::Shake(intensity, duration) => self.shake.start(intensity, duration, cx.now),
            Asked::StopShake => self.shake.stop(),
            Asked::CollectProp(h)
            | Asked::RespawnProp(h)
            | Asked::ResetProp(h)
            | Asked::EmptyReceptacle(h)
            | Asked::Goal(h, _) => {
                let mut pcx = crate::pickups::Cx {
                    parts: cx.parts.reborrow(),
                    gameplay: &mut *cx.gameplay,
                    grid: cx.grid,
                    kill_height: cx.kill_height,
                    physics: &mut *cx.physics,
                    portals: None,
                };
                match what {
                    Asked::CollectProp(_) => {
                        cx.pickups.collect_prop(&mut pcx, h);
                    }
                    Asked::RespawnProp(_) => {
                        cx.pickups.respawn_prop(&mut pcx, h);
                        // (One that blew up stands again.)
                        if self.is_exploded(h) {
                            self.coming.retain(|c| c.0 != h);
                            self.coming.push((h, cx.now));
                        }
                    }
                    Asked::ResetProp(_) => cx.pickups.reset_prop(&mut pcx, h),
                    Asked::Goal(_, ask) => cx.pickups.ask_goal(&mut pcx, h, ask),
                    _ => cx.pickups.empty_receptacle(&mut pcx, h),
                }
            }
            Asked::DamageProp(h, amount) => {
                let now = cx.now;
                let hits = &mut cx.gameplay.state.hits;
                let blow = Blow::new("command", By::Nobody);
                let (world, players) = (&*cx.parts.world, &*cx.parts.players);
                self.hit_prop(world, h, amount, 0.0, now, None, |left| {
                    hits.ask_thing(world, players, h, || left, amount, &blow)
                });
                self.light_fires(cx);
            }
        }
    }

    // -- which Props ------------------------------------------------------

    /// `explosives()`: the explosive Props still standing. All things are
    /// read once; when things have come or gone since, those that came.
    pub fn explosives(&mut self, world: &World) -> &[Handle] {
        let t = &world.things;
        let now = (world.thing_epoch, t.len());
        let (from, mut standing) = match self.standing.take() {
            Some((epoch, _, list)) if epoch == now.0 => (now.1, list),
            Some((epoch, count, mut list)) => {
                match world.things_since(epoch) {
                    Some(passed) => passed
                        .iter()
                        .filter(|p| !p.1)
                        .for_each(|gone| list.retain(|&h| h != gone.0)),
                    None => list.retain(|&h| t.row(h).is_some()),
                }
                // Every one that comes and every one that goes is counted
                // once, and what comes is put last.
                let changes = now.0.wrapping_sub(epoch) as usize;
                let came = (changes + now.1).saturating_sub(count) / 2;
                (now.1 - came.min(now.1), list)
            }
            None => {
                self.scans += 1;
                (0, Vec::new())
            }
        };
        let known = standing.len();
        for r in from..now.1 {
            let h = t.handle(r);
            if is_explosive(&t.kind[r], &t.props[r])
                && !standing[..known].contains(&h)
                && !self.exploded.iter().any(|e| e.0 == h)
            {
                standing.push(h);
            }
        }
        &self.standing.insert((now.0, now.1, standing)).2
    }

    /// Whether any explosive Prop stands (`bool(explosives())`).
    pub fn any_standing(&mut self, world: &World) -> bool {
        !self.explosives(world).is_empty()
    }

    /// Things left the world at the console's word: the standing explosives
    /// are read again.
    pub(crate) fn things_removed(&mut self) {
        self.standing = None;
    }

    /// `_drop_explosive(prop)`.
    fn drop_explosive(&mut self, h: Handle) {
        if let Some(s) = self.standing.as_mut() {
            if let Some(i) = s.2.iter().position(|x| *x == h) {
                s.2.remove(i);
            }
        }
    }

    /// `_model_box(prop)`: `(lo, hi, scale, pos, turn)`.
    #[allow(clippy::type_complexity)]
    fn model_box(
        &mut self,
        world: &World,
        root: &std::path::Path,
        h: Handle,
    ) -> (
        [f64; 3],
        [f64; 3],
        [f64; 3],
        [f64; 3],
        Option<[[f64; 3]; 3]>,
    ) {
        let empty = Map::new();
        let props = props_of(world, h).unwrap_or(&empty);
        let path = props.get("model_path").map(py_str).unwrap_or_default();
        let assets = self.assets.get_or_insert_with(|| Assets::new(root));
        let bounds = self.bounds.get(assets, &path);
        let scale = match props.get("scale") {
            None => [1.0; 3],
            Some(v @ (Value::Int(_) | Value::Float(_) | Value::Bool(_))) => {
                let s = py_float_of(v).unwrap_or(1.0);
                let s = if s == 0.0 { 1.0 } else { s };
                [s; 3]
            }
            Some(Value::Array(a)) => {
                let mut s = [1.0; 3];
                for (k, v) in a.iter().take(3).enumerate() {
                    let x = py_float_of(v).unwrap_or(1.0);
                    s[k] = if x == 0.0 { 1.0 } else { x };
                }
                s
            }
            Some(_) => [1.0; 3],
        };
        let (lo, hi) = bounds.unwrap_or(([-32.0, 0.0, -32.0], [32.0, 64.0, 32.0]));
        (lo, hi, scale, pos_of(world, h), turn(props.get("rotation")))
    }

    /// `box(prop)`: its world box, scaled and turned as it is drawn.
    pub fn box_of(
        &mut self,
        world: &World,
        root: &std::path::Path,
        h: Handle,
    ) -> ([f64; 3], [f64; 3]) {
        let (lo, hi, s, p, t) = self.model_box(world, root, h);
        let Some(t) = t else {
            return (
                [
                    p[0] + lo[0] * s[0],
                    p[1] + lo[1] * s[1],
                    p[2] + lo[2] * s[2],
                ],
                [
                    p[0] + hi[0] * s[0],
                    p[1] + hi[1] * s[1],
                    p[2] + hi[2] * s[2],
                ],
            );
        };
        let mut corners = Vec::with_capacity(8);
        for cx in [lo[0], hi[0]] {
            for cy in [lo[1], hi[1]] {
                for cz in [lo[2], hi[2]] {
                    corners.push(rotate(&t, [cx * s[0], cy * s[1], cz * s[2]]));
                }
            }
        }
        let mut a = [0.0; 3];
        let mut b = [0.0; 3];
        for i in 0..3 {
            let lo = corners
                .iter()
                .map(|c| c[i])
                .fold(f64::INFINITY, |m, v| if v < m { v } else { m });
            let hi = corners
                .iter()
                .map(|c| c[i])
                .fold(f64::NEG_INFINITY, |m, v| if v > m { v } else { m });
            a[i] = lo + p[i];
            b[i] = hi + p[i];
        }
        (a, b)
    }

    /// `centre(prop)`.
    pub fn centre(&mut self, world: &World, root: &std::path::Path, h: Handle) -> [f64; 3] {
        let (lo, hi) = self.box_of(world, root, h);
        [
            (lo[0] + hi[0]) * 0.5,
            (lo[1] + hi[1]) * 0.5,
            (lo[2] + hi[2]) * 0.5,
        ]
    }

    /// `_to_model(prop, point, direction)`: `(lo, hi, point, direction)`
    /// in its model space.
    #[allow(clippy::type_complexity)]
    fn to_model(
        &mut self,
        world: &World,
        root: &std::path::Path,
        h: Handle,
        point: [f64; 3],
        direction: Option<[f64; 3]>,
    ) -> ([f64; 3], [f64; 3], [f64; 3], Option<[f64; 3]>) {
        let (lo, hi, s, p, t) = self.model_box(world, root, h);
        let mut rel = [point[0] - p[0], point[1] - p[1], point[2] - p[2]];
        if let Some(t) = &t {
            rel = rotate_back(t, rel);
        }
        let local = [rel[0] / s[0], rel[1] / s[1], rel[2] / s[2]];
        let d = direction.map(|d| {
            let d = match &t {
                Some(t) => rotate_back(t, d),
                None => d,
            };
            [d[0] / s[0], d[1] / s[1], d[2] / s[2]]
        });
        (lo, hi, local, d)
    }

    // -- shots ------------------------------------------------------------

    /// `trace(origin, direction, reach)`: the nearest explosive Prop a ray
    /// meets within `reach`, `(prop, distance)`, against each model's own
    /// box turned as it is drawn.
    pub fn trace(
        &mut self,
        world: &World,
        root: &std::path::Path,
        origin: [f64; 3],
        direction: [f64; 3],
        reach: f64,
    ) -> Option<(Handle, f64)> {
        let standing = self.explosives(world).to_vec();
        let mut best: Option<(Handle, f64)> = None;
        for h in standing {
            let (lo, hi, o, d) = self.to_model(world, root, h, origin, Some(direction));
            let d = d.unwrap();
            let (mut t0, mut t1) = (0.0f64, reach);
            for axis in 0..3 {
                if d[axis].abs() < 1e-12 {
                    if o[axis] < lo[axis] || o[axis] > hi[axis] {
                        t0 = t1 + 1.0;
                        break;
                    }
                    continue;
                }
                let mut n = (lo[axis] - o[axis]) / d[axis];
                let mut f = (hi[axis] - o[axis]) / d[axis];
                if n > f {
                    std::mem::swap(&mut n, &mut f);
                }
                t0 = if n > t0 { n } else { t0 };
                t1 = if f < t1 { f } else { t1 };
                if t0 > t1 {
                    break;
                }
            }
            if t0 <= t1 && best.is_none_or(|b| t0 < b.1) {
                best = Some((h, t0));
            }
        }
        best
    }

    /// `point_hit(x, y, z)`: the explosive Prop whose model box holds the
    /// point.
    pub fn point_hit(
        &mut self,
        world: &World,
        root: &std::path::Path,
        p: [f64; 3],
    ) -> Option<Handle> {
        let standing = self.explosives(world).to_vec();
        standing.into_iter().find(|&h| {
            let (lo, hi, q, _) = self.to_model(world, root, h, p, None);
            (0..3).all(|i| lo[i] <= q[i] && q[i] <= hi[i])
        })
    }

    // -- damage -----------------------------------------------------------

    fn taken(&self, h: Handle) -> f64 {
        self.damage_taken
            .iter()
            .find(|e| e.0 == h)
            .map_or(0.0, |e| e.1)
    }

    fn set_taken(&mut self, h: Handle, v: f64) {
        match self.damage_taken.iter_mut().find(|e| e.0 == h) {
            Some(e) => e.1 = v,
            None => self.damage_taken.push((h, v)),
        }
    }

    fn set_blame(&mut self, h: Handle, source: Blame) {
        match self.blame.iter_mut().find(|e| e.0 == h) {
            Some(e) => e.1 = source,
            None => self.blame.push((h, source)),
        }
    }

    /// What comes of Prop `h` is the doing of `by`, if anyone, though no
    /// monster blames them.
    fn credit(&mut self, h: Handle, by: By) {
        if by != By::Nobody {
            self.thrown.retain(|t| t.0 != h);
            self.thrown.push((h, by));
        }
    }

    /// Whose doing it is when Prop `h` goes off, blamed on `blame`: theirs,
    /// or whoever's threw it, or its own.
    fn origin(&self, h: Handle, blame: Option<Blame>) -> Origin {
        let thrower = || self.thrown.iter().find(|t| t.0 == h).map(|t| t.1);
        let by = blame
            .map(By::from)
            .or_else(thrower)
            .unwrap_or_else(|| h.into());
        Origin {
            blame,
            by,
            weapon: "",
        }
    }

    fn take_blame(&mut self, h: Handle) -> Option<Blame> {
        let i = self.blame.iter().position(|e| e.0 == h)?;
        Some(self.blame.remove(i).1)
    }

    pub fn is_exploded(&self, h: Handle) -> bool {
        self.exploded.iter().any(|e| e.0 == h)
    }

    fn burning_index(&self, h: Handle) -> Option<usize> {
        self.burning.iter().position(|b| b.prop == h)
    }

    /// `damage_prop(prop, amount, delay, now, source)`: once it has taken
    /// its `explosive_health` it explodes `delay` seconds from now (or
    /// catches fire first). The state changes at once; a fire it catches is
    /// made by the next [`Explosions::light_fires`].
    pub fn damage_prop(
        &mut self,
        world: &World,
        h: Handle,
        amount: f64,
        delay: f64,
        now: f64,
        source: Option<Blame>,
    ) -> bool {
        if self.is_exploded(h) || !thing_is_explosive(world, h) {
            return false;
        }
        let props = props_of(world, h).unwrap();
        let hurried = fuse_of(props) == "damage";
        let health = number(props, "explosive_health").max(1e-6);
        let burn = setting(props, "burn_time");
        let burning = self.burning_index(h);
        if burning.is_some() && !hurried {
            return true; // already going: it goes when it goes
        }
        if let Some(source) = source {
            self.set_blame(h, source);
        }
        let amount = finite(Some(&Value::Float(amount)), 0.0).max(0.0);
        let taken = self.taken(h) + amount;
        self.set_taken(h, taken);
        let due = now + finite(Some(&Value::Float(delay)), 0.0).max(0.0);
        if let Some(i) = burning {
            // A hurried fuse: each hit takes its share of the health left
            // off the burn; one of its whole health sets it off.
            let entry = &mut self.burning[i];
            if amount >= health {
                entry.when = entry.when.min(due);
            } else if amount > 0.0 {
                entry.when -= burn * amount / (health * (1.0 - IGNITE_SHARE));
            }
            return true;
        }
        if self.pending.iter().any(|p| p.1 == h) {
            return true;
        }
        if hurried && burn > 0.0 && amount < health {
            if taken < health * IGNITE_SHARE {
                return false;
            }
            let left = (health - taken) / (health * (1.0 - IGNITE_SHARE));
            if left > 0.0 {
                self.ignite(h, due + burn * left.min(1.0), false);
                return true;
            }
        } else if taken < health {
            return false;
        } else if burn > 0.0 && !hurried {
            self.ignite(h, due + burn, false);
            return true;
        }
        self.pending.push((due, h));
        true
    }

    /// [`Explosions::damage_prop`] of what `ask` makes of `amount`, given the
    /// health the Prop has left ([`Hits::ask_thing`]); it is not asked where
    /// the Prop is burning or going already, whatever strikes it. What did
    /// land: at 0 nothing has touched it, and below that damage it had taken
    /// is mended.
    #[allow(clippy::too_many_arguments)]
    pub fn hit_prop(
        &mut self,
        world: &World,
        h: Handle,
        amount: f64,
        delay: f64,
        now: f64,
        source: Option<Blame>,
        ask: impl FnOnce(f64) -> Option<f64>,
    ) -> f64 {
        let props =
            props_of(world, h).filter(|_| !self.is_exploded(h) && thing_is_explosive(world, h));
        let lit = self.burning_index(h).is_some();
        let open = props
            .filter(|p| !self.pending.iter().any(|e| e.1 == h) && (!lit || fuse_of(p) == "damage"));
        let told = open.and_then(|p| ask((number(p, "explosive_health") - self.taken(h)).max(0.0)));
        match told {
            Some(told) if told <= 0.0 => {
                if told < 0.0 {
                    self.set_taken(h, (self.taken(h) + told).max(0.0));
                }
                told
            }
            _ => {
                let amount = told.unwrap_or(amount);
                self.damage_prop(world, h, amount, delay, now, source);
                amount
            }
        }
    }

    /// `amount` to Prop `h` by `blow`, asked about first: monsters blame a
    /// player or a monster for what comes of it, and anyone else has the
    /// credit.
    #[allow(clippy::too_many_arguments)]
    pub fn strike(
        &mut self,
        world: &World,
        players: &Players,
        hits: &mut Hits,
        h: Handle,
        amount: f64,
        blow: &Blow,
        now: f64,
    ) {
        let blame = super::blame_of(world, blow.by);
        let landed = self.hit_prop(world, h, amount, 0.0, now, blame, |left| {
            hits.ask_thing(world, players, h, || left, amount, blow)
        });
        if blame.is_none() && landed > 0.0 {
            self.credit(h, blow.by);
        }
    }

    /// `_listen_for_impacts(physics)`: hear every standing explosive's hard
    /// knocks (impact damage); again whenever the bodies or the barrels
    /// change.
    fn listen_for_impacts(&mut self, cx: &mut Cx<'_>) {
        let world = &*cx.parts.world;
        let key = (cx.physics.count(), self.explosives(world).len());
        // (A body made again, as many as before, is heard again too.)
        if self.heard == Some((key.0, key.1, cx.physics.listened())) {
            return;
        }
        for &h in self.explosives(world) {
            let wants = props_of(world, h).is_some_and(|p| flag(p.get("impact_damage"), true));
            if wants {
                cx.physics.on_impact(h);
            }
        }
        self.heard = Some((key.0, key.1, cx.physics.listened()));
    }

    /// `_impact(prop, speed, other)`: a hard knock's damage. What comes of it
    /// is credited to the player whose doing it is (but, as in Python, no
    /// monster turns on them for it). A landing is one knock, its hardest,
    /// though corner after corner of the Prop comes down (Rust only).
    #[allow(clippy::too_many_arguments)]
    pub fn impact(
        &mut self,
        world: &World,
        players: &Players,
        hits: &mut Hits,
        knock: Knock,
        now: f64,
    ) {
        let Knock {
            thing: h,
            speed,
            player,
        } = knock;
        if speed <= IMPACT_MIN_SPEED || self.is_exploded(h) {
            return;
        }
        let mut share =
            ((speed - IMPACT_MIN_SPEED) / (IMPACT_FULL_SPEED - IMPACT_MIN_SPEED)).min(1.0);
        self.landing.retain(|l| now - l.1 < LANDING);
        match self.landing.iter_mut().find(|l| l.0 == h) {
            Some(l) if share <= l.2 => return,
            Some(l) => share -= std::mem::replace(&mut l.2, share),
            None => self.landing.push((h, now, share)),
        }
        let health = props_of(world, h).map_or(20.0, |p| number(p, "explosive_health"));
        let blow = Blow::new("impact", player.map_or(By::Nobody, By::Player));
        let damage = share * health;
        let landed = self.hit_prop(world, h, damage, 0.0, now, None, |left| {
            hits.ask_thing(world, players, h, || left, damage, &blow)
        });
        if landed > 0.0 {
            self.credit(h, blow.by);
        }
    }

    // -- burning ----------------------------------------------------------

    /// `_ignite(prop, when, quiet)`'s state: it is burning from now on.
    fn ignite(&mut self, h: Handle, when: f64, quiet: bool) {
        self.burning.push(Burning {
            prop: h,
            when,
            fire: None,
            quiet,
            drawn: false,
        });
        self.unlit.push(h);
    }

    /// The draw of `random.random()` each fire still to be made takes as
    /// it is made (`Effect(...)`), taken now: a barrel set burning where
    /// the fire cannot be made at once (a monster's shot, inside the AI's
    /// step) draws in Python's order.
    pub fn predraw(&mut self, rng: &mut PyRandom) {
        for h in &self.unlit {
            if let Some(b) = self.burning.iter_mut().find(|b| b.prop == *h && !b.drawn) {
                rng.random();
                b.drawn = true;
            }
        }
    }

    /// The rest of `_ignite` for every barrel that caught since the last
    /// call: a FIRE Effect on its top, following it, the fire's loop from
    /// there, and `OnBurn` (unless quiet).
    pub fn light_fires(&mut self, cx: &mut Cx<'_>) {
        for h in std::mem::take(&mut self.unlit) {
            let Some(i) = self.burning_index(h) else {
                continue;
            };
            if self.burning[i].fire.is_some() {
                continue;
            }
            let (quiet, drawn) = (self.burning[i].quiet, self.burning[i].drawn);
            let world = &*cx.parts.world;
            let props = burn_fire_props(props_of(world, h).and_then(|p| p.get("name")));
            let top = self.fire_spot(world, cx.parts.root, h);
            let fire = self.spawn(cx, "Effect", top, props, !drawn);
            if let Some(i) = self.burning_index(h) {
                self.burning[i].fire = Some(fire);
            }
            let mut play = Play::new(FIRE_LOOP_SOUND, 0.8)
                .owned(Owner::Fire(h))
                .at(top, Some(512.0));
            play.looping = true;
            cx.gameplay.state.sounds.push(SoundRequest::Play(play));
            if !quiet {
                self.fire_output(cx, h, "OnBurn", None);
            }
        }
    }

    /// `_fire_spot(prop)`: its fire's foot on the barrel's highest point as
    /// it is now, over its middle.
    fn fire_spot(&mut self, world: &World, root: &std::path::Path, h: Handle) -> [f64; 3] {
        let (lo, hi) = self.box_of(world, root, h);
        let rise = BURN_FIRE_HEIGHT * 0.5 - BURN_FIRE_SINK;
        [(lo[0] + hi[0]) * 0.5, hi[1] + rise, (lo[2] + hi[2]) * 0.5]
    }

    /// `_put_out(key)`: its fire and its sound stop.
    fn put_out(&mut self, cx: &mut Cx<'_>, h: Handle) {
        let Some(i) = self.burning_index(h) else {
            return;
        };
        let entry = self.burning.remove(i);
        self.unlit.retain(|u| *u != h);
        if let Some(fire) = entry.fire {
            self.remove_session_things(cx, &[fire]);
        }
        cx.gameplay
            .state
            .sounds
            .push(SoundRequest::Stop(Owner::Fire(h)));
    }

    // -- session things ---------------------------------------------------

    /// `Effect(pos, properties)` / `prop_physics(...)` added to the running
    /// world for this session (`add_session_thing`). An Effect's
    /// constructor draws Python's `random.random()` once (its animation
    /// phase).
    fn add_session_thing(
        &mut self,
        cx: &mut Cx<'_>,
        class: &str,
        pos: [f64; 3],
        props: Map,
    ) -> Handle {
        self.spawn(cx, class, pos, props, true)
    }

    /// [`Explosions::add_session_thing`], an Effect drawing its phase only
    /// with `draw`.
    fn spawn(
        &mut self,
        cx: &mut Cx<'_>,
        class: &str,
        pos: [f64; 3],
        props: Map,
        draw: bool,
    ) -> Handle {
        if draw && class == "Effect" {
            cx.monsters.combat.rng.random();
        }
        let rec = self.build(cx, class, pos, props);
        let world = &mut *cx.parts.world;
        let h = world.add_thing_record(&rec);
        cx.gameplay.state.session_things.push(h);
        cx.gameplay.state.things_touched = true;
        // `world_runtime.add_things`: indexed, so an output may name it.
        cx.parts.index.added(cx.parts.world, h);
        h
    }

    /// From now on what bursts and breaks has the match's ids
    /// (`crate::together`): the same on every machine.
    pub(crate) fn ids_from(&mut self, root: &std::path::Path, key: [u8; 16]) {
        let ids = crate::io_world_inputs::match_ids(key, "explosion");
        self.factory = Some(Factory::new(root, ids));
    }

    fn build(&mut self, cx: &mut Cx<'_>, class: &str, pos: [f64; 3], props: Map) -> Map {
        let root = cx.parts.root;
        let f = self
            .factory
            .get_or_insert_with(|| Factory::new(root, Box::new(RandomIds::new())));
        let at = Value::Array(pos.iter().map(|v| Value::Float(*v)).collect());
        match f
            .registry
            .construct(class, Some(&at), Some(props.clone()), &mut f.cx)
        {
            Ok(t) => match t.to_dict() {
                Value::Object(rec) => rec,
                _ => bare_record(class, pos, props),
            },
            Err(_) => bare_record(class, pos, props),
        }
    }

    /// `_remove_session_things(gone)`.
    fn remove_session_things(&mut self, cx: &mut Cx<'_>, gone: &[Handle]) {
        if gone.is_empty() {
            return;
        }
        let world = &mut *cx.parts.world;
        cx.parts.index.remove_things(world, cx.parts.writes, gone);
        cx.gameplay
            .state
            .session_things
            .retain(|t| !gone.contains(t));
    }

    fn physics<'b>(&self, cx: &'b mut Cx<'_>) -> Option<&'b mut dyn BlastPush> {
        if self.physics_enabled {
            Some(&mut *cx.physics)
        } else {
            None
        }
    }

    // -- the tick ---------------------------------------------------------

    /// `update(now)`: every explosion that is due goes off; burning
    /// barrels, husks and debris go on (once a tick).
    pub fn update(&mut self, cx: &mut Cx<'_>) {
        let now = cx.now;
        let last = self.clock.replace(now);
        if self.physics_enabled && self.any_standing(cx.parts.world) {
            self.listen_for_impacts(cx);
        }
        if !self.burning.is_empty() {
            let elapsed = last.map_or(0.0, |l| (now - l).max(0.0));
            self.burn(cx, elapsed);
        }
        if !self.burning.is_empty() {
            self.scald(cx);
        } else {
            self.scald_due = None;
        }
        if self.wrecks_due <= now {
            self.clear_wrecks(cx);
        }
        if !self.transient_due.is_empty() {
            self.clear_transient(cx);
        }
        if self.coming.iter().any(|c| c.1 <= now) {
            self.come_back(cx);
        }
        if self.pending.is_empty() || !self.pending.iter().any(|p| p.0 <= now) {
            return;
        }
        let due: Vec<(f64, Handle)> = self
            .pending
            .iter()
            .copied()
            .filter(|p| p.0 <= now)
            .collect();
        self.pending.retain(|p| p.0 > now);
        for (_, h) in due {
            if !self.is_exploded(h) {
                self.explode_prop(cx, h);
            }
        }
    }

    /// `_burn(now, elapsed)`: each burning barrel's fire follows its
    /// highest point; a distant one holds its time; one whose time is up
    /// explodes.
    fn burn(&mut self, cx: &mut Cx<'_>, elapsed: f64) {
        let now = cx.now;
        let snapshot: Vec<Handle> = self.burning.iter().map(|b| b.prop).collect();
        for h in snapshot {
            let Some(i) = self.burning_index(h) else {
                continue;
            };
            if distant(cx.parts.world, h) {
                self.burning[i].when += elapsed;
                continue;
            }
            if self.burning[i].when <= now {
                self.explode_prop(cx, h);
                continue;
            }
            let Some(fire) = self.burning[i].fire else {
                continue;
            };
            let spot = self.fire_spot(cx.parts.world, cx.parts.root, h);
            let at = pos_of(cx.parts.world, fire);
            if (0..3).any(|k| (spot[k] - at[k]).abs() > 0.5) {
                cx.parts
                    .world
                    .set_thing_pos(fire, fio_math::DVec3::from_array(spot));
                self.effects.set_position(fire, spot);
            }
        }
    }

    /// `_scald(now)`: every `BURN_PULSE` seconds each flame burns the player
    /// and the monsters touching it, blamed on whoever lit its barrel.
    fn scald(&mut self, cx: &mut Cx<'_>) {
        let now = cx.now;
        let Some(due) = self.scald_due else {
            self.scald_due = Some(now + BURN_PULSE);
            return;
        };
        if now < due {
            return;
        }
        self.scald_due = Some(now + BURN_PULSE);
        let fires: Vec<(Handle, Handle)> = self
            .burning
            .iter()
            .filter_map(|b| b.fire.map(|f| (b.prop, f)))
            .collect();
        for (h, fire) in fires {
            let world = &*cx.parts.world;
            if distant(world, h) {
                continue;
            }
            let [fx, fy, fz] = pos_of(world, fire);
            let fp = props_of(world, fire);
            let height = fp
                .and_then(|p| p.get("height"))
                .and_then(py_float_of)
                .unwrap_or(BURN_FIRE_HEIGHT);
            let reach = fp
                .and_then(|p| p.get("width"))
                .and_then(py_float_of)
                .unwrap_or(BURN_FIRE_WIDTH)
                * BURN_REACH;
            let (foot, crown) = (fy - height * 0.5, fy + height * 0.5);
            let source = self.blame.iter().find(|e| e.0 == h).map(|e| e.1);
            let origin = self.origin(h, source);
            let blow = origin.blow([fx, fy, fz]);
            for place in 0..cx.parts.players.len() {
                let p = &cx.parts.players[place];
                if p.vitals.dead {
                    continue;
                }
                let [px, py, pz] = p.pos();
                let half = p.body.height * 0.5;
                let side = p.body.width * 0.5;
                if (px - fx).abs() <= reach + side
                    && (pz - fz).abs() <= reach + side
                    && py - half <= crown
                    && py + half >= foot
                {
                    hurt_player(
                        world,
                        cx.parts.players,
                        place,
                        BURN_DAMAGE as f64,
                        &blow,
                        &mut cx.gameplay.state,
                        &mut cx.monsters.combat.rng,
                    );
                }
            }
            let parts = cx.parts.reborrow();
            cx.monsters
                .with_ai(parts, cx.gameplay, cx.grid, now, |ai, ax| {
                    let (lo, hi) = ([fx - reach, fz - reach], [fx + reach, fz + reach]);
                    for m in ai.bodies_in(ax.world, lo, hi) {
                        let m = m.monster;
                        let Some(r) = ax.world.things.row(m) else {
                            continue;
                        };
                        let mp = &ax.world.things.props[r];
                        if ax.world.things.is_off(r) || truthy(mp, "dead") {
                            continue;
                        }
                        let ([mx, my, mz], rad) =
                            crate::combat::hit_sphere(ax.world.things.pos[r].to_array(), mp);
                        if py_hypot(mx - fx, mz - fz) <= reach + rad
                            && my - rad <= crown
                            && my + rad >= foot
                        {
                            hurt_monster(ai, ax, m, BURN_DAMAGE, source, blow);
                        }
                    }
                });
        }
    }

    /// `collision_runtime.sync_things(present, gone)` through the seam:
    /// a thing blown up this session that is not a husk has nothing there.
    fn sync_bodies(&self, cx: &mut Cx<'_>, present: &[Handle], gone: &[Handle]) {
        let blown: Vec<Handle> = present
            .iter()
            .copied()
            .filter(|&h| {
                self.exploded.iter().any(|e| e.0 == h) && !self.husks.iter().any(|k| k.prop == h)
            })
            .collect();
        cx.physics
            .sync_bodies(&mut cx.parts.reborrow(), cx.grid, present, gone, &blown);
    }

    /// `_clear_wrecks(now)`: husks and debris whose time is up go.
    fn clear_wrecks(&mut self, cx: &mut Cx<'_>) {
        let now = cx.now;
        let mut hidden = Vec::new();
        let mut kept = Vec::new();
        for husk in std::mem::take(&mut self.husks) {
            if husk.when <= now {
                set_hidden(&mut cx.parts, husk.prop, true);
                hidden.push(husk.prop);
            } else {
                kept.push(husk);
            }
        }
        self.husks = kept;
        let mut expired = Vec::new();
        if self.debris.iter().any(|d| d.1 <= now) {
            let (gone, left): (Vec<(Handle, f64)>, Vec<(Handle, f64)>) =
                self.debris.iter().partition(|d| d.1 <= now);
            expired = gone.into_iter().map(|d| d.0).collect();
            self.debris = left;
            self.remove_session_things(cx, &expired);
        }
        if !hidden.is_empty() {
            cx.gameplay.state.things_touched = true;
        }
        let left = self.husks.iter().map(|k| k.when);
        let left = left.chain(self.debris.iter().map(|d| d.1));
        self.wrecks_due = left.fold(f64::INFINITY, f64::min);
        if !hidden.is_empty() || !expired.is_empty() {
            self.sync_bodies(cx, &hidden, &expired);
        }
    }

    /// Whoever blew up and is due stands again where the map has it, whole,
    /// unless somebody is in its place: then once they have gone.
    fn come_back(&mut self, cx: &mut Cx<'_>) {
        let now = cx.now;
        let due: Vec<Handle> = self
            .coming
            .iter()
            .filter(|c| c.1 <= now)
            .map(|c| c.0)
            .collect();
        for h in due {
            let world = &*cx.parts.world;
            let Some(home) = cx.parts.writes.authored_pos(world, h).map(|p| p.to_array()) else {
                self.coming.retain(|c| c.0 != h);
                continue;
            };
            let (lo, hi) = self.box_of(world, cx.parts.root, h);
            let wide = (hi[0] - lo[0]).max(hi[2] - lo[2]) * 0.5 + 40.0;
            let high = (hi[1] - lo[1]) * 0.5 + 96.0;
            let in_it = |at: [f64; 3]| {
                (at[0] - home[0]).abs() < wide
                    && (at[2] - home[2]).abs() < wide
                    && (at[1] - home[1]).abs() < high
            };
            let mut players = cx.parts.players.iter().filter(|p| !p.vitals.dead);
            let taken = players
                .any(|p| in_it([p.body.pos.x, p.body.pos.y, p.body.pos.z].map(f64::from)))
                || (0..world.things.len()).any(|r| {
                    let p = &world.things.props[r];
                    in_it(world.things.pos[r].to_array())
                        && &*world.things.kind[r] == "monster"
                        && !p.get("dead").is_some_and(Value::truthy)
                        && !world.things.hidden(r)
                });
            if taken {
                if let Some(c) = self.coming.iter_mut().find(|c| c.0 == h) {
                    c.1 = now + 0.5;
                }
                continue;
            }
            self.coming.retain(|c| c.0 != h);
            let was = self.exploded.iter().find(|e| e.0 == h).is_some_and(|e| e.1);
            self.exploded.retain(|e| e.0 != h);
            self.husks.retain(|k| k.prop != h);
            if let Some(i) = self.tinted.iter().position(|t| t.0 == h) {
                let (_, tint) = self.tinted.remove(i);
                set_tint(&mut cx.parts, h, tint);
            }
            self.standing = None;
            set_hidden(&mut cx.parts, h, was);
            cx.gameplay.state.things_touched = true;
            self.sync_bodies(cx, &[h], &[]);
            let mut pcx = crate::pickups::Cx {
                parts: cx.parts.reborrow(),
                gameplay: &mut *cx.gameplay,
                grid: cx.grid,
                kill_height: cx.kill_height,
                physics: &mut *cx.physics,
                portals: None,
            };
            cx.pickups.stands_again(&mut pcx, h);
            self.fire_output(cx, h, "OnRespawn", None);
        }
    }

    // -- wrecks -----------------------------------------------------------

    /// `_husk(prop, physics, now)`: the barrel stays, scorched, knocked
    /// over or launched. True when it is a husk now (it has a body).
    fn husk(&mut self, cx: &mut Cx<'_>, h: Handle) -> bool {
        let Some(body) = self.physics(cx).and_then(|p| p.body(h)) else {
            return false;
        };
        let props = props_of(cx.parts.world, h).unwrap();
        let tint = props.get("tint").cloned();
        let launched = wreck_of(props) == "launched";
        let launch = setting(props, "husk_launch");
        let when = cx.now + setting(props, "husk_time").max(0.0);
        self.wrecks_due = self.wrecks_due.min(when);
        self.husks.push(Husk {
            prop: h,
            when,
            tint: tint.clone(),
        });
        match self.tinted.iter_mut().find(|t| t.0 == h) {
            Some(t) => t.1 = tint,
            None => self.tinted.push((h, tint)),
        }
        let husk_tint = Value::Array(HUSK_TINT.iter().map(|v| Value::Float(*v)).collect());
        set_tint(&mut cx.parts, h, Some(husk_tint));
        cx.gameplay.state.things_touched = true;
        if launched {
            self.throw(cx, h, body, launch, HUSK_TUMBLE);
        } else {
            self.throw(cx, h, body, HUSK_KNOCK, HUSK_KNOCK_TUMBLE);
        }
        true
    }

    /// `_throw(prop, body, physics, strength, tumble)`.
    fn throw(&mut self, cx: &mut Cx<'_>, h: Handle, body: BodyPose, strength: f64, tumble: f64) {
        let m = if body.mass != 0.0 {
            body.mass
        } else {
            STANDARD_MASS
        };
        let mass = (m / STANDARD_MASS).max(1.0);
        self.serial += 1;
        let a = (self.serial as f64 * 0.61803398875) % 1.0;
        let b = (self.serial as f64 * 0.75487766625) % 1.0;
        let turn = 2.0 * PI * a;
        let [w, x, y, z] = body.orientation;
        let [cx_, cy, cz] = body.centre;
        let radius = body.half_extents[0].max(1.0);
        let up = [
            2.0 * (x * y - w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z + w * x),
        ];
        let standing = up[1].abs().min(1.0);
        let mut side = (det::cos(turn), det::sin(turn));
        let flat = py_hypot(up[0], up[2]);
        if standing < 0.7 && flat > 1e-6 {
            let sign = if b < 0.5 { 1.0 } else { -1.0 };
            side = (sign * up[0] / flat, sign * up[2] / flat);
        }
        let mut rise = standing * self.headroom(cx, cx_, cy, cz);
        if let Some(away) = self.away_from_walls(cx, cx_, cy, cz, radius + HUSK_WALL_REACH) {
            side = away;
            rise *= 0.5;
        }
        let lean = 0.35 + 0.65 * (1.0 - rise);
        let lift = 0.2 + 0.8 * rise;
        let velocity = [
            side.0 * strength * lean / mass,
            strength * lift / det::powf(mass, 0.5),
            side.1 * strength * lean / mass,
        ];
        let spin = [side.1 * tumble, b * 2.0, -side.0 * tumble];
        if let Some(p) = self.physics(cx) {
            p.wake(h, velocity, Some(spin));
        }
    }

    fn sight(&self, cx: &Cx<'_>, a: [f64; 3], b: [f64; 3]) -> bool {
        cx.grid
            .has_line_of_sight(v3(a[0], a[1], a[2]), v3(b[0], b[1], b[2]), true)
    }

    /// `_headroom(cx, cy, cz)`.
    fn headroom(&self, cx: &Cx<'_>, x: f64, y: f64, z: f64) -> f64 {
        if self.sight(cx, [x, y, z], [x, y + HUSK_HEADROOM, z]) {
            1.0
        } else if self.sight(cx, [x, y, z], [x, y + HUSK_HEADROOM / 3.0, z]) {
            0.4
        } else {
            0.1
        }
    }

    /// `_away_from_walls(cx, cy, cz, reach)`.
    fn away_from_walls(
        &self,
        cx: &Cx<'_>,
        x: f64,
        y: f64,
        z: f64,
        reach: f64,
    ) -> Option<(f64, f64)> {
        let (mut ax, mut az) = (0.0, 0.0);
        let mut hit = false;
        for k in 0..8 {
            let t = k as f64 * PI / 4.0;
            let (dx, dz) = (det::cos(t), det::sin(t));
            if !self.sight(cx, [x, y, z], [x + dx * reach, y, z + dz * reach]) {
                ax -= dx;
                az -= dz;
                hit = true;
            }
        }
        let length = py_hypot(ax, az);
        if !hit || length < 1e-6 {
            return None;
        }
        Some((ax / length, az / length))
    }

    /// `_throw_debris(prop, centre, count, physics, now)`.
    fn throw_debris(
        &mut self,
        cx: &mut Cx<'_>,
        h: Handle,
        centre: [f64; 3],
        count: i64,
    ) -> Vec<Handle> {
        let name = match props_of(cx.parts.world, h).and_then(|p| p.get("name")) {
            Some(v) if v.truthy() => py_str(v),
            _ => "barrel".into(),
        };
        let count = (count.max(0) as usize).min(DEBRIS_MAX);
        let models = [DEBRIS_MODEL_PATH];
        self.throw_pieces(cx, &name, &models, centre, count, DEBRIS_SPEED, DEBRIS_TIME)
    }

    /// `count` pieces of `models` in turn fly from `centre` to all sides.
    #[allow(clippy::too_many_arguments)]
    fn throw_pieces(
        &mut self,
        cx: &mut Cx<'_>,
        name: &str,
        models: &[&str],
        centre: [f64; 3],
        count: usize,
        speed: f64,
        lasts: f64,
    ) -> Vec<Handle> {
        if self.physics(cx).is_none() || count == 0 {
            return Vec::new();
        }
        let now = cx.now;
        let mut pieces = Vec::new();
        for k in 0..count {
            self.serial += 1;
            let s = self.serial as f64;
            let (a, b, c) = (
                (s * 0.61803398875) % 1.0,
                (s * 0.75487766625) % 1.0,
                (s * 0.56984029099) % 1.0,
            );
            let turn = 2.0 * PI * (k as f64 + a) / count as f64;
            let mut props = Map::new();
            props.insert("name", Value::Str(format!("{name}_debris{k}")));
            props.insert("model_path", Value::Str(models[k % models.len()].into()));
            props.insert("physics_enabled", Value::Bool(true));
            props.insert("no_collision", Value::Bool(false));
            props.insert("collision_shape", Value::Str("aabb".into()));
            props.insert("carry_enabled", Value::Bool(false));
            props.insert("mass", Value::Float(STANDARD_MASS));
            props.insert("bounciness", Value::Float(0.25));
            props.insert(
                "rotation",
                Value::Array(vec![
                    Value::Float(0.0),
                    Value::Float(turn * (180.0 / PI)),
                    Value::Float(0.0),
                ]),
            );
            props.insert("is_debris", Value::Bool(true));
            let offset = 14.0;
            let pos = [
                centre[0] + det::cos(turn) * offset,
                centre[1] + (b - 0.5) * 20.0,
                centre[2] + det::sin(turn) * offset,
            ];
            let piece = self.add_session_thing(cx, "prop_physics", pos, props);
            pieces.push((piece, turn, b, c));
        }
        let made: Vec<Handle> = pieces.iter().map(|p| p.0).collect();
        self.sync_bodies(cx, &made, &[]);
        for (piece, turn, b, c) in pieces {
            let out = speed * (0.6 + 0.6 * c);
            let velocity = [
                det::cos(turn) * out,
                speed * (0.5 + 0.7 * b),
                det::sin(turn) * out,
            ];
            let spin = [(b - 0.5) * 24.0, (c - 0.5) * 12.0, (0.5 - c) * 24.0];
            cx.physics.wake(piece, velocity, Some(spin));
            let when = now + lasts * (0.8 + 0.4 * c);
            self.wrecks_due = self.wrecks_due.min(when);
            self.debris.push((piece, when));
        }
        made
    }

    /// A body is blown to pieces: they fly from `centre`. The oldest go when
    /// there are too many.
    pub fn gib(&mut self, cx: &mut Cx<'_>, centre: [f64; 3]) {
        let now = cx.now;
        self.gibs.retain(|g| now - g.1 < 1.0);
        self.gibs.push((centre, now));
        let old = self.debris.len().saturating_sub(GIBS_MAX - GIBS);
        for piece in &mut self.debris[..old] {
            piece.1 = now;
            self.wrecks_due = now;
        }
        self.throw_pieces(cx, "gib", &GIB_MODELS, centre, GIBS, GIB_SPEED, GIB_TIME);
    }

    /// The monster `h` is not seen any more until it is alive again.
    pub(crate) fn hide_remains(&mut self, cx: &mut Cx<'_>, h: Handle) {
        edit(&mut cx.parts, h, |p| {
            p.insert("hidden", Value::Bool(true));
            p.insert("gibbed", Value::Bool(true));
        });
        cx.gameplay.state.things_touched = true;
    }

    /// `_scorch(prop, base, radius, now)`: a burn mark on the floor under
    /// where it stood.
    fn scorch(&mut self, cx: &mut Cx<'_>, base: [f64; 3], radius: f64) -> Option<usize> {
        // `layer_of(SCORCH_IMAGE)`: the image is in the decal folder.
        let image = cx
            .parts
            .root
            .join("assets/textures/decals")
            .join(SCORCH_IMAGE);
        if !image.is_file() {
            return None;
        }
        let found = cx
            .grid
            .raycast_down(base[0], base[2], base[1] + 16.0, PASS_SHOTS)?;
        if base[1] - found > 96.0 {
            return None; // nothing under it near enough to mark
        }
        self.serial += 1;
        let turn = ((self.serial as f64 * 0.61803398875) % 1.0) * 2.0 * PI;
        let width = (radius * SCORCH_FRACTION).max(48.0);
        self.scorches.push(Scorch {
            centre: [base[0], found, base[2]],
            forward: [0.0, -1.0, 0.0],
            width,
            depth: 48.0,
            image: SCORCH_IMAGE,
            born: cx.now,
            roll: turn,
        });
        Some(self.scorches.len() - 1)
    }

    // -- going off --------------------------------------------------------

    /// The explosive prop `h` is lost (it fell into a pit): away without a
    /// bang until it respawns.
    pub(crate) fn lose_prop(&mut self, cx: &mut Cx<'_>, h: Handle) {
        let Some(props) = props_of(cx.parts.world, h) else {
            return;
        };
        let was_hidden = truthy(props, "hidden");
        let after = finite(props.get("explosive_respawn"), 0.0);
        self.put_out(cx, h);
        self.exploded.push((h, was_hidden));
        self.damage_taken.retain(|e| e.0 != h);
        self.coming.retain(|c| c.0 != h);
        self.coming.push((h, cx.now + after));
        self.drop_explosive(h);
        self.take_blame(h);
        self.thrown.retain(|t| t.0 != h);
        set_hidden(&mut cx.parts, h, true);
        cx.gameplay.state.things_touched = true;
        self.sync_bodies(cx, &[h], &[]);
    }

    /// `explode_prop(prop, now)`: the model is removed (or left a husk)
    /// and, at the same moment, an EXPLOSION Effect is spawned where it was
    /// and explodes. Returns the Effect.
    pub fn explode_prop(&mut self, cx: &mut Cx<'_>, h: Handle) -> Option<Handle> {
        let world = &*cx.parts.world;
        let props = props_of(world, h)?.clone();
        let root = cx.parts.root;
        let centre = self.centre(world, root, h);
        let (lo, _) = self.box_of(world, root, h);
        self.put_out(cx, h);
        self.exploded.push((h, truthy(&props, "hidden")));
        self.damage_taken.retain(|e| e.0 != h);
        self.coming.retain(|c| c.0 != h);
        let after = finite(props.get("explosive_respawn"), 0.0);
        if after > 0.0 {
            self.coming.push((h, cx.now + after));
        }
        self.drop_explosive(h);
        let wreck = wreck_of(&props);
        if !(wreck != "pieces" && self.husk(cx, h)) {
            set_hidden(&mut cx.parts, h, true);
            cx.gameplay.state.things_touched = true;
            self.sync_bodies(cx, &[h], &[]);
        }
        let hi = self.box_of(cx.parts.world, root, h).1;
        let base = [centre[0], lo[1], centre[2]];
        let size = ((hi[0] - lo[0]).max(hi[2] - lo[2]), hi[1] - lo[1]);
        let effect_props = barrel_effect_props(&props, size);
        let effect = self.add_session_thing(cx, "Effect", base, effect_props);
        self.fire_output(cx, h, "OnExplode", None);
        let blame = self.take_blame(h);
        let origin = self.origin(h, blame);
        self.thrown.retain(|t| t.0 != h);
        self.explode_effect(cx, effect, origin);
        if wreck == "pieces" {
            let count = setting(&props, "debris") as i64;
            self.throw_debris(cx, h, centre, count);
        }
        if flag(props.get("scorch"), true) {
            self.scorch(cx, base, number(&props, "explosion_radius"));
        }
        Some(effect)
    }

    /// `explode_effect(effect, logic, now, source)`: play the Effect's
    /// explosion and sound, shake, the noise monsters hear, `OnExplode`
    /// (and `OnChanged` if it became an EXPLOSION for good), and its blast.
    /// Returns the type it will go back to.
    pub fn explode_effect(&mut self, cx: &mut Cx<'_>, effect: Handle, source: Origin) -> String {
        let now = cx.now;
        let Some(props) = props_of(cx.parts.world, effect).cloned() else {
            return "EXPLOSION".into();
        };
        let current = authored_type(&props).trim().to_uppercase();
        let mut became = false;
        let return_to = if current != "EXPLOSION" && returns_after_explosion(&props) {
            current
        } else {
            let turn_into = current != "EXPLOSION";
            edit(&mut cx.parts, effect, |p| {
                if turn_into {
                    p.insert("effect_type", Value::Str("EXPLOSION".into()));
                }
                p.insert("preview", Value::Bool(false));
            });
            became = turn_into;
            "EXPLOSION".into()
        };
        let world = &*cx.parts.world;
        self.effects.trigger_explosion(
            world,
            effect,
            now,
            Some(&return_to),
            &mut cx.monsters.combat.rng,
        );
        let props = props_of(world, effect).cloned().unwrap_or_default();
        let pos = pos_of(world, effect);
        queue_explosion_sound(&mut cx.gameplay.state.sounds, pos, &props);
        let centre = blast_centre(pos, &props);
        let (damage, radius, force) = blast_settings(&props);
        self.shake_for_explosion(cx, centre, radius, explosion_shake(&props));
        cx.monsters
            .combat
            .noise
            .emit(centre, "explosion", EXPLOSION_LOUDNESS, now);
        self.fire_output(cx, effect, "OnExplode", None);
        if became {
            self.fire_output(cx, effect, "OnChanged", Some("EXPLOSION"));
        }
        if radius > 0.0 && (damage > 0.0 || force > 0.0) {
            self.blast(cx, centre, radius, damage, force, source, false);
        }
        return_to
    }

    /// `shake_for_explosion(logic, centre, radius, strength, now)`: the
    /// intensity started (0: none).
    pub fn shake_for_explosion(
        &mut self,
        cx: &Cx<'_>,
        centre: [f64; 3],
        radius: f64,
        strength: f64,
    ) -> f64 {
        if strength <= 0.0 {
            return 0.0;
        }
        // As the player nearest to it feels it.
        let players = &cx.parts.players;
        let near = players.nearest_living(centre).unwrap_or(0);
        let [px, py, pz] = players[near].pos();
        let [cx_, cy, cz] = centre;
        let reach = (radius * SHAKE_REACH_RADII).max(SHAKE_MIN_REACH);
        let d = det::powf(
            (px - cx_) * (px - cx_) + (py - cy) * (py - cy) + (pz - cz) * (pz - cz),
            0.5,
        );
        if !(d < reach) {
            return 0.0;
        }
        let near = 1.0 - d / reach;
        let intensity = f64::min(1.0, strength * near * near);
        if intensity <= 0.0 {
            return 0.0;
        }
        let (lo, hi) = SHAKE_DURATION;
        self.shake
            .start(intensity, lo + (hi - lo) * intensity, cx.now);
        intensity
    }

    /// `preview_explosion(effect, effect_store, game_state, now)`: the
    /// editor's play of an Effect's explosion -- the row alone, back to
    /// the authored type when it has played; no output fires.
    pub fn preview_explosion(
        &mut self,
        world: &World,
        effect: Handle,
        now: f64,
        rng: &mut PyRandom,
    ) {
        let Some(props) = props_of(world, effect) else {
            return;
        };
        let authored = authored_type(props);
        self.effects
            .trigger_explosion(world, effect, now, Some(&authored), rng);
        let pos = pos_of(world, effect);
        let props = props.clone();
        queue_explosion_sound(&mut self.sounds, pos, &props);
    }

    /// `finish_explosions(logic, now)`: every explosion that has played
    /// goes back to its type, each firing `OnExplodeFinished`; a
    /// projectile's fireball is due to go `TRANSIENT_LINGER` later.
    pub fn finish_explosions(&mut self, cx: &mut Cx<'_>) -> Vec<(Handle, String)> {
        if !self.effects.has_returns() {
            return Vec::new();
        }
        let now = cx.now;
        let finished =
            self.effects
                .finish_explosions(cx.parts.world, now, &mut cx.monsters.combat.rng);
        for (h, _) in &finished {
            self.fire_output(cx, *h, "OnExplodeFinished", None);
        }
        if !finished.is_empty() && !self.transient.is_empty() {
            // `spent(finished, now)`.
            for (h, _) in &finished {
                if self.transient.contains(h) {
                    self.transient_due.push((now + TRANSIENT_LINGER, *h));
                }
            }
        }
        finished
    }

    /// `_clear_transient(now)`.
    fn clear_transient(&mut self, cx: &mut Cx<'_>) {
        let now = cx.now;
        let due: Vec<Handle> = self
            .transient_due
            .iter()
            .filter(|e| e.0 <= now)
            .map(|e| e.1)
            .collect();
        if due.is_empty() {
            return;
        }
        self.transient_due.retain(|e| e.0 > now);
        self.transient.retain(|h| !due.contains(h));
        self.remove_session_things(cx, &due);
    }

    /// `explode_at(centre, damage, radius, force, now, source)`: a
    /// projectile's explosion -- the EXPLOSION Effect, its blast falling
    /// off with distance, a scorch. Returns the Effect.
    pub fn explode_at(
        &mut self,
        cx: &mut Cx<'_>,
        centre: [f64; 3],
        damage: f64,
        radius: f64,
        force: f64,
        source: Origin,
    ) -> Handle {
        self.serial += 1;
        let name = format!("projectile_explosion_{}", self.serial);
        let (base, props) = projectile_effect(centre, radius, &name);
        let effect = self.add_session_thing(cx, "Effect", base, props);
        self.transient.push(effect);
        self.explode_effect(cx, effect, source);
        if radius > 0.0 && (damage > 0.0 || force > 0.0) {
            self.blast(cx, centre, radius, damage, force, source, true);
        }
        self.scorch(cx, centre, radius);
        effect
    }

    /// `blast(centre, radius, damage, force, now, source, damage_falloff)`:
    /// damage and push everything within `radius` of `centre` that the
    /// blast can see.
    #[allow(clippy::too_many_arguments)]
    pub fn blast(
        &mut self,
        cx: &mut Cx<'_>,
        centre: [f64; 3],
        radius: f64,
        damage: f64,
        force: f64,
        origin: Origin,
        damage_falloff: bool,
    ) {
        let (source, blow) = (origin.blame, origin.blow(centre));
        let now = cx.now;
        let [cx_, cy, cz] = centre;
        let grid = cx.grid;
        let seen =
            |x: f64, y: f64, z: f64| grid.has_line_of_sight(v3(cx_, cy, cz), v3(x, y, z), true);
        let falloff = |d: f64| f64::max(0.0, 1.0 - d / radius);
        let hurt = |d: f64| {
            if damage_falloff {
                damage * falloff(d)
            } else {
                damage
            }
        };

        // The players, in order.
        let only = self.only_player;
        for place in 0..cx.parts.players.len() {
            let p = &cx.parts.players[place];
            if p.vitals.dead || only.is_some_and(|id| id != p.id) {
                continue;
            }
            let [px, py, pz] = p.pos();
            let half = p.body.height * 0.5;
            let ny = f64::min(f64::max(cy, py - half), py + half);
            let d = det::powf(
                (px - cx_) * (px - cx_) + (ny - cy) * (ny - cy) + (pz - cz) * (pz - cz),
                0.5,
            );
            if d <= radius && seen(px, ny, pz) {
                let own = damage_falloff && source == Some(Blame::Player(p.id));
                let share = if own { OWN_ROCKET } else { 1.0 };
                if hurt(d) > 0.0 {
                    hurt_player(
                        cx.parts.world,
                        cx.parts.players,
                        place,
                        hurt(d) * share,
                        &blow,
                        &mut cx.gameplay.state,
                        &mut cx.monsters.combat.rng,
                    );
                }
                let push = force * ACTOR_PUSH * falloff(d);
                if push > 0.0 {
                    let (hx, hz) = (px - cx_, pz - cz);
                    let flat = det::powf(hx * hx + hz * hz, 0.5);
                    let v = &mut cx.parts.players[place].body.velocity;
                    if flat > 1e-3 {
                        v.x = (v.x as f64 + hx / flat * push) as f32;
                        v.z = (v.z as f64 + hz / flat * push) as f32;
                    }
                    let lift = f64::max(v.y as f64, push * PLAYER_LIFT);
                    v.y = if damage_falloff {
                        // By how far under them it went off.
                        let long = det::powf(hx * hx + hz * hz + (py - cy) * (py - cy), 0.5);
                        let up = push * ((py - cy) / long.max(1.0)).max(0.0);
                        let thrown = f64::min(f64::max(v.y as f64, 0.0) + up, THROWN_AT_MOST);
                        f64::max(lift, thrown)
                    } else {
                        lift
                    } as f32;
                }
            }
        }

        // Monsters.
        let gibbed = &mut self.gibbed;
        let parts = cx.parts.reborrow();
        cx.monsters
            .with_ai(parts, cx.gameplay, grid, now, |ai, ax| {
                let (lo, hi) = ([cx_ - radius, cz - radius], [cx_ + radius, cz + radius]);
                for m in ai.bodies_in(ax.world, lo, hi) {
                    let m = m.monster;
                    let Some(r) = ax.world.things.row(m) else {
                        continue;
                    };
                    let mp = &ax.world.things.props[r];
                    if ax.world.things.is_off(r) || truthy(mp, "dead") {
                        continue;
                    }
                    let ([mx, my, mz], rad) =
                        crate::combat::hit_sphere(ax.world.things.pos[r].to_array(), mp);
                    let d = f64::max(
                        det::powf(
                            (mx - cx_) * (mx - cx_) + (my - cy) * (my - cy) + (mz - cz) * (mz - cz),
                            0.5,
                        ) - rad,
                        0.0,
                    );
                    if d > radius || !seen(mx, my, mz) {
                        continue;
                    }
                    let own = damage_falloff && source == Some(Blame::Monster(m));
                    let amount = hurt(d) * if own { OWN_ROCKET } else { 1.0 };
                    if amount > 0.0 && (!damage_falloff || py_round(amount) > 0) {
                        hurt_monster(ai, ax, m, py_round(amount), source, blow);
                        if props_of(ax.world, m).is_some_and(|p| truthy(p, "dead")) {
                            gibbed.push([mx, my, mz]);
                        }
                    }
                    // By momentum: the push is the speed it gives the standard
                    // 20 kg body.
                    let mass = mass_of(ai, ax.world, m);
                    let push = force * ACTOR_PUSH * falloff(d) * STANDARD_MASS / mass.max(1e-6);
                    if push > 0.0 {
                        ai.knock_back(m, mx - cx_, mz - cz, push);
                        if damage_falloff {
                            let up = push * ((my - cy) / (d + rad).max(1.0)).max(0.0);
                            ai.throw_up(ax.world, m, up, THROWN_AT_MOST);
                        }
                    }
                }
            });

        // Other explosive Props: they go off in turn.
        let root = cx.parts.root;
        let others = self.explosives(cx.parts.world).to_vec();
        for other in others {
            if self.pending.iter().any(|p| p.1 == other) {
                continue;
            }
            let (lo, hi) = self.box_of(cx.parts.world, root, other);
            let (ox, oy, oz) = (
                (lo[0] + hi[0]) * 0.5,
                (lo[1] + hi[1]) * 0.5,
                (lo[2] + hi[2]) * 0.5,
            );
            let reach = f64::max(hi[0] - lo[0], hi[2] - lo[2]) * 0.5;
            let d = f64::max(
                det::powf(
                    (ox - cx_) * (ox - cx_) + (oy - cy) * (oy - cy) + (oz - cz) * (oz - cz),
                    0.5,
                ) - reach,
                0.0,
            );
            if d > radius {
                continue;
            }
            // Its own box would hide its centre: look at the near side.
            if d > 0.0 {
                let k = reach / f64::max(d + reach, 1e-6);
                let (tx, ty, tz) = (ox + (cx_ - ox) * k, oy + (cy - oy) * k, oz + (cz - oz) * k);
                self.sight_tests += 1;
                if !seen(tx, ty, tz) {
                    continue;
                }
            }
            let hits = &mut cx.gameplay.state.hits;
            let (world, players) = (&*cx.parts.world, &*cx.parts.players);
            let landed = self.hit_prop(world, other, hurt(d), CHAIN_DELAY, now, source, |left| {
                hits.ask_thing(world, players, other, || left, hurt(d), &blow)
            });
            if source.is_none() && landed > 0.0 {
                self.credit(other, blow.by);
            }
            self.light_fires(cx);
        }

        // Physics Props are shoved -- solid or not -- and only those.
        if !self.physics_enabled || force <= 0.0 {
            return;
        }
        let mut near_props = Vec::new();
        cx.pickups.props_within(cx_, cz, radius, &mut near_props);
        for prop in near_props {
            let world = &*cx.parts.world;
            let Some(pp) = props_of(world, prop) else {
                continue;
            };
            if !flag(pp.get("physics_enabled"), false) {
                continue;
            }
            if self.is_exploded(prop) || world.is_hidden(ObjectRef::Thing(prop)) {
                continue;
            }
            let [bx, by, bz] = self.centre(world, root, prop);
            let (hx, hy, hz) = (bx - cx_, by - cy, bz - cz);
            let d = det::powf(hx * hx + hy * hy + hz * hz, 0.5);
            if d >= radius {
                continue;
            }
            let push = force * falloff(d) * STANDARD_MASS;
            let vec = if d > 1e-3 {
                [hx / d * push, f64::max(hy / d, 0.25) * push, hz / d * push]
            } else {
                [0.0, push, 0.0]
            };
            // At the side nearest the blast: kicked over and spun as well
            // as thrown.
            let (lo, hi) = self.box_of(world, root, prop);
            let mut near = [0.0; 3];
            for i in 0..3 {
                near[i] = f64::min(f64::max(centre[i], lo[i]), hi[i]);
            }
            cx.physics.impulse(prop, vec, Some(near));
            if let Some(Blame::Player(id)) = source {
                cx.physics.blame_player(prop, id);
            }
        }
        // Brushes made prop_physics the same.
        for (brush, [bx, by, bz], pose) in cx.physics.brushes() {
            let (hx, hy, hz) = (bx - cx_, by - cy, bz - cz);
            let d = det::powf(hx * hx + hy * hy + hz * hz, 0.5);
            let Some(rec) = cx.parts.world.brushes.record(brush).filter(|_| d < radius) else {
                continue;
            };
            let push = force * falloff(d) * STANDARD_MASS;
            let vec = if d > 1e-3 {
                [hx / d * push, f64::max(hy / d, 0.25) * push, hz / d * push]
            } else {
                [0.0, push, 0.0]
            };
            let b = fio_geometry::placement::world_bounds(rec, cx.parts.solver, pose.as_ref());
            let near = [0, 1, 2].map(|i| f64::min(f64::max(centre[i], b[i]), b[i + 3]));
            let blamed = match source {
                Some(Blame::Player(id)) => Some(id),
                _ => None,
            };
            cx.physics.impulse_brush(brush, vec, near, blamed);
        }
    }

    // -- saved games ------------------------------------------------------

    /// `capture(now)`: damage taken, barrels burning (seconds left), blown
    /// up (hidden before), husks (seconds left, tint before), by entity id.
    pub fn capture(&mut self, world: &World, now: f64) -> Value {
        let ident = |h: Handle| -> String {
            props_of(world, h)
                .and_then(|p| p.get("id"))
                .filter(|v| v.truthy())
                .map(py_str)
                .unwrap_or_default()
        };
        let standing = self.explosives(world).to_vec();
        let mut damage = Map::new();
        for &(h, taken) in &self.damage_taken {
            if standing.contains(&h) && !ident(h).is_empty() {
                damage.insert(ident(h).as_str(), Value::Float(taken));
            }
        }
        let mut burning = Map::new();
        for b in &self.burning {
            if !ident(b.prop).is_empty() {
                burning.insert(
                    ident(b.prop).as_str(),
                    Value::Float((b.when - now).max(0.0)),
                );
            }
        }
        let mut exploded = Map::new();
        for &(h, was) in &self.exploded {
            if !ident(h).is_empty() {
                exploded.insert(ident(h).as_str(), Value::Bool(was));
            }
        }
        let mut coming = Map::new();
        for &(h, when) in &self.coming {
            if !ident(h).is_empty() {
                coming.insert(ident(h).as_str(), Value::Float((when - now).max(0.0)));
            }
        }
        let mut husks = Map::new();
        for husk in &self.husks {
            if !ident(husk.prop).is_empty() {
                let mut m = Map::new();
                m.insert("left", Value::Float((husk.when - now).max(0.0)));
                m.insert("tint", husk.tint.clone().unwrap_or(Value::Null));
                husks.insert(ident(husk.prop).as_str(), Value::Object(m));
            }
        }
        let mut out = Map::new();
        out.insert("damage", Value::Object(damage));
        out.insert("burning", Value::Object(burning));
        out.insert("exploded", Value::Object(exploded));
        out.insert("husks", Value::Object(husks));
        if !coming.is_empty() {
            out.insert("coming", Value::Object(coming));
        }
        Value::Object(out)
    }

    /// `restore(data, now)`: what [`Explosions::capture`] kept, onto the
    /// restored world. Burning barrels catch again, quietly.
    pub fn restore(&mut self, cx: &mut Cx<'_>, data: &Value) {
        let Some(data) = data.as_object() else { return };
        let now = cx.now;
        let lit: Vec<Handle> = self.burning.iter().map(|b| b.prop).collect();
        for h in lit {
            self.put_out(cx, h);
        }
        // What this session threw about is not the save's.
        let ours = std::mem::take(&mut self.debris).into_iter().map(|d| d.0);
        let ours = ours.chain(std::mem::take(&mut self.transient)).collect::<Vec<_>>();
        self.remove_session_things(cx, &ours);
        self.sync_bodies(cx, &[], &ours);
        self.reset();
        let world = &*cx.parts.world;
        let by_id = |ident: &str| -> Option<Handle> {
            let t = &world.things;
            (0..t.len())
                .find(|&r| {
                    t.props[r]
                        .get("id")
                        .filter(|v| v.truthy())
                        .map(py_str)
                        .as_deref()
                        == Some(ident)
                })
                .map(|r| t.handle(r))
        };
        let items = |name: &str| -> Vec<(String, Value)> {
            match data.get(name) {
                Some(Value::Object(m)) => {
                    m.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
                }
                _ => Vec::new(),
            }
        };
        for (ident, was) in items("exploded") {
            if let Some(h) = by_id(&ident) {
                self.exploded.push((h, was.truthy()));
            }
        }
        for (ident, left) in items("coming") {
            if let Some(h) = by_id(&ident) {
                self.coming.push((h, now + finite(Some(&left), 0.0)));
            }
        }
        for (ident, saved) in items("husks") {
            if let (Some(h), Some(saved)) = (by_id(&ident), saved.as_object()) {
                let tint = saved
                    .get("tint")
                    .cloned()
                    .filter(|v| !matches!(v, Value::Null));
                let when = now + finite(saved.get("left"), 0.0);
                self.wrecks_due = self.wrecks_due.min(when);
                self.husks.push(Husk {
                    prop: h,
                    when,
                    tint: tint.clone(),
                });
                self.tinted.push((h, tint));
            }
        }
        for (ident, taken) in items("damage") {
            if let Some(h) = by_id(&ident) {
                self.set_taken(h, finite(Some(&taken), 0.0));
            }
        }
        for (ident, left) in items("burning") {
            if let Some(h) = by_id(&ident) {
                if !self.is_exploded(h) {
                    self.ignite(h, now + finite(Some(&left), 0.0), true);
                }
            }
        }
        self.standing = None;
        self.light_fires(cx);
    }
}

impl Explosions {
    /// A piece of debris a save tells of, thrown again: its record, and how
    /// long it has left.
    pub(crate) fn throw_again(&mut self, cx: &mut Cx<'_>, rec: &Map, left: f64) -> Handle {
        let h = cx.parts.world.add_thing_record(rec);
        cx.gameplay.state.session_things.push(h);
        cx.gameplay.state.things_touched = true;
        cx.parts.index.added(cx.parts.world, h);
        self.sync_bodies(cx, &[h], &[]);
        let when = cx.now + left;
        self.wrecks_due = self.wrecks_due.min(when);
        self.debris.push((h, when));
        h
    }
}

/// A thing record when the class registry cannot build one.
fn bare_record(class: &str, pos: [f64; 3], props: Map) -> Map {
    let kind = if class == "Effect" {
        "effect"
    } else {
        "prop_physics"
    };
    let mut rec = Map::new();
    rec.insert("type", Value::Str(kind.into()));
    rec.insert(
        "pos",
        Value::Array(pos.iter().map(|v| Value::Float(*v)).collect()),
    );
    rec.insert("properties", Value::Object(props));
    rec
}

/// `monster_ai.mass_of(monster)`: its table row's mass, else its type's.
fn mass_of(ai: &fio_ai::MonsterAi, world: &World, m: Handle) -> f64 {
    let t = &ai.table;
    match t.row_of.get(&m) {
        Some(&r) if r < t.count && t.monsters[r] == m => t.mass[r],
        _ => props_of(world, m).map_or(85.0, fio_ai::constants::monster_mass),
    }
}

/// `_hurt_monster(monster, damage, source)`: it turns on the monster to
/// blame, or on the player; a monster is not angry with itself.
fn hurt_monster(
    ai: &mut fio_ai::MonsterAi,
    ax: &mut fio_ai::Cx<'_>,
    m: Handle,
    damage: i64,
    source: Option<Blame>,
    blow: Blow,
) {
    let attacker = match source {
        Some(Blame::Monster(a)) if a != m => Some(a),
        _ => None,
    };
    if !ai.apply_monster_damage(ax, m, damage, attacker, None, blow) {
        return;
    }
    if matches!(source, Some(Blame::Player(_)))
        && !props_of(ax.world, m).is_some_and(|p| truthy(p, "dead"))
    {
        ax.world.remove_thing_property(m, "_aggro_target");
        ax.world.set_thing_property(m, "awake", Value::Bool(true));
    }
}

/// `queue_explosion_sound(game_state, effect)`: the explosion's sound from
/// where it is (positional), at its `explosion_volume`.
fn queue_explosion_sound(sounds: &mut Vec<SoundRequest>, pos: [f64; 3], props: &Map) {
    let volume = explosion_volume(props);
    if volume <= 0.0 {
        return;
    }
    sounds.push(SoundRequest::Play(
        Play::new(EXPLOSION_SOUND, volume).at(pos, None),
    ));
}
