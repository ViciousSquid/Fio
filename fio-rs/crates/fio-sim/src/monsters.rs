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

use fio_ai::blow::{Blow, By};
use fio_ai::constants::DEFAULT_GRAVITY;
use fio_ai::host::{
    monster_handles, MonsterHost, NoiseEvent, NoiseLog, PlayerView, ProjectileSpawn, MONSTER_KIND,
    PATH_NODE_KIND,
};
use fio_ai::projectile::{owner_key, ProjectileStore};
use fio_ai::rng::PyRandom;
use fio_ai::{Cx, MonsterAi};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_physics::SpatialGrid;
use fio_world::{Handle, ObjectRef, World};

use std::path::Path;

use fio_ai::host::{DoorView, WeaponShot};
use fio_ai::supplies::Want;
use fio_geometry::GeoCache;

use crate::cutscene::CutsceneRuntime;
use crate::explosions::{Blame, Explosions};
use crate::gameplay::Gameplay;
use crate::index::EntityIndex;
use crate::io_host::Parts;
use crate::players::{PlayerSlot, Players};
use crate::writes::{diff_records, WriteLog};

mod walk;

/// `random.seed(1234)`: how the trace harness (`tools/trace_play.py`) seeds
/// Python's `random` before Play. A game seeds [`Monsters::rng`] itself.
pub const TRACE_SEED: i128 = 1234;

/// What monsters and players fight with that is no one player's (each
/// player's health is in its slot: `crate::players::Vitals`).
#[derive(Debug)]
pub struct Combat {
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
    /// `LogicCombat.projectile_damage_owner`: the monster whose projectile
    /// is being applied now.
    pub projectile_owner: Option<Handle>,
    /// The rockets monsters fired since the last projectile pass, by row
    /// (`Gunfire` keeps them from there).
    pub armed: Vec<(usize, crate::combat::Armed)>,
}

impl Combat {
    fn new() -> Self {
        Combat {
            rng: PyRandom::new(TRACE_SEED),
            noise: NoiseLog::default(),
            projectiles: ProjectileStore::default(),
            projectile_sprites: Vec::new(),
            projectile_owner: None,
            armed: Vec::new(),
        }
    }
}

/// A player as the AI sees them.
fn view_of(p: &PlayerSlot) -> PlayerView {
    PlayerView {
        id: p.id,
        pos: p.body.pos,
        camera_height: p.body.camera_height,
        notarget: p.vitals.notarget,
        dead: p.vitals.dead,
        up: p.body.gravity_frame.as_ref().map(|f| f.up),
    }
}

/// All of them, when there are several.
fn views_of(players: &Players) -> Vec<PlayerView> {
    match players.len() {
        1 => Vec::new(),
        _ => players.iter().map(view_of).collect(),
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
    players: &'a mut Players,
    solver: &'a GeoCache,
    cutscene: &'a mut CutsceneRuntime,
    root: &'a Path,
    grid: &'a SpatialGrid,
    /// `lt.explosion_runtime` (`None` where explosions call the AI).
    barrels: Option<&'a mut Explosions>,
    portal_transits: &'a mut Vec<(Handle, Handle, Handle)>,
    /// The session's pickups, in the AI's own step.
    pickups: Option<&'a mut crate::pickups::Pickups>,
}

impl MonsterHost for Host<'_> {
    fn began_with(&self, world: &World, monster: Handle) -> (i64, i64) {
        self.log.began_with(world, monster)
    }
    fn find_supply(
        &mut self,
        world: &World,
        at: [f32; 3],
        range: f64,
        want: Want<'_>,
        not: Option<Handle>,
        clear: &dyn Fn([f64; 3]) -> bool,
    ) -> Option<Handle> {
        let at = at.map(f64::from);
        self.pickups
            .as_mut()?
            .find_supply(world, self.players, at, range, want, not, clear)
    }
    fn supply_at(&self, world: &World, pickup: Handle, want: Want<'_>) -> Option<[f64; 3]> {
        crate::pickups::supply_at(world, self.players, pickup, want)
    }
    fn weapon_shot(&self, world: &World, monster: Handle, distance: f64) -> Option<WeaponShot> {
        let row = world.things.row(monster)?;
        crate::monster_arms::choose(&world.things.props[row], &self.players.arms.items, distance)
    }
    fn monster_through_portal(&mut self, monster: Handle, from: Handle, to: Handle) {
        self.portal_transits.push((monster, from, to));
    }
    fn fire_output(&mut self, world: &mut World, source: Handle, output: &str) {
        // Synchronous, as `io_manager.fire_output` is inside the AI's pass.
        let parts = Parts {
            world,
            index: &mut *self.index,
            writes: &mut *self.log,
            players: &mut *self.players,
            solver: self.solver,
            cutscene: &mut *self.cutscene,
            root: self.root,
            grid: self.grid,
        };
        self.gameplay.fire_thing_output(parts, source, output);
    }
    fn fire_output_by(&mut self, world: &mut World, source: Handle, output: &str, by: By) {
        let who = crate::hits::name(world, self.players, by);
        let parts = Parts {
            world,
            index: &mut *self.index,
            writes: &mut *self.log,
            players: &mut *self.players,
            solver: self.solver,
            cutscene: &mut *self.cutscene,
            root: self.root,
            grid: self.grid,
        };
        let who = Some(who.as_str()).filter(|w| !w.is_empty());
        self.gameplay
            .fire_thing_output_value(parts, source, output, who);
    }
    fn before_hit(
        &mut self,
        world: &World,
        thing: Handle,
        health: Option<f64>,
        damage: f64,
        blow: &Blow,
    ) -> Option<f64> {
        let own = || {
            let p = fio_ai::host::props_of(world, thing);
            p.and_then(|p| p.get("health"))
                .and_then(Value::as_f64)
                .unwrap_or(100.0)
        };
        let health = || health.unwrap_or_else(own);
        self.gameplay
            .state
            .hits
            .ask_thing(world, self.players, thing, health, damage, blow)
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
            key_name: match rec.get("door_key_name") {
                Some(v) if flag("door_needs_key") => fio_geometry::py::py_str(v),
                _ => String::new(),
            },
        })
    }
    fn mover(&self, world: &World, brush: Handle) -> Option<fio_ai::host::MoverView> {
        let view = self.gameplay.state.movers.mover_view(brush)?;
        let b = &world.brushes;
        let off = b
            .row(brush)
            .is_none_or(|r| b.hidden(r) || b.records[r].get("disabled").is_some_and(Value::truthy));
        Some(fio_ai::host::MoverView {
            running: view.running && !off,
            ..view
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
        weapon: &'static str,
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
        let blow = Blow::new("bullet", shooter.into()).with(weapon).from(start);
        let blame = Some(Blame::Monster(shooter));
        let (now, damage) = (self.now, damage as f64);
        let (hits, players) = (&mut self.gameplay.state.hits, &*self.players);
        barrels.hit_prop(world, barrel, damage, 0.0, now, blame, |left| {
            hits.ask_thing(world, players, barrel, || left, damage, &blow)
        });
        barrels.predraw(&mut self.combat.rng);
        true
    }
    fn damage_player(&mut self, world: &mut World, damage: f64, blow: &Blow) {
        let place = self.players.acting();
        let state = &mut self.gameplay.state;
        crate::hits::hurt_player(
            world,
            self.players,
            place,
            damage,
            blow,
            state,
            &mut self.combat.rng,
        );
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
        let row = self.combat.projectiles.add(
            spawn.pos,
            spawn.vel,
            owner_key(spawn.owner),
            spawn.damage as f64,
            spawn.lifetime,
        );
        self.combat.projectiles.weapon[row] = spawn.weapon;
        if let Some(f) = spawn.flight {
            self.combat.armed.push((
                row,
                crate::combat::Armed {
                    blast: f.blast,
                    light: f.light,
                },
            ));
        }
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
            .filter(|&i| fio_ai::projectile::owner_player(p.owner_id[i]).is_some())
            .map(|i| fio_ai::host::InFlight {
                pos: p.pos[i],
                vel: p.vel[i],
                distance: p.distance[i],
            })
            .collect()
    }
    fn act_as_player(&mut self, id: u32) {
        self.players.act_as_id(id);
    }
    fn player_health(&self) -> f64 {
        self.players.vitals.health
    }
    fn player_died(&mut self, _world: &mut World) {
        self.players.vitals.dead = true;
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
    /// `World::thing_epoch` when the list was last read.
    thing_epoch: u64,
    /// Each monster's record and position as the write log last saw them.
    shadow: Vec<Map>,
    /// The record's revision when it was last compared with its shadow
    /// (`None`: compare it whatever it is). Every write moves it, so a
    /// monster nothing has written is not read again.
    shadow_rev: Vec<Option<u32>>,
    /// Where in `handles` each monster is.
    places: fio_world::fasthash::FastMap<Handle, u32>,
    shadow_pos: Vec<DVec3>,
    /// The monsters that take pickups (`None`: not looked through yet).
    takers: Option<Vec<Handle>>,
    /// Those that drop what they carry, and have not died yet.
    droppers: Option<Vec<Handle>>,
    /// Those a game's code has walked this tick.
    walked: walk::Walked,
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
            thing_epoch: 0,
            shadow: Vec::new(),
            shadow_rev: Vec::new(),
            places: Default::default(),
            shadow_pos: Vec::new(),
            takers: None,
            droppers: None,
            walked: Default::default(),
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
        if !paged.is_empty() {
            (self.takers, self.droppers) = (None, None);
        }
        for (h, rec) in paged {
            if let Some(i) = self.place(h) {
                (self.shadow[i], self.shadow_rev[i]) = (rec, None);
            }
        }
    }

    /// The monsters that take pickups, in thing order, and those reaching
    /// for one now (with it).
    pub(crate) fn takers(&mut self, world: &World) -> (&[Handle], &mut Vec<(Handle, Handle)>) {
        let takes = |h: &Handle| {
            let p = fio_ai::host::props_of(world, *h);
            let kinds = ["takes_health", "takes_ammo", "takes_keys", "uses_weapons"];
            p.is_some_and(|p| kinds.iter().any(|k| fio_ai::props::truthy(p, k)))
        };
        let all = &self.handles;
        let takers = self
            .takers
            .get_or_insert_with(|| all.iter().copied().filter(takes).collect());
        (takers, &mut self.ai.reaching)
    }

    /// What the monsters that died since the last call leave behind: each
    /// one's place, and the pickups' properties. It is taken off them.
    pub(crate) fn left_behind(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
    ) -> Vec<([f64; 3], Map)> {
        use fio_ai::{host::props_of, inventory, props::truthy};
        let all = &self.handles;
        let drops = |p: &Map| truthy(p, "drops_items") && inventory::on(p);
        let droppers = self.droppers.get_or_insert_with(|| {
            all.iter()
                .copied()
                .filter(|h| props_of(world, *h).is_some_and(drops))
                .collect()
        });
        let mut left = Vec::new();
        for &h in droppers.iter() {
            let Some(row) = world
                .things
                .row(h)
                .filter(|&r| truthy(&world.things.props[r], "dead"))
            else {
                continue;
            };
            // (One the map has dead already had nothing on it.)
            if log
                .authored_value(world, ObjectRef::Thing(h), "dead")
                .is_some_and(Value::truthy)
            {
                continue;
            }
            let items = crate::monster_arms::droppable(&world.things.props[row]);
            let at = world.things.pos[row].to_array();
            for (i, (name, kit)) in items.iter().enumerate() {
                // Side by side, within the room its body had.
                let turn = i as f64 / items.len() as f64 * std::f64::consts::TAU;
                let out = if items.len() > 1 { 20.0 } else { 0.0 };
                let spot = [
                    at[0] + fio_math::det::cos(turn) * out,
                    at[1],
                    at[2] + fio_math::det::sin(turn) * out,
                ];
                left.push((spot, kit.clone()));
                let (key, now) = inventory::with(&world.things.props[row], name, 0);
                crate::pickups::set_property(world, log, h, key, now);
            }
        }
        left
    }

    /// Whether everything `h`'s record says is in the write log already,
    /// and nothing will write it while it is parked: the AI has tidied it up
    /// since, and no alert runs down (and changes its icon).
    pub(crate) fn settled(&self, world: &World, h: Handle, rec: &Map) -> bool {
        let calm = self.ai.states.get(&h).is_none_or(|s| {
            !(s.investigation.is_some() || s.alert_on() || s.seen_icon_on() || s.in_sight)
        });
        let done = |i: usize| self.ai.at_rest(world, i, h) && self.shadow[i] == *rec;
        calm && self.place(h).is_some_and(done)
    }

    fn place(&self, h: Handle) -> Option<usize> {
        self.places.get(&h).map(|&i| i as usize)
    }

    fn reshadow(&mut self, world: &World) {
        fio_prof::scope!("monsters listed");
        self.thing_count = world.things.len();
        self.thing_epoch = world.thing_epoch;
        (self.takers, self.droppers) = (None, None);
        self.places.clear();
        let places = self.handles.iter().enumerate().map(|(i, &h)| (h, i as u32));
        self.places.extend(places);
        self.shadow.clear();
        self.shadow_rev.clear();
        self.shadow_pos.clear();
        for &h in &self.handles {
            let r = world.things.row(h);
            self.shadow_rev.push(r.map(|r| world.things.revision[r]));
            self.shadow
                .push(r.map(|r| world.things.props[r].clone()).unwrap_or_default());
            self.shadow_pos
                .push(r.map_or(DVec3::new(0.0, 0.0, 0.0), |r| world.things.pos[r]));
        }
    }

    /// Whether a thing came or went since the list was read: one of each
    /// in a tick leaves the count as it was.
    fn things_changed(&self, world: &World) -> bool {
        world.things.len() != self.thing_count || world.thing_epoch != self.thing_epoch
    }

    /// Every monster there is, in things' order, as `monster_handles` finds
    /// them: those listed, less any that went since, and with those that came.
    pub(crate) fn listed(&self, world: &World) -> Vec<Handle> {
        let Some(passed) = world.things_since(self.thing_epoch) else {
            return monster_handles(world);
        };
        let mut listed = self.handles.clone();
        let t = &world.things;
        for (h, came) in passed {
            if !came {
                listed.retain(|m| *m != h);
            } else if t.row(h).is_some_and(|r| &*t.kind[r] == MONSTER_KIND) {
                listed.push(h);
            }
        }
        listed
    }

    /// Re-read the monster list when things came or went.
    fn refresh(&mut self, world: &World) {
        let t = &world.things;
        if !self.things_changed(world)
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
        pickups: Option<&mut crate::pickups::Pickups>,
    ) {
        let Parts {
            world,
            index,
            writes: log,
            players,
            solver,
            cutscene,
            root,
            grid: _,
        } = parts;
        self.refresh(world);
        if self.handles.is_empty() {
            // `MonsterAI.update` runs with no monsters too: its death check
            // (after all monsters processed) still notices a player killed
            // by anything else -- a trigger, a crushing body.
            for p in players.iter_mut().filter(|p| p.vitals.health <= 0.0) {
                p.vitals.dead = true;
            }
            return;
        }
        let view = view_of(players);
        let everyone = views_of(players);
        let mut host = Host {
            combat: &mut self.combat,
            index,
            now,
            gameplay,
            log: &mut *log,
            players,
            solver,
            cutscene,
            root,
            grid,
            barrels,
            portal_transits: &mut self.portal_transits,
            pickups,
        };
        let mut cx = Cx {
            world,
            grid,
            host: &mut host,
            player: view,
            players: everyone,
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
            players,
            solver,
            cutscene,
            root,
            grid: _,
        } = parts;
        self.refresh(world);
        let view = view_of(players);
        let everyone = views_of(players);
        let mut host = Host {
            combat: &mut self.combat,
            index,
            now,
            gameplay,
            log: &mut *log,
            players,
            solver,
            cutscene,
            root,
            grid,
            barrels: None,
            portal_transits: &mut self.portal_transits,
            pickups: None,
        };
        let mut cx = Cx {
            world,
            grid,
            host: &mut host,
            player: view,
            players: everyone,
            gravity: DEFAULT_GRAVITY,
        };
        let out = f(&mut self.ai, &mut cx);
        self.log_writes(world, log);
        out
    }

    /// Record what the AI changed since the last step: only a record whose
    /// revision has moved is looked at. Comparing one with its shadow is
    /// read-only and independent, so it runs across cores from
    /// [`LOG_PARALLEL_MIN`] of them; the changes are then logged in monster
    /// order (exactly as one pass would), and the shadows brought up to date.
    fn log_writes(&mut self, world: &mut World, log: &mut WriteLog) {
        fio_prof::scope!("ai writes logged");
        let mut written: Vec<(usize, usize)> = Vec::new();
        for (i, &h) in self.handles.iter().enumerate() {
            let Some(r) = world.things.row(h) else {
                continue;
            };
            let revision = Some(world.things.revision[r]);
            if self.shadow_rev[i] != revision {
                self.shadow_rev[i] = revision;
                written.push((i, r));
            } else {
                debug_assert!(
                    diff_records(&self.shadow[i], &world.things.props[r]).is_none(),
                    "a write that was not committed"
                );
            }
        }
        let (props, shadow) = (&world.things.props, &self.shadow);
        let diffs = fio_par::map(&written, LOG_PARALLEL_MIN, |&(i, r)| {
            diff_records(&shadow[i], &props[r])
        });
        for (&(i, _), changes) in written.iter().zip(&diffs) {
            if let Some(changes) = changes {
                let o = ObjectRef::Thing(self.handles[i]);
                log.record_changes(o, &shadow[i], changes, false);
            }
        }
        let changed: Vec<bool> = diffs.iter().map(Option::is_some).collect();
        for (&(i, r), _) in written.iter().zip(changed).filter(|(_, c)| *c) {
            sync_shadow(&mut self.shadow[i], &props[r]);
        }
        for (i, &h) in self.handles.iter().enumerate() {
            let Some(r) = world.things.row(h) else {
                continue;
            };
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

/// Records written by a step from which [`Monsters::log_writes`] compares
/// them on all cores: below it one is done before the others are awake.
const LOG_PARALLEL_MIN: usize = 4096;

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
            Some(i) if moved[i].1 == *a => {
                fresh.push((k.clone(), std::mem::replace(&mut moved[i].1, Value::Null)))
            }
            _ => fresh.push((k.clone(), a.clone())),
        }
    }
    *shadow = Map::from_unique_entries(fresh);
}

#[cfg(test)]
mod tests {
    use super::*;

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
