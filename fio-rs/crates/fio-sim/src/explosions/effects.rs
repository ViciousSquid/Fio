//! The Effects' execution state a Play session keeps: which family each
//! Effect plays as, when its playback started, its lifetime, its animation
//! phase, and the explosions that hand back to another type when they end.
//!
//! Python reference: `engine/effect_table.py::EffectStore` -- `_append`,
//! `begin_session` / `rebuild`, `sync_authored`, `refresh_authored`,
//! `set_type`, `trigger_explosion`, `returning`, `finish_explosions`,
//! `cancel_returns` -- and the entity table's reconcile, which syncs an
//! Effect the store has not seen yet (`EntityTable._resolve_row`'s
//! `sync_authored`).
//!
//! The rows are what the renderer reads to draw a fireball (family,
//! `spawn_time`, `lifetime`, `phase`, `active`); `generation` moves when one
//! of those changes, as Python's does.
//!
//! ## Python's `random`
//!
//! Every new row draws one `random.random()` for its phase (`_append`), and
//! so does every `set_type`; Python's module-level generator is the one the
//! monster AI and the pain cries draw from (`Combat::rng`), so the draws are
//! made here in Python's order: at Play start one per Effect in thing order
//! (`begin_session`), one when an explosion is set off on an Effect the
//! store has not seen (`trigger_explosion` -> `sync_authored`), one per new
//! Effect at the frame's projection ([`EffectStore::project`]), one per
//! explosion handed back (`finish_explosions` -> `set_type`).

use fio_ai::rng::PyRandom;
use fio_json::Map;
use fio_logic::pystr::{py_float_of, py_str};
use fio_world::fasthash::FastMap;
use fio_world::{Handle, World};

use crate::watch::{Watch, EFFECT};

/// `FAMILY_FIRE` ... `FAMILY_PARTICLES`.
pub const FAMILY_FIRE: u8 = 0;
pub const FAMILY_EXPLOSION: u8 = 1;
pub const FAMILY_ORB: u8 = 2;
pub const FAMILY_CUSTOM: u8 = 3;
pub const FAMILY_PARTICLES: u8 = 4;

/// The thing kind token of an Effect.
pub const EFFECT_KIND: &str = "effect";

/// `effect_family(value)`: an authored Effect type's family (FIRE for
/// anything else).
pub fn effect_family(value: &str) -> u8 {
    match value.trim().to_uppercase().as_str() {
        "EXPLOSION" => FAMILY_EXPLOSION,
        "ORB" => FAMILY_ORB,
        "CUSTOM" => FAMILY_CUSTOM,
        "PARTICLES" => FAMILY_PARTICLES,
        _ => FAMILY_FIRE,
    }
}

/// The authored `effect_type` (`props.get("effect_type", "FIRE")`; a falsy
/// value is FIRE, as `str(value or EFFECT_FIRE)`).
pub fn authored_type(props: &Map) -> String {
    match props.get("effect_type") {
        Some(v) if v.truthy() => py_str(v),
        _ => "FIRE".into(),
    }
}

/// `EffectStore._lifetime(thing)`: at least 0.01 s, 0.5 when unreadable;
/// stored as `float32`.
fn lifetime_of(props: &Map) -> f32 {
    let value = match props.get("lifetime") {
        None => 0.5,
        Some(v) => match py_float_of(v) {
            Some(f) => 0.01f64.max(f),
            None => 0.5,
        },
    };
    value as f32
}

/// One Effect's execution row.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectRow {
    pub thing: Handle,
    /// `pos` (`float32`).
    pub pos: [f32; 3],
    pub lifetime: f32,
    pub phase: f32,
    pub family: u8,
    /// `spawn_time`: when the playing explosion started (the session clock).
    pub spawn_time: f64,
    pub active: bool,
}

/// `EffectStore` for one session.
#[derive(Debug, Default)]
pub struct EffectStore {
    pub rows: Vec<EffectRow>,
    /// `_returns`: `(thing, type to return to, when)`, in insertion order (a
    /// re-triggered Effect keeps its place, as a dict key does).
    returns: Vec<(Handle, String, f64)>,
    pub generation: u64,
    /// The world epoch [`EffectStore::project`] last reconciled at.
    projected: Option<u64>,
    /// Each Effect's row.
    of: FastMap<Handle, u32>,
    /// None of `returns` is over before this.
    returns_due: f64,
    /// Scratch.
    told: Vec<Handle>,
}

impl EffectStore {
    /// `index_of(thing)`.
    pub fn index_of(&self, h: Handle) -> Option<usize> {
        self.of.get(&h).map(|&i| i as usize)
    }

    /// The row of an Effect, for the renderer.
    pub fn row(&self, h: Handle) -> Option<&EffectRow> {
        self.index_of(h).map(|i| &self.rows[i])
    }

    fn pos_of(world: &World, h: Handle) -> [f32; 3] {
        world.things.row(h).map_or([0.0; 3], |r| {
            let p = world.things.pos[r];
            [p.x as f32, p.y as f32, p.z as f32]
        })
    }

    /// `_append(thing)`: a fresh row (one draw for its phase).
    fn append(&mut self, world: &World, h: Handle, rng: &mut PyRandom) -> usize {
        let props = world.things.row(h).map(|r| &world.things.props[r]);
        let empty = Map::new();
        let props = props.unwrap_or(&empty);
        let family = effect_family(&authored_type(props));
        self.of.insert(h, self.rows.len() as u32);
        self.rows.push(EffectRow {
            thing: h,
            pos: Self::pos_of(world, h),
            lifetime: lifetime_of(props),
            phase: rng.random() as f32,
            family,
            spawn_time: 0.0,
            active: family != FAMILY_EXPLOSION,
        });
        self.generation += 1;
        self.rows.len() - 1
    }

    /// `begin_session(things)`: every Effect's row afresh, in thing order.
    pub fn begin_session(&mut self, world: &World, rng: &mut PyRandom) {
        self.returns.clear();
        self.rows.clear();
        self.of.clear();
        let t = &world.things;
        for r in 0..t.len() {
            if &*t.kind[r] == EFFECT_KIND {
                self.append(world, t.handle(r), rng);
            }
        }
        self.generation += 1;
    }

    /// `sync_authored(thing)`: the row (appended when new) re-reads the
    /// authored position, lifetime and family.
    pub fn sync_authored(&mut self, world: &World, h: Handle, rng: &mut PyRandom) -> usize {
        let Some(i) = self.index_of(h) else {
            return self.append(world, h, rng);
        };
        let pos = Self::pos_of(world, h);
        if let Some(r) = world.things.row(h) {
            let props = &world.things.props[r];
            let row = &mut self.rows[i];
            row.pos = pos;
            row.lifetime = lifetime_of(props);
            row.family = effect_family(&authored_type(props));
        }
        self.generation += 1;
        i
    }

    /// `set_type(thing, value)`: a SetType runtime reset.
    pub fn set_type(&mut self, world: &World, h: Handle, value: &str, rng: &mut PyRandom) -> usize {
        let i = self.sync_authored(world, h, rng);
        let family = effect_family(value);
        let row = &mut self.rows[i];
        row.family = family;
        row.phase = rng.random() as f32;
        row.spawn_time = 0.0;
        row.active = family != FAMILY_EXPLOSION;
        self.generation += 1;
        i
    }

    /// `trigger_explosion(thing, now, return_to)`.
    pub fn trigger_explosion(
        &mut self,
        world: &World,
        h: Handle,
        now: f64,
        return_to: Option<&str>,
        rng: &mut PyRandom,
    ) -> usize {
        let i = self.sync_authored(world, h, rng);
        let row = &mut self.rows[i];
        row.family = FAMILY_EXPLOSION;
        row.phase = 0.0;
        row.spawn_time = now;
        row.active = true;
        let end = now + row.lifetime as f64;
        self.generation += 1;
        match return_to.filter(|s| !s.is_empty()) {
            Some(t) => {
                self.returns_due = match self.returns.is_empty() {
                    true => end,
                    false => self.returns_due.min(end),
                };
                let t = t.trim().to_uppercase();
                match self.returns.iter_mut().find(|e| e.0 == h) {
                    Some(e) => {
                        e.1 = t;
                        e.2 = end;
                    }
                    None => self.returns.push((h, t, end)),
                }
            }
            None => self.returns.retain(|e| e.0 != h),
        }
        i
    }

    /// `returning(thing)`: the type a playing explosion returns to.
    pub fn returning(&self, h: Handle) -> Option<&str> {
        self.returns.iter().find(|e| e.0 == h).map(|e| e.1.as_str())
    }

    /// The type an Effect's playing explosion returns to and when it ends.
    pub fn return_of(&self, h: Handle) -> Option<(&str, f64)> {
        self.returns
            .iter()
            .find(|e| e.0 == h)
            .map(|e| (e.1.as_str(), e.2))
    }

    /// Explosions still due to hand back.
    pub fn has_returns(&self) -> bool {
        !self.returns.is_empty()
    }

    /// `finish_explosions(now)`: every explosion that has played goes back
    /// to its type; `(thing, type)` for each, in insertion order.
    pub fn finish_explosions(
        &mut self,
        world: &World,
        now: f64,
        rng: &mut PyRandom,
    ) -> Vec<(Handle, String)> {
        if self.returns.is_empty() || now < self.returns_due {
            return Vec::new();
        }
        let mut finished = Vec::new();
        let mut kept = Vec::with_capacity(self.returns.len());
        for (h, t, end) in std::mem::take(&mut self.returns) {
            if end <= now {
                finished.push((h, t));
            } else {
                kept.push((h, t, end));
            }
        }
        self.returns_due = kept.iter().map(|k| k.2).fold(f64::INFINITY, f64::min);
        self.returns = kept;
        let mut out = Vec::new();
        for (h, t) in finished {
            if world.things.row(h).is_none() || self.index_of(h).is_none() {
                continue; // deleted while it played
            }
            self.set_type(world, h, &t, rng);
            out.push((h, t));
        }
        out
    }

    /// `cancel_returns()`: Play stopping.
    pub fn cancel_returns(&mut self, world: &World, rng: &mut PyRandom) -> Vec<(Handle, String)> {
        let mut out = Vec::new();
        for (h, t, _) in std::mem::take(&mut self.returns) {
            if world.things.row(h).is_some() && self.index_of(h).is_some() {
                self.set_type(world, h, &t, rng);
                out.push((h, t));
            }
        }
        out
    }

    /// The frame's projection (the entity table's reconcile): rows of
    /// Effects gone from the world are dropped, an Effect with no row yet
    /// gets one (one draw each, in thing order), and every row re-reads its
    /// authored position and lifetime (`refresh_authored`).
    ///
    /// Only the Effects that came, went or were written since are looked at
    /// (`crate::watch`); all of them the first time.
    pub fn project(&mut self, world: &mut World, watch: &mut Watch, rng: &mut PyRandom) {
        // Only when things came or went (the reconcile runs on a changed
        // row set); a fire that moves updates its row where it is moved.
        if self.projected == Some(world.epoch) {
            return;
        }
        watch.sync(world);
        let world = &*world;
        let mut told = std::mem::take(&mut self.told);
        let known = watch.take(EFFECT, &mut told);
        if self.projected.replace(world.epoch).is_some() && known {
            watch.looked += told.len() as u64;
            self.project_told(world, &mut told, rng);
            self.told = told;
            if cfg!(debug_assertions) {
                self.check(world);
            }
            return;
        }
        self.told = told;
        let before = self.rows.len();
        self.rows.retain(|r| world.things.row(r.thing).is_some());
        if self.rows.len() != before {
            self.generation += 1;
        }
        self.of = self
            .rows
            .iter()
            .zip(0..)
            .map(|(r, i)| (r.thing, i))
            .collect();
        let t = &world.things;
        for r in 0..t.len() {
            if &*t.kind[r] != EFFECT_KIND {
                continue;
            }
            let h = t.handle(r);
            match self.index_of(h) {
                None => {
                    self.append(world, h, rng);
                }
                Some(i) => {
                    let pos = [t.pos[r].x as f32, t.pos[r].y as f32, t.pos[r].z as f32];
                    let lifetime = lifetime_of(&t.props[r]);
                    let row = &mut self.rows[i];
                    if row.pos != pos || row.lifetime != lifetime {
                        row.pos = pos;
                        row.lifetime = lifetime;
                        self.generation += 1;
                    }
                }
            }
        }
    }

    /// [`EffectStore::project`] for the things `told` alone.
    fn project_told(&mut self, world: &World, told: &mut Vec<Handle>, rng: &mut PyRandom) {
        let t = &world.things;
        let before = self.rows.len();
        told.retain(|&h| {
            let here = t.row(h).is_some();
            if let Some(i) = (!here).then(|| self.of.remove(&h)).flatten() {
                self.rows.swap_remove(i as usize);
                if let Some(moved) = self.rows.get(i as usize) {
                    self.of.insert(moved.thing, i);
                }
            }
            here
        });
        self.generation += u64::from(self.rows.len() != before);
        told.sort_unstable_by_key(|&h| t.row(h));
        for &h in &*told {
            let Some(r) = t.row(h).filter(|&r| &*t.kind[r] == EFFECT_KIND) else {
                continue;
            };
            let Some(i) = self.index_of(h) else {
                self.append(world, h, rng);
                continue;
            };
            let (pos, lifetime) = (Self::pos_of(world, h), lifetime_of(&t.props[r]));
            let row = &mut self.rows[i];
            if row.pos != pos || row.lifetime != lifetime {
                (row.pos, row.lifetime) = (pos, lifetime);
                self.generation += 1;
            }
        }
    }

    /// The rows against the World's Effects, all of them.
    fn check(&self, world: &World) {
        let t = &world.things;
        let mut n = 0;
        for r in (0..t.len()).filter(|&r| &*t.kind[r] == EFFECT_KIND) {
            let h = t.handle(r);
            let row = self.row(h).expect("an Effect came and has no row");
            assert!(row.pos == Self::pos_of(world, h) && row.lifetime == lifetime_of(&t.props[r]));
            n += 1;
        }
        assert_eq!((n, n), (self.rows.len(), self.of.len()));
    }

    /// A moved Effect's row (`set_position`: no new generation).
    pub fn set_position(&mut self, h: Handle, pos: [f64; 3]) {
        if let Some(i) = self.index_of(h) {
            self.rows[i].pos = [pos[0] as f32, pos[1] as f32, pos[2] as f32];
        }
    }

    pub fn clear(&mut self) {
        self.projected = None;
        self.rows.clear();
        self.of.clear();
        self.returns.clear();
        self.generation += 1;
    }
}
