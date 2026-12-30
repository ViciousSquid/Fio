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
//! `awake`, `dead`, `is_shooting`, `alert_icon`, ...). While it runs the World
//! notes what each write replaced (`ThingStore::note`), and after each step
//! [`Monsters`] puts the notes in the session's write log, so Stop restores the
//! authored world. A monster that did nothing costs nothing.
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
    monster_handles, MonsterHost, NoiseEvent, NoiseLog, PlayerView, ProjectileSpawn,
};
use fio_ai::projectile::{owner_key, ProjectileStore};
use fio_ai::rng::PyRandom;
use fio_ai::{Cx, MonsterAi};
use fio_json::{Map, Value};
use fio_physics::SpatialGrid;
use fio_world::{Handle, Kind, ObjectRef, World};

use std::path::Path;

use fio_ai::host::{DoorView, WeaponShot};
use fio_ai::supplies::{Stock, Want};
use fio_geometry::GeoCache;

use crate::cutscene::CutsceneRuntime;
use crate::explosions::{Blame, Explosions};
use crate::gameplay::Gameplay;
use crate::index::EntityIndex;
use crate::io_host::Parts;
use crate::players::{PlayerSlot, Players};
use fio_world::store::Note;

use crate::writes::WriteLog;

mod walk;

/// `random.seed(1234)`: how the trace harness (`tools/trace_play.py`) seeds
/// Python's `random` before Play. A game seeds [`Monsters::rng`] itself.
pub const TRACE_SEED: i128 = fio_dice::DEFAULT_SEED as i128;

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
    /// Who has been hurt this tick, for the blood
    /// ([`crate::combat::Gunfire::bleed_hurt`]).
    pub hurt: Vec<crate::combat::Hurt>,
    /// Where the last shots went off, the players' and the monsters'.
    pub flashes: crate::combat::Flashes,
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
            hurt: Vec::new(),
            flashes: Default::default(),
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

/// The one attended, and all of them when there are several. `goes_on`: once
/// all of them are dead they are left alone, not waited for.
fn views_of(players: &Players, goes_on: bool) -> (PlayerView, Vec<PlayerView>) {
    let left = goes_on && players.all_dead();
    let view = |p: &PlayerSlot| {
        let view = view_of(p);
        PlayerView {
            dead: view.dead && !left,
            notarget: view.notarget || left,
            ..view
        }
    };
    let all = match players.len() {
        1 => Vec::new(),
        _ => players.iter().map(view).collect(),
    };
    (view(players), all)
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
    fn about_to_change(&mut self, monster: Handle, now: (i64, i64)) {
        self.log.about_to_change(monster, now);
    }
    fn began_with(&self, monster: Handle, now: (i64, i64)) -> (i64, i64) {
        self.log.began(monster, now)
    }
    fn light_at(&self, world: &World, grid: &SpatialGrid, at: [f64; 3]) -> f64 {
        self.gameplay.state.how_light.at(world, grid, at)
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
    fn weapon_shot(&self, stock: &Stock, distance: f64) -> Option<WeaponShot> {
        crate::monster_arms::choose(stock, &self.players.arms.items, distance)
    }
    fn launcher(&self, stock: &Stock) -> Option<WeaponShot> {
        crate::monster_arms::launcher(stock, &self.players.arms.items)
    }
    fn flash(&mut self, at: [f64; 3]) {
        self.combat.flashes.note(at);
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
    fn press(&mut self, world: &mut World, monster: Handle, press: &fio_nav::movers::Press) {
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
        self.gameplay.pressed_by(parts, monster, press);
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
        let had = self.players[place].vitals.health;
        crate::hits::hurt_player(
            world,
            self.players,
            place,
            damage,
            blow,
            state,
            &mut self.combat.rng,
        );
        let left = self.players[place].vitals.health;
        let by = match blow.kind {
            "melee" => Some(None),
            "bullet" => Some(Some(blow.weapon)),
            _ => None,
        };
        if let (Some(from), Some(by), true) = (blow.from, by, left < had) {
            self.combat.hurt.push(crate::combat::Hurt {
                by,
                at: self.players[place].pos(),
                from,
                monster: None,
                dead: left <= 0.0,
            });
        }
    }
    fn bleeds(&mut self, world: &World, victim: Handle, from: [f64; 3], arm: Option<&'static str>) {
        let Some(row) = world.things.row(victim) else {
            return;
        };
        let dead = world.things.props[row].get("dead");
        self.combat.hurt.push(crate::combat::Hurt {
            by: arm,
            at: world.things.pos[row].to_array(),
            from,
            monster: Some(victim),
            dead: dead.is_some_and(Value::truthy),
        });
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
    fn noise_stamp(&self, max_age: f64) -> u64 {
        let events = self.combat.noise.events.iter();
        fio_ai::host::stamp_of(events.filter(|e| (self.now - e.time) < max_age))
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
        world.things.is_a(h, Kind::PathNode).then_some(h)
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
    /// They do as ever while every player is dead: a game's code runs, whose
    /// match goes on. (Else nobody moves until somebody is back.)
    pub goes_on: bool,
    /// Room for the notes of a step.
    notes: Vec<Note>,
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
            const RUNTIME: [&str; 4] = ["is_shooting", "alert_icon", "_vel_y", "dead"];
            let before = &world.things.props[r];
            let triggered = before.get("triggered").is_some_and(Value::truthy);
            let wake_sight = before.get("wake_on_sight").map_or(true, Value::truthy);
            let awake = Value::Bool(!(triggered || wake_sight));
            // One that is as it is to be already, as after a Stop: nothing.
            if before.get("awake") == Some(&awake)
                && !RUNTIME.iter().any(|key| before.contains_key(key))
            {
                continue;
            }
            let before = before.clone();
            for key in RUNTIME {
                if before.contains_key(key) {
                    world.remove_thing_property(h, key);
                }
            }
            world.set_thing_property(h, "awake", awake);
            log.record_direct(world, ObjectRef::Thing(h), &before, false);
        }
        let mut m = Monsters {
            ai: MonsterAi::new(),
            combat: Combat::new(),
            portal_transits: Vec::new(),
            goes_on: false,
            notes: Vec::new(),
            walked: Default::default(),
        };
        m.refresh(world);
        m
    }

    /// `world_runtime.monster_things`: every monster, in thing order.
    pub fn handles(&self) -> &[Handle] {
        self.ai.monsters()
    }

    /// The session is over: the World's journal waits for it no longer.
    pub(crate) fn detach(&mut self, world: &mut World) {
        self.ai.roll.detach(world);
    }

    /// A saved game was put back over the monsters, already logged: take
    /// them as they are now.
    pub(crate) fn resync(&mut self, world: &mut World) {
        self.ai.stir_all();
        self.refresh(world);
    }

    /// What the monsters that died since the last call leave behind: each
    /// one's place, and the pickups' properties. It is taken off them.
    pub(crate) fn left_behind(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
    ) -> Vec<([f64; 3], Map)> {
        use fio_ai::inventory;
        let mut left = Vec::new();
        for h in self.ai.newly_dead_droppers(world) {
            let Some(row) = world
                .things
                .row(h)
                .filter(|&r| inventory::on(&world.things.props[r]))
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

    /// Whether nothing will write `h`'s record while it is parked: the AI has
    /// tidied it up since, and no alert runs down (and changes its icon).
    pub(crate) fn settled(&self, world: &World, h: Handle) -> bool {
        let calm = self.ai.states.get(&h).is_none_or(|s| {
            !(s.investigation.is_some() || s.alert_on() || s.seen_icon_on() || s.in_sight)
        });
        calm && self.ai.at_rest(world, h)
    }

    /// Take in what happened to the monsters since they were last asked for,
    /// and the list again when one came or went.
    pub(crate) fn refresh(&mut self, world: &mut World) {
        self.ai.refresh(world);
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
        if self.handles().is_empty() {
            // `MonsterAI.update` runs with no monsters too: its death check
            // (after all monsters processed) still notices a player killed
            // by anything else -- a trigger, a crushing body.
            for p in players.iter_mut().filter(|p| p.vitals.health <= 0.0) {
                p.vitals.dead = true;
            }
            return;
        }
        self.note_writes(world);
        let (view, everyone) = views_of(players, self.goes_on);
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
        self.ai.update(&mut cx, delta);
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
        self.note_writes(world);
        let (view, everyone) = views_of(players, self.goes_on);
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

    /// Put what the AI wrote since `ThingStore::note` in the log.
    fn log_writes(&mut self, world: &mut World, log: &mut WriteLog) {
        fio_prof::scope!("ai writes logged");
        let notes = world.things.noted();
        log.record_notes(world, &notes, |h| self.ai.roll.row(h).is_some());
        log.changes_logged();
        self.notes = notes;
    }

    /// The World notes what is written from here to [`Monsters::log_writes`].
    fn note_writes(&mut self, world: &mut World) {
        world.things.note(std::mem::take(&mut self.notes));
    }
}
