//! What the monster AI asks of the game around it.
//!
//! The AI reads and writes monsters in the [`fio_world::World`] directly
//! (positions, flags, facing -- Python's "monster objects stay
//! authoritative"), and asks the simulation for everything else through
//! [`MonsterHost`]. Every call is made **synchronously, in the Python's
//! order** (row order within a tick), so a host may either apply each one at
//! once (as Python's `fire_output` / `_apply_player_damage` do on the tick
//! thread) or record it and apply the ordered list later.
//! [`RecordingHost`] does the latter: it keeps a [`MonsterEvent`] list, a
//! player health, a projectile store and a noise log, which is all the
//! crate's own tests and a minimal simulation need.

use crate::supplies::{Stock, Want};
use fio_json::Map;
use fio_math::Vec3;
use fio_world::{Handle, Kind, World};

use crate::blow::{Blow, By};
use crate::projectile::ProjectileStore;
use crate::rng::{pain_sound_index, PyRandom, DEATH_SOUND, PAIN_SOUNDS};

/// The player as the AI sees it this tick (`player_runtime`).
#[derive(Clone, Copy, Debug)]
pub struct PlayerView {
    /// Who it is, among several; never 0 there.
    pub id: u32,
    /// `player.pos`: a PyGLM vector, so `f32`.
    pub pos: Vec3,
    /// `player.camera_height` (a Python float).
    pub camera_height: f64,
    /// The `notarget` cheat: monsters patrol and investigate, never target.
    pub notarget: bool,
    /// `player_dead`: the AI does not run at all. (Where a game's code runs, a
    /// dead player is given as `notarget` instead.)
    pub dead: bool,
    /// `player.gravity_frame.up` (`None`: no frame, +y), as a gravity row's
    /// eye line and reach read it (`engine.monster_gravity`).
    pub up: Option<[f64; 3]>,
}

impl PlayerView {
    pub fn at(pos: [f64; 3]) -> Self {
        PlayerView {
            id: 0,
            pos: Vec3::new(pos[0] as f32, pos[1] as f32, pos[2] as f32),
            camera_height: 64.0,
            notarget: false,
            dead: false,
            up: None,
        }
    }
    pub fn pos64(&self) -> [f64; 3] {
        [self.pos.x as f64, self.pos.y as f64, self.pos.z as f64]
    }
}

/// One player noise (`LogicCombat._emit_noise_event`'s record).
#[derive(Clone, Debug, PartialEq)]
pub struct NoiseEvent {
    pub pos: [f64; 3],
    /// `time.perf_counter()` when it was made (the host's clock).
    pub time: f64,
    /// `'gunfire'`, `'water_enter'`, `'portal'`, `'explosion'`, ...
    pub source: String,
    pub loudness: f64,
}

impl NoiseEvent {
    /// Made by the player for certain: a shot, a splash, a step through a
    /// portal (a blast may be anybody's).
    pub fn of_the_player(&self) -> bool {
        self.source != "explosion"
    }
}

/// The shared player-noise list (`LogicCombat._gunfire_events` with
/// `_emit_noise_event`, `prune_noise_events`, `get_recent_noise_events`).
#[derive(Clone, Debug, Default)]
pub struct NoiseLog {
    pub events: Vec<NoiseEvent>,
}

impl NoiseLog {
    pub fn emit(&mut self, pos: [f64; 3], source: &str, loudness: f64, now: f64) {
        self.events.push(NoiseEvent {
            pos,
            time: now,
            source: source.into(),
            loudness,
        });
    }
    /// Discard events `max_age` seconds old or older.
    pub fn prune(&mut self, max_age: f64, now: f64) {
        self.events.retain(|e| (now - e.time) < max_age);
    }
    /// The events younger than `max_age`, oldest first.
    pub fn recent(&self, max_age: f64, now: f64) -> Vec<NoiseEvent> {
        self.events
            .iter()
            .filter(|e| (now - e.time) < max_age)
            .cloned()
            .collect()
    }
}

/// [`MonsterHost::noise_stamp`], of the noises that last.
pub fn stamp_of<'a>(events: impl Iterator<Item = &'a NoiseEvent>) -> u64 {
    // (FNV-1a, of when each was: they are kept in the order they were made.)
    events.fold(0xcbf2_9ce4_8422_2325, |hash, e| {
        (hash ^ e.time.to_bits()).wrapping_mul(0x100_0000_01b3)
    })
}

/// A door's published state (`engine.mover_table.Doors` row), as a walking
/// monster reads it (`engine.monster_doors`).
#[derive(Clone, Debug, PartialEq)]
pub struct DoorView {
    /// The door's place in the brush list (`doors.index[row]`).
    pub index: usize,
    /// `door_key(brush, index)`: its id, else name, else `'door #N'`.
    pub key: String,
    /// The authored (shut) box: centre and half extents.
    pub original: [f64; 3],
    pub half: [f64; 3],
    /// `CLOSED, OPENING, OPEN, CLOSING, STOPPED, OTHER = range(6)`.
    pub code: u8,
    pub open_timer: f64,
    pub locked: bool,
    pub needs_key: bool,
    /// `door_key_name`, of one that needs a key.
    pub key_name: String,
}

/// A mover, as one that would ride it sees it (`crate::nav`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoverView {
    /// Its centre now, and where it was authored.
    pub pos: [f64; 3],
    pub original: [f64; 3],
    pub half: [f64; 3],
    /// It goes: no wire has stopped it.
    pub running: bool,
}

pub const DOOR_CLOSED: u8 = 0;
pub const DOOR_OPENING: u8 = 1;
pub const DOOR_OPEN: u8 = 2;
pub const DOOR_CLOSING: u8 = 3;
pub const DOOR_STOPPED: u8 = 4;

/// A monster projectile to add (`_add_monster_projectile` after
/// `note_projectile_sprite`). Positions and velocities are the Python
/// floats it was given; the store rounds them to `f32`.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectileSpawn {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    pub owner: Handle,
    pub damage: i64,
    pub lifetime: f64,
    /// The monster's `projectile_sprite` (`''`: the default).
    pub sprite: String,
    /// A rocket: what it does where it stops.
    pub flight: Option<Flight>,
    /// The weapon that shot it, or empty.
    pub weapon: &'static str,
}

/// A weapon's projectile, in a monster's hands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flight {
    pub speed: f64,
    pub lifetime: f64,
    /// Damage, radius and force of its blast.
    pub blast: [f32; 3],
    /// Colour, intensity and radius of its light.
    pub light: Option<([i64; 3], f64, f64)>,
}

/// One shot of the weapon a monster chose (`crate::inventory`).
#[derive(Clone, Debug, PartialEq)]
pub struct WeaponShot {
    /// The weapon's item name.
    pub id: &'static str,
    pub damage: i64,
    /// Seconds to its next.
    pub interval: f64,
    /// What it costs a monster that counts its shots, and whether in rockets.
    pub ammo: i64,
    pub rockets: bool,
    pub sound: String,
    /// Fired as a projectile (else it hits at once).
    pub flight: Option<Flight>,
}

/// A player projectile in flight (`_monster_projectiles` rows owned by
/// `PLAYER_PROJECTILE_OWNER`), for `MonsterAlerts._projectiles_passing`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InFlight {
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    pub distance: f32,
}

/// The simulation side of the monster AI. Every method has a do-nothing
/// default so a host implements only what its game has.
pub trait MonsterHost {
    /// `portal_monster_transit`: `monster` walked through `from` and came
    /// out of `to`.
    fn monster_through_portal(&mut self, _monster: Handle, _from: Handle, _to: Handle) {}
    /// `io_manager.fire_output(source, output)`: `OnSeePlayer`,
    /// `OnLostPlayer`, `OnAttack`, `OnDamaged`, `OnDeath` (monsters) and
    /// `OnMonsterArrived`, `OnMonsterLeft`, `OnWaitStart`, `OnWaitEnd`
    /// (PathNodes).
    fn fire_output(&mut self, _world: &mut World, _source: Handle, _output: &str) {}
    /// The same, told by whom (`{value}` in a wire's parameter).
    fn fire_output_by(&mut self, world: &mut World, source: Handle, output: &str, _by: By) {
        self.fire_output(world, source, output);
    }
    /// The damage the game's code makes of `blow` to `thing`, which has
    /// `health` left (`None`: a monster, by its own): `None` for as it is,
    /// 0 for none, below 0 heals.
    fn before_hit(
        &mut self,
        _world: &World,
        _thing: Handle,
        _health: Option<f64>,
        _damage: f64,
        _blow: &Blow,
    ) -> Option<f64> {
        None
    }
    /// `player_runtime.damage_source = blow.from;
    /// trigger_runtime._apply_player_damage(damage)`.
    fn damage_player(&mut self, _world: &mut World, _damage: f64, _blow: &Blow) {}
    /// The monster `_victim` was hurt from `_from`, by a bite (None) or a shot
    /// of the weapon `_arm`: it bleeds. (For a player the blow of
    /// [`Self::damage_player`] says it.)
    fn bleeds(
        &mut self,
        _world: &World,
        _victim: Handle,
        _from: [f64; 3],
        _arm: Option<&'static str>,
    ) {
    }
    /// `game_state.queue_sound({'file', 'volume', 'entity_id'})`.
    fn queue_sound(&mut self, _file: &str, _volume: f64, _monster: Handle) {}
    /// A flying monster's ranged attack.
    fn spawn_projectile(&mut self, _spawn: ProjectileSpawn) {}
    /// An explosive barrel in the line of fire takes the shot
    /// (`MonsterAI._shot_hits_barrel`): true if one did.
    fn shot_hits_barrel(
        &mut self,
        _world: &mut World,
        _shooter: Handle,
        _start: [f64; 3],
        _end: [f64; 3],
        _damage: i64,
        _weapon: &'static str,
    ) -> bool {
        false
    }
    /// `combat_runtime.get_recent_noise_events(max_age)`.
    fn noise_events(&self, _max_age: f64) -> Vec<NoiseEvent> {
        Vec::new()
    }
    /// A number that is another one after a new noise (or an old one's end).
    fn noise_stamp(&self, max_age: f64) -> u64 {
        stamp_of(self.noise_events(max_age).iter())
    }
    /// Whether `get_recent_noise_events(max_age)` is non-empty.
    fn has_noise(&self, max_age: f64) -> bool {
        !self.noise_events(max_age).is_empty()
    }
    /// `time.perf_counter()` (noise stamps are compared against it).
    fn now(&self) -> f64 {
        0.0
    }
    /// A door's published state, `None` while the door table lacks it.
    fn door(&self, _world: &World, _door: Handle) -> Option<DoorView> {
        None
    }
    /// A mover as it is now, `None` for a brush that is none.
    fn mover(&self, _world: &World, _brush: Handle) -> Option<MoverView> {
        None
    }
    /// `monster` presses a button or uses a trigger, as a player would.
    fn press(&mut self, _world: &mut World, _monster: Handle, _press: &fio_nav::movers::Press) {}
    /// `mover_runtime.request_monster_open(index, brush, from, hold)`.
    fn request_monster_open(&mut self, _door: Handle, _index: usize, _from: [f64; 3], _hold: f64) {}
    /// Player projectiles in flight.
    fn player_projectiles(&self) -> Vec<InFlight> {
        Vec::new()
    }
    /// From now on what is done to the player is done to player `id`, and
    /// outputs carry them.
    fn act_as_player(&mut self, _id: u32) {}
    /// `player_runtime.player_health`, read after every monster has acted.
    fn player_health(&self) -> f64 {
        1.0
    }
    /// The player's health reached zero this tick: `player_dead = True` and
    /// the session's start fires `OnPlayerDeath`.
    fn player_died(&mut self, _world: &mut World) {}
    /// `_find_path_node_by_name(name)`: the PathNode the name cache holds
    /// under `name`. The default scans the things (first PathNode of that
    /// name); a session answers from its name index.
    fn find_path_node(&self, world: &World, name: &str) -> Option<Handle> {
        if name.is_empty() {
            return None;
        }
        let t = &world.things;
        t.of_kind(Kind::PathNode)
            .find(|&r| &*t.names[r] == name)
            .map(|r| t.handle(r))
    }
    /// `world_runtime.find_entity_by_name(name)` for a monster's
    /// `target_name`: the named thing (`None` for none, or a brush).
    fn find_entity(&self, world: &World, name: &str) -> Option<Handle> {
        if name.is_empty() {
            return None;
        }
        let t = &world.things;
        (0..t.len())
            .find(|&r| &*t.names[r] == name)
            .map(|r| t.handle(r))
    }
    /// The session's gravity volumes (`lt.gravity_runtime`), as
    /// `engine.monster_gravity` reads them; `None`: no volume runtime.
    fn gravity_volumes(&self) -> Option<&fio_physics::GravityVolumes> {
        None
    }
    /// `combat_runtime.projectile_damage_owner`: the monster whose
    /// projectile is being applied now (`MonsterAI._hurt_source`).
    fn projectile_damage_owner(&self) -> Option<Handle> {
        None
    }
    /// The AI is about to change the health or ammo of `monster`, which has
    /// `now`. What it began with is asked for before the change is logged.
    fn about_to_change(&mut self, _monster: Handle, _now: (i64, i64)) {}
    /// The health and ammo `monster` began with, which has `now`.
    fn began_with(&self, _monster: Handle, now: (i64, i64)) -> (i64, i64) {
        now
    }
    /// How light it is `at` a place, 0 dark to 1 ([`crate::mindful`]).
    fn light_at(&self, _world: &World, _grid: &fio_physics::SpatialGrid, _at: [f64; 3]) -> f64 {
        1.0
    }
    /// The nearest pickup within `range` of `at` that gives what is wanted
    /// (health, ammo), `clear` to get to, other than `not`.
    fn find_supply(
        &mut self,
        _world: &World,
        _at: [f32; 3],
        _range: f64,
        _want: Want<'_>,
        _not: Option<Handle>,
        _clear: &dyn Fn([f64; 3]) -> bool,
    ) -> Option<Handle> {
        None
    }
    /// Where `pickup` lies, while it is there for a monster that wants
    /// health and/or ammo.
    fn supply_at(&self, _world: &World, _pickup: Handle, _want: Want<'_>) -> Option<[f64; 3]> {
        None
    }
    /// A monster's gun went off: its muzzle is `at`.
    fn flash(&mut self, _at: [f64; 3]) {}
    /// The best shot a monster has at `distance` with the weapons it
    /// carries and the ammo it has; `None` with none it can use.
    fn weapon_shot(&self, _stock: &Stock, _distance: f64) -> Option<WeaponShot> {
        None
    }
    /// A shot of its rocket launcher, if it has one and a rocket.
    fn launcher(&self, _stock: &Stock) -> Option<WeaponShot> {
        None
    }
    /// `debug_log(category, line)` (only lines that are not behind
    /// `monster_debug_active`).
    fn debug(&mut self, _category: &str, _line: String) {}
}

/// Everything the AI asked for, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum MonsterEvent {
    Output {
        source: Handle,
        output: String,
    },
    PlayerDamage {
        damage: f64,
        source: [f64; 3],
    },
    Sound {
        file: String,
        volume: f64,
        monster: Handle,
    },
    Projectile(ProjectileSpawn),
    DoorOpen {
        door: Handle,
        index: usize,
        from: [f64; 3],
        hold: f64,
    },
    PlayerDied,
}

/// A host that records every request as a [`MonsterEvent`] and applies the
/// ones a monster test needs: player health (armour-free
/// `_apply_player_damage`, with its pain cry drawn from `rng`), a monster
/// projectile store, a noise log on a settable clock, and doors.
#[derive(Debug)]
pub struct RecordingHost {
    pub events: Vec<MonsterEvent>,
    pub player_health: f64,
    pub god_mode: bool,
    pub projectiles: ProjectileStore,
    /// Monster handle -> its projectile sprite (`note_projectile_sprite`).
    pub projectile_sprites: Vec<(Handle, String)>,
    pub noise: NoiseLog,
    pub clock: f64,
    /// How light it is, everywhere.
    pub light: f64,
    /// `random` as seeded by the session (trace_play: 1234).
    pub rng: PyRandom,
    /// The pain/death cries queued at the player.
    pub player_sounds: Vec<&'static str>,
    pub doors: Vec<(Handle, DoorView)>,
    pub movers: Vec<(Handle, MoverView)>,
    pub in_flight: Vec<InFlight>,
    pub debug_lines: Vec<(String, String)>,
}

impl Default for RecordingHost {
    fn default() -> Self {
        RecordingHost {
            events: Vec::new(),
            player_health: 100.0,
            god_mode: false,
            projectiles: ProjectileStore::default(),
            projectile_sprites: Vec::new(),
            noise: NoiseLog::default(),
            clock: 1000.0,
            light: 1.0,
            rng: PyRandom::new(1234),
            player_sounds: Vec::new(),
            doors: Vec::new(),
            movers: Vec::new(),
            in_flight: Vec::new(),
            debug_lines: Vec::new(),
        }
    }
}

impl RecordingHost {
    pub fn new() -> Self {
        Self::default()
    }
    /// The outputs fired, as `(source, name)`.
    pub fn outputs(&self) -> Vec<(Handle, &str)> {
        self.events
            .iter()
            .filter_map(|e| match e {
                MonsterEvent::Output { source, output } => Some((*source, output.as_str())),
                _ => None,
            })
            .collect()
    }
    pub fn output_names(&self) -> Vec<&str> {
        self.outputs().into_iter().map(|(_, n)| n).collect()
    }
    pub fn damage_taken(&self) -> Vec<f64> {
        self.events
            .iter()
            .filter_map(|e| match e {
                MonsterEvent::PlayerDamage { damage, .. } => Some(*damage),
                _ => None,
            })
            .collect()
    }
    /// A player noise now (`_emit_noise_event`).
    pub fn emit_noise(&mut self, pos: [f64; 3], source: &str, loudness: f64) {
        self.noise.emit(pos, source, loudness, self.clock);
    }
}

impl MonsterHost for RecordingHost {
    fn light_at(&self, _: &World, _: &fio_physics::SpatialGrid, _: [f64; 3]) -> f64 {
        self.light
    }
    fn fire_output(&mut self, _world: &mut World, source: Handle, output: &str) {
        self.events.push(MonsterEvent::Output {
            source,
            output: output.into(),
        });
    }
    fn damage_player(&mut self, _world: &mut World, damage: f64, blow: &Blow) {
        let source = blow.from.unwrap_or_default();
        self.events
            .push(MonsterEvent::PlayerDamage { damage, source });
        if self.god_mode {
            return;
        }
        let was_alive = self.player_health > 0.0;
        self.player_health = (self.player_health - damage).max(0.0);
        let became_dead = was_alive && self.player_health <= 0.0;
        if was_alive && damage > 0.0 {
            let file = if became_dead {
                DEATH_SOUND
            } else {
                PAIN_SOUNDS[pain_sound_index(&mut self.rng)]
            };
            self.player_sounds.push(file);
        }
    }
    fn queue_sound(&mut self, file: &str, volume: f64, monster: Handle) {
        self.events.push(MonsterEvent::Sound {
            file: file.into(),
            volume,
            monster,
        });
    }
    fn spawn_projectile(&mut self, spawn: ProjectileSpawn) {
        if spawn.sprite.is_empty() {
            self.projectile_sprites.retain(|(h, _)| *h != spawn.owner);
        } else if let Some(e) = self
            .projectile_sprites
            .iter_mut()
            .find(|(h, _)| *h == spawn.owner)
        {
            e.1 = spawn.sprite.clone();
        } else {
            self.projectile_sprites
                .push((spawn.owner, spawn.sprite.clone()));
        }
        self.projectiles.add(
            spawn.pos,
            spawn.vel,
            crate::projectile::owner_key(spawn.owner),
            spawn.damage as f64,
            spawn.lifetime,
        );
        self.events.push(MonsterEvent::Projectile(spawn));
    }
    fn noise_events(&self, max_age: f64) -> Vec<NoiseEvent> {
        self.noise.recent(max_age, self.clock)
    }
    fn now(&self) -> f64 {
        self.clock
    }
    fn door(&self, _world: &World, door: Handle) -> Option<DoorView> {
        self.doors
            .iter()
            .find(|(h, _)| *h == door)
            .map(|(_, d)| d.clone())
    }
    fn request_monster_open(&mut self, door: Handle, index: usize, from: [f64; 3], hold: f64) {
        self.events.push(MonsterEvent::DoorOpen {
            door,
            index,
            from,
            hold,
        });
    }
    fn player_projectiles(&self) -> Vec<InFlight> {
        self.in_flight.clone()
    }
    fn player_health(&self) -> f64 {
        self.player_health
    }
    fn player_died(&mut self, _world: &mut World) {
        self.events.push(MonsterEvent::PlayerDied);
    }
    fn debug(&mut self, category: &str, line: String) {
        self.debug_lines.push((category.into(), line));
    }
}

/// The type token monsters are stored under (`type_token('monster')`).
pub const MONSTER_KIND: &str = "monster";
/// The type token of PathNodes (`path_node` / `PathNode`).
pub const PATH_NODE_KIND: &str = "pathnode";

/// `world_runtime.monster_things`: every monster, in thing order.
pub fn monster_handles(world: &World) -> Vec<Handle> {
    let t = &world.things;
    t.of_kind(Kind::Monster).map(|r| t.handle(r)).collect()
}

/// A monster's properties, if it still exists.
pub fn props_of(world: &World, h: Handle) -> Option<&Map> {
    world.things.row(h).map(|r| &world.things.props[r])
}
