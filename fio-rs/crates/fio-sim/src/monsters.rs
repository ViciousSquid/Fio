//! Monsters and player damage in a Play session: the glue between
//! [`fio_ai::MonsterAi`] and the session.
//!
//! Python references:
//! * Play start -- `engine/logic_session.py::reset_all_monsters`
//!   (`forget_monsters`, the runtime flags popped, `awake` derived);
//! * the AI step -- `engine/monster_ai.py::MonsterAI.update`, called as
//!   `tests/helpers/session.py::step` calls it (every other tick, with
//!   `2 * TICK_DURATION`);
//! * player damage -- `engine/logic_triggers.py::_apply_player_damage`
//!   (armour first, buddha floor, one `random.choice` per pain cry).
//!
//! The AI writes monsters straight into the `World` (positions, `angle`,
//! `awake`, `dead`, `is_shooting`, `alert_icon`, ...). [`Monsters`] keeps a
//! shadow of each monster's record and position as last logged, and after
//! each AI step records what changed in the session's write log, so Stop
//! restores the authored world. A monster that did nothing costs one record
//! comparison and no allocation.
//!
//! I/O outputs fired by monsters and PathNodes go through the session's
//! I/O manager, synchronously; doors are read from, and asked through, the
//! session's door table (`crate::movers`).
//!
//! The player's shots and the flight of projectiles are `crate::combat`,
//! which reaches the AI's hooks through [`Monsters::with_ai`]. A human
//! monster's shot that meets an explosive barrel damages it
//! (`MonsterAI._shot_hits_barrel`, `crate::explosions`); the fire it may
//! catch is made after the step.

use fio_ai::constants::DEFAULT_GRAVITY;
use fio_ai::host::{
    monster_handles, MonsterHost, NoiseEvent, NoiseLog, PlayerView, ProjectileSpawn, MONSTER_KIND,
    PATH_NODE_KIND,
};
use fio_ai::projectile::{owner_key, ProjectileStore};
use fio_ai::rng::{pain_sound_index, PyRandom};
use fio_ai::{Cx, MonsterAi};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_physics::{Player, SpatialGrid};
use fio_world::{Handle, ObjectRef, World};

use std::path::Path;

use fio_ai::host::DoorView;
use fio_geometry::GeoCache;

use crate::cutscene::CutsceneRuntime;
use crate::explosions::{Blame, Explosions};
use crate::gameplay::Gameplay;
use crate::index::EntityIndex;
use crate::io_host::Parts;
use crate::writes::{diff_records, WriteLog};

/// `random.seed(1234)`: how the trace harness (`tools/trace_play.py`) seeds
/// Python's `random` before Play. A game seeds [`Monsters::rng`] itself.
pub const TRACE_SEED: i128 = 1234;

/// The player's side of combat (`LogicPlayer` health fields) and what the
/// AI's host needs besides the world.
#[derive(Debug)]
pub struct Combat {
    /// `player_health` (100 at Play start).
    pub health: f64,
    pub armor: f64,
    pub god_mode: bool,
    pub buddha_mode: bool,
    /// `player_runtime.notarget` (console `notarget`): monsters ignore the
    /// player.
    pub notarget: bool,
    /// `player_dead`: set when a monster tick ends with no health left.
    pub dead: bool,
    /// Python's module-level `random`.
    pub rng: PyRandom,
    /// `LogicCombat._gunfire_events`.
    pub noise: NoiseLog,
    /// `LogicCombat._monster_projectiles`.
    pub projectiles: ProjectileStore,
    /// `LogicCombat._projectile_sprites`: the Projectile Sprite each
    /// monster's projectiles are drawn with (by owner key, as the store's
    /// `owner_id`), set by its latest shot (`note_projectile_sprite`).
    pub projectile_sprites: Vec<(i64, String)>,
    /// Pain cries queued (index into `PAIN_SOUNDS`), newest last.
    pub last_pain: Option<usize>,
    /// `LogicCombat.projectile_damage_owner`: the monster whose projectile
    /// is being applied now.
    pub projectile_owner: Option<Handle>,
    /// `player_runtime.damage_marks`: where the last hits that hurt the
    /// player came from (at most [`DAMAGE_MARKS_KEPT`]), oldest first, each
    /// with its hit number ([`Combat::hits`] when it landed). The HUD dates
    /// a mark by the frame that first sees its number (Python stamps it
    /// with `perf_counter`) and fades it over `DAMAGE_MARK_TIME`.
    pub damage_marks: std::collections::VecDeque<([f64; 3], u64)>,
    /// Hits with a source that hurt the player, this session.
    pub hits: u64,
}

/// `LogicTriggers.DAMAGE_MARKS_KEPT`.
pub const DAMAGE_MARKS_KEPT: usize = 8;

impl Combat {
    fn new() -> Self {
        Combat {
            health: 100.0,
            armor: 0.0,
            god_mode: false,
            buddha_mode: false,
            notarget: false,
            dead: false,
            rng: PyRandom::new(TRACE_SEED),
            noise: NoiseLog::default(),
            projectiles: ProjectileStore::default(),
            projectile_sprites: Vec::new(),
            last_pain: None,
            projectile_owner: None,
            damage_marks: std::collections::VecDeque::new(),
            hits: 0,
        }
    }

    /// `_apply_player_damage(damage)` with its cry queued, heard from
    /// `at` (the player's position as the blow lands); `source` is
    /// `damage_source` (where the blow came from, for the HUD's marks).
    pub fn hurt_player(&mut self, damage: f64, source: Option<[f64; 3]>, at: [f64; 3], sounds: &mut Vec<crate::sounds::SoundRequest>) {
        if let Some(file) = self.apply_player_damage_from(damage, source) {
            sounds.push(crate::sounds::cry(file, at));
        }
    }

    /// `_apply_player_damage(damage)` with no `damage_source`: the cry it
    /// plays, if any.
    pub fn apply_player_damage(&mut self, damage: f64) -> Option<&'static str> {
        self.apply_player_damage_from(damage, None)
    }

    /// `player_runtime.damage_source = source;
    /// trigger_runtime._apply_player_damage(damage)`: a blow that hurts
    /// leaves a damage mark where it came from. Returns the cry it plays,
    /// if any (the death cry for the blow that kills, else a pain cry drawn).
    pub fn apply_player_damage_from(&mut self, damage: f64, source: Option<[f64; 3]>) -> Option<&'static str> {
        if self.god_mode {
            return None;
        }
        let was_alive = self.health > 0.0;
        let absorbed = self.armor.min(if damage > 0.0 { damage } else { 0.0 });
        self.armor -= absorbed;
        let left = self.health - (damage - absorbed);
        self.health = if left > 0.0 { left } else { 0.0 };
        if self.buddha_mode && self.health < 2.0 {
            self.health = 2.0;
        }
        let became_dead = was_alive && self.health <= 0.0;
        if let (true, Some(at)) = (was_alive && damage > 0.0, source) {
            self.hits += 1;
            self.damage_marks.push_back((at, self.hits));
            while self.damage_marks.len() > DAMAGE_MARKS_KEPT {
                self.damage_marks.pop_front();
            }
        }
        if was_alive && damage > 0.0 && !became_dead {
            // `random.choice(PAIN_SOUNDS)`; the death cry draws nothing.
            let i = pain_sound_index(&mut self.rng);
            self.last_pain = Some(i);
            return Some(crate::sounds::PAIN_SOUNDS[i]);
        }
        (became_dead && damage > 0.0).then_some(crate::sounds::DEATH_SOUND)
    }
}

/// The AI's host for one step.
struct Host<'a> {
    combat: &'a mut Combat,
    index: &'a mut EntityIndex,
    now: f64,
    /// The session's I/O manager and gameplay state (the door table).
    gameplay: &'a mut Gameplay,
    log: &'a mut WriteLog,
    player: &'a mut Player,
    solver: &'a GeoCache,
    cutscene: &'a mut CutsceneRuntime,
    root: &'a Path,
    /// `lt.explosion_runtime` (`None` where explosions call the AI).
    barrels: Option<&'a mut Explosions>,
    portal_transits: &'a mut Vec<(Handle, Handle, Handle)>,
}

impl MonsterHost for Host<'_> {
    fn monster_through_portal(&mut self, monster: Handle, from: Handle, to: Handle) {
        self.portal_transits.push((monster, from, to));
    }
    fn fire_output(&mut self, world: &mut World, source: Handle, output: &str) {
        // Synchronous, as `io_manager.fire_output` is inside the AI's pass.
        let parts = Parts {
            world,
            index: &mut *self.index,
            writes: &mut *self.log,
            player: &mut *self.player,
            solver: self.solver,
            cutscene: &mut *self.cutscene,
            root: self.root,
        };
        self.gameplay.fire_thing_output(parts, source, output);
    }
    fn door(&self, world: &World, door: Handle) -> Option<DoorView> {
        // `monster_doors`: the door table's row and the brush's own flags.
        let table = &self.gameplay.state.movers;
        let d = &table.doors[table.door_row(door)?];
        let index = world.brushes.row(door)?;
        let rec = &world.brushes.records[index];
        let ident = ["id", "name"]
            .iter()
            .find_map(|k| rec.get(k).filter(|v| v.truthy()));
        let key = match ident {
            Some(v) => fio_geometry::py::py_str(v),
            None => format!("door #{index}"),
        };
        let flag = |k: &str| rec.get(k).is_some_and(Value::truthy);
        Some(DoorView {
            index,
            key,
            original: d.original,
            half: d.half,
            code: d.code,
            open_timer: d.open_timer,
            locked: flag("door_locked"),
            needs_key: flag("door_needs_key"),
        })
    }
    fn request_monster_open(&mut self, door: Handle, _index: usize, from: [f64; 3], hold: f64) {
        self.gameplay
            .state
            .movers
            .request_monster_open(door, from, hold);
    }
    /// `_shot_hits_barrel(thing, start, end, damage)`: an explosive barrel
    /// standing in the line of fire takes the shot, and the shooter takes
    /// the blame for its blast. Its fire is made after the AI's step (its
    /// draw of `random` taken now).
    fn shot_hits_barrel(
        &mut self,
        world: &mut World,
        shooter: Handle,
        start: [f64; 3],
        end: [f64; 3],
        damage: i64,
    ) -> bool {
        let Some(barrels) = self.barrels.as_deref_mut() else {
            return false;
        };
        if !barrels.any_standing(world) {
            return false;
        }
        let [sx, sy, sz] = start;
        let (dx, dy, dz) = (end[0] - sx, end[1] - sy, end[2] - sz);
        let reach = (dx * dx + dy * dy + dz * dz).sqrt();
        if reach < 1e-6 {
            return false;
        }
        let direction = [dx / reach, dy / reach, dz / reach];
        let Some((barrel, _)) = barrels.trace(world, self.root, start, direction, reach) else {
            return false;
        };
        barrels.damage_prop(world, barrel, damage as f64, 0.0, self.now, Some(Blame::Monster(shooter)));
        barrels.predraw(&mut self.combat.rng);
        true
    }
    fn damage_player(&mut self, _world: &mut World, damage: f64, source: [f64; 3]) {
        let at = crate::sounds::player_at(self.player);
        self.combat.hurt_player(damage, Some(source), at, &mut self.gameplay.state.sounds);
    }
    fn queue_sound(&mut self, file: &str, volume: f64, monster: Handle) {
        use crate::sounds::{Owner, Play, SoundRequest};
        self.gameplay.state.sounds.push(SoundRequest::Play(
            Play::new(file.to_owned(), volume).owned(Owner::Thing(monster)),
        ));
    }
    fn spawn_projectile(&mut self, spawn: ProjectileSpawn) {
        // `note_projectile_sprite(owner, sprite)`.
        let owner = owner_key(spawn.owner);
        let sprites = &mut self.combat.projectile_sprites;
        match sprites.iter().position(|(o, _)| *o == owner) {
            Some(i) if spawn.sprite.is_empty() => {
                sprites.remove(i);
            }
            Some(i) => sprites[i].1 = spawn.sprite.clone(),
            None if !spawn.sprite.is_empty() => sprites.push((owner, spawn.sprite.clone())),
            None => {}
        }
        self.combat.projectiles.add(
            spawn.pos,
            spawn.vel,
            owner_key(spawn.owner),
            spawn.damage as f64,
            spawn.lifetime,
        );
    }
    fn noise_events(&self, max_age: f64) -> Vec<NoiseEvent> {
        self.combat.noise.recent(max_age, self.now)
    }
    fn has_noise(&self, max_age: f64) -> bool {
        self.combat
            .noise
            .events
            .iter()
            .any(|e| (self.now - e.time) < max_age)
    }
    fn now(&self) -> f64 {
        self.now
    }
    fn projectile_damage_owner(&self) -> Option<Handle> {
        self.combat.projectile_owner
    }
    fn player_projectiles(&self) -> Vec<fio_ai::host::InFlight> {
        let p = &self.combat.projectiles;
        (0..p.len())
            .filter(|&i| p.owner_id[i] == fio_ai::projectile::PLAYER_PROJECTILE_OWNER)
            .map(|i| fio_ai::host::InFlight {
                pos: p.pos[i],
                vel: p.vel[i],
                distance: p.distance[i],
            })
            .collect()
    }
    fn player_health(&self) -> f64 {
        self.combat.health
    }
    fn player_died(&mut self, _world: &mut World) {
        self.combat.dead = true;
    }
    fn find_path_node(&self, world: &World, name: &str) -> Option<Handle> {
        let h = self.index.thing_handle(self.index.find_by_name(name)?)?;
        let r = world.things.row(h)?;
        (&*world.things.kind[r] == PATH_NODE_KIND).then_some(h)
    }
    fn find_entity(&self, _world: &World, name: &str) -> Option<Handle> {
        self.index.thing_handle(self.index.find_by_name(name)?)
    }
    fn gravity_volumes(&self) -> Option<&fio_physics::GravityVolumes> {
        Some(&self.gameplay.state.gravity)
    }
}

/// The session's monsters.
#[derive(Debug)]
pub struct Monsters {
    pub ai: MonsterAi,
    pub combat: Combat,
    /// The monsters the last step took through a portal pair: `(monster,
    /// entrance, exit)`, for `portal_monster_transit`.
    pub portal_transits: Vec<(Handle, Handle, Handle)>,
    /// `world_runtime.monster_things`: every monster, in thing order.
    handles: Vec<Handle>,
    /// The thing count `handles` was read at.
    thing_count: usize,
    /// Each monster's record and position as the write log last saw them.
    shadow: Vec<Map>,
    /// Where in `handles` each monster is.
    places: fio_world::fasthash::FastMap<Handle, u32>,
    shadow_pos: Vec<DVec3>,
}

impl Monsters {
    /// Play start: `reset_all_monsters(clear_dead=True)`.
    pub fn start(world: &mut World, log: &mut WriteLog) -> Self {
        let handles = monster_handles(world);
        for &h in &handles {
            let Some(r) = world.things.row(h) else {
                continue;
            };
            let before = world.things.props[r].clone();
            for key in ["is_shooting", "alert_icon", "_vel_y", "dead"] {
                if before.contains_key(key) {
                    world.remove_thing_property(h, key);
                }
            }
            let triggered = before.get("triggered").is_some_and(Value::truthy);
            let wake_sight = before.get("wake_on_sight").map_or(true, Value::truthy);
            world.set_thing_property(h, "awake", Value::Bool(!(triggered || wake_sight)));
            log.record_direct(world, ObjectRef::Thing(h), &before, false);
        }
        let mut m = Monsters {
            ai: MonsterAi::new(),
            combat: Combat::new(),
            portal_transits: Vec::new(),
            handles,
            thing_count: 0,
            shadow: Vec::new(),
            places: Default::default(),
            shadow_pos: Vec::new(),
        };
        m.reshadow(world);
        m
    }

    /// The monsters, in thing order.
    pub fn handles(&self) -> &[Handle] {
        &self.handles
    }

    /// A saved game was put back over the monsters, already logged: take
    /// them as they are now.
    pub(crate) fn resync(&mut self, world: &World) {
        self.handles = monster_handles(world);
        self.reshadow(world);
    }

    /// The records of `paged` (every one a monster's) were taken away or
    /// brought back (`crate::paging`): what stands in the World for each is
    /// no change of the AI's. Whether `h` may go is asked first
    /// ([`Monsters::settled`]).
    pub(crate) fn paged(&mut self, paged: Vec<(Handle, Map)>) {
        for (h, rec) in paged {
            if let Some(i) = self.place(h) {
                self.shadow[i] = rec;
            }
        }
    }

    /// Whether everything `h`'s record says is in the write log already,
    /// and nothing will write it while it is parked: an alert runs down
    /// (and changes its icon) wherever the monster is.
    pub(crate) fn settled(&self, h: Handle, rec: &Map) -> bool {
        let calm = self.ai.states.get(&h).is_none_or(|s| {
            !(s.investigation.is_some() || s.alert_on() || s.seen_icon_on() || s.in_sight)
        });
        calm && self.place(h).is_some_and(|i| self.shadow[i] == *rec)
    }

    fn place(&self, h: Handle) -> Option<usize> {
        self.places.get(&h).map(|&i| i as usize)
    }

    fn reshadow(&mut self, world: &World) {
        self.thing_count = world.things.len();
        self.places.clear();
        let places = self.handles.iter().enumerate().map(|(i, &h)| (h, i as u32));
        self.places.extend(places);
        self.shadow.clear();
        self.shadow_pos.clear();
        for &h in &self.handles {
            let r = world.things.row(h);
            self.shadow
                .push(r.map(|r| world.things.props[r].clone()).unwrap_or_default());
            self.shadow_pos
                .push(r.map_or(DVec3::new(0.0, 0.0, 0.0), |r| world.things.pos[r]));
        }
    }

    /// Re-read the monster list when things came or went.
    fn refresh(&mut self, world: &World) {
        let t = &world.things;
        if t.len() == self.thing_count
            && self
                .handles
                .iter()
                .all(|&h| t.row(h).is_some_and(|r| &*t.kind[r] == MONSTER_KIND))
        {
            return;
        }
        self.handles = monster_handles(world);
        self.reshadow(world);
    }

    /// One `MonsterAI.update(delta)` and its writes into the log. `now` is
    /// the session clock (`time.perf_counter()` in seconds).
    pub fn step(
        &mut self,
        parts: Parts<'_>,
        gameplay: &mut Gameplay,
        grid: &SpatialGrid,
        delta: f64,
        now: f64,
        barrels: Option<&mut Explosions>,
    ) {
        let Parts {
            world,
            index,
            writes: log,
            player,
            solver,
            cutscene,
            root,
        } = parts;
        self.refresh(world);
        if self.handles.is_empty() {
            // `MonsterAI.update` runs with no monsters too: its death check
            // (after all monsters processed) still notices a player killed
            // by anything else -- a trigger, a crushing body.
            if self.combat.health <= 0.0 && !self.combat.dead {
                self.combat.dead = true;
            }
            return;
        }
        let view = PlayerView {
            pos: player.pos,
            camera_height: player.camera_height,
            notarget: self.combat.notarget,
            dead: self.combat.dead,
            up: player.gravity_frame.as_ref().map(|f| f.up),
        };
        let mut host = Host {
            combat: &mut self.combat,
            index,
            now,
            gameplay,
            log: &mut *log,
            player,
            solver,
            cutscene,
            root,
            barrels,
            portal_transits: &mut self.portal_transits,
        };
        let mut cx = Cx {
            world,
            grid,
            host: &mut host,
            player: view,
            gravity: DEFAULT_GRAVITY,
        };
        self.ai.update(&mut cx, delta, &self.handles);
        self.log_writes(world, log);
    }

    /// Run `f` with the AI and the context one step would give it (the
    /// player's shots call the AI's hooks between steps), then log what it
    /// wrote.
    pub fn with_ai<R>(
        &mut self,
        parts: Parts<'_>,
        gameplay: &mut Gameplay,
        grid: &SpatialGrid,
        now: f64,
        f: impl FnOnce(&mut MonsterAi, &mut Cx<'_>) -> R,
    ) -> R {
        let Parts {
            world,
            index,
            writes: log,
            player,
            solver,
            cutscene,
            root,
        } = parts;
        self.refresh(world);
        let view = PlayerView {
            pos: player.pos,
            camera_height: player.camera_height,
            notarget: self.combat.notarget,
            dead: self.combat.dead,
            up: player.gravity_frame.as_ref().map(|f| f.up),
        };
        let mut host = Host {
            combat: &mut self.combat,
            index,
            now,
            gameplay,
            log: &mut *log,
            player,
            solver,
            cutscene,
            root,
            barrels: None,
            portal_transits: &mut self.portal_transits,
        };
        let mut cx = Cx {
            world,
            grid,
            host: &mut host,
            player: view,
            gravity: DEFAULT_GRAVITY,
        };
        let out = f(&mut self.ai, &mut cx);
        self.log_writes(world, log);
        out
    }

    /// Record what the AI changed since the last step. Comparing each
    /// monster's record with its shadow is read-only and independent, so it
    /// runs across cores from [`LOG_PARALLEL_MIN`] monsters; the changes are
    /// then logged in monster order (exactly as one pass would), and the
    /// shadows brought up to date, again in parallel.
    fn log_writes(&mut self, world: &mut World, log: &mut WriteLog) {
        let rows: Vec<Option<usize>> = self.handles.iter().map(|&h| world.things.row(h)).collect();
        let changed: Vec<bool> = {
            let (props, shadow) = (&world.things.props, &self.shadow);
            let diffs = fio_par::map_range(rows.len(), LOG_PARALLEL_MIN, |i| {
                rows[i].and_then(|r| diff_records(&shadow[i], &props[r]))
            });
            let mut changed = vec![false; rows.len()];
            for (i, d) in diffs.iter().enumerate() {
                if let Some(changes) = d {
                    log.record_changes(ObjectRef::Thing(self.handles[i]), &shadow[i], changes, false);
                    changed[i] = true;
                }
            }
            changed
        };
        {
            let props = &world.things.props;
            fio_par::for_each_mut(&mut self.shadow, LOG_PARALLEL_MIN, |i, shadow| {
                if changed[i] {
                    if let Some(r) = rows[i] {
                        sync_shadow(shadow, &props[r]);
                    }
                }
            });
        }
        for (i, &h) in self.handles.iter().enumerate() {
            let Some(r) = rows[i] else { continue };
            let at = world.things.pos[r];
            let was = self.shadow_pos[i];
            if at != was {
                // Through the log's own position write, from where it was.
                world.things.pos[r] = was;
                log.set_thing_pos(world, h, at, false);
                self.shadow_pos[i] = at;
            }
        }
    }
}

/// Monsters from which [`Monsters::log_writes`] compares records on all
/// cores.
const LOG_PARALLEL_MIN: usize = 512;

/// Make `shadow` equal `now`: values that did not change move across
/// (no copy), the rest are copied.
fn sync_shadow(shadow: &mut Map, now: &Map) {
    let ne = now.entries();
    if shadow.same_keys(now) {
        for (j, (_, a)) in ne.iter().enumerate() {
            if shadow.entries()[j].1 != *a {
                *shadow.value_at_mut(j) = a.clone();
            }
        }
        return;
    }
    let old = std::mem::take(shadow);
    let mut moved = old.into_entries();
    let mut fresh = Vec::with_capacity(ne.len());
    for (j, (k, a)) in ne.iter().enumerate() {
        match fio_json::find_hinted(&moved, k, j) {
            Some(i) if moved[i].1 == *a => fresh.push((k.clone(), std::mem::replace(&mut moved[i].1, Value::Null))),
            _ => fresh.push((k.clone(), a.clone())),
        }
    }
    *shadow = Map::from_unique_entries(fresh);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_takes_armor_first_and_draws_one_pain_cry() {
        let mut c = Combat::new();
        let mut reference = PyRandom::new(TRACE_SEED);
        c.armor = 15.0;
        c.apply_player_damage(10.0);
        assert_eq!((c.health, c.armor), (100.0, 5.0));
        assert_eq!(c.last_pain, Some(pain_sound_index(&mut reference)));
        c.apply_player_damage(10.0);
        assert_eq!((c.health, c.armor), (95.0, 0.0));
        assert_eq!(c.last_pain, Some(pain_sound_index(&mut reference)));
        c.buddha_mode = true;
        c.apply_player_damage(500.0);
        assert_eq!(c.health, 2.0);
        c.buddha_mode = false;
        let before = c.last_pain;
        c.apply_player_damage(500.0);
        assert_eq!(c.health, 0.0);
        assert_eq!(c.last_pain, before, "the death cry draws nothing");
        c.god_mode = true;
        c.health = 50.0;
        c.apply_player_damage(20.0);
        assert_eq!(c.health, 50.0);
    }

    #[test]
    fn sync_shadow_tracks_sets_moves_and_removes() {
        let mut shadow = Map::new();
        shadow.insert("a", Value::Int(1));
        shadow.insert("gone", Value::Bool(true));
        shadow.insert("is_shooting", Value::Bool(true));
        shadow.insert("name", Value::Str("m".into()));
        let mut now = Map::new();
        now.insert("a", Value::Int(2));
        now.insert("name", Value::Str("m".into()));
        now.insert("new", Value::Float(0.5));
        now.insert("is_shooting", Value::Bool(true));
        sync_shadow(&mut shadow, &now);
        assert_eq!(shadow, now);
        // Same keys, same order: values only.
        now.insert("a", Value::Int(3));
        sync_shadow(&mut shadow, &now);
        assert_eq!(shadow, now);
    }
}
