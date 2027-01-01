//! Every monster of the map, and what its record says of it: a standing table
//! that the World's journal keeps current.
//!
//! A row is a monster, in the map's order, and stays its row while monsters
//! come to be parked, wake or die: a cell the player crosses moves no row.
//! [`Fact`] is what the AI reads of a record, as numbers. It is read when the
//! record's revision has moved, and not before; what the AI itself writes tick
//! by tick ([`MonsterAi::shoots`] and the like) it notes here as it writes it,
//! so its own writes are not read back.
//!
//! [`MonsterAi::sync`] takes in what the journal says has changed. It goes on
//! to whoever has asked to be told of changed rows, each a [`Queue`]: none of
//! them looks at a row to find out whether it changed.

use std::collections::HashMap;
use std::sync::Arc;

use fio_json::{Map, Value};
use fio_world::journal::{Cursor, ALL, MOVED, STATE, TIER};
use fio_world::spatial::TIER_DORMANT;
use fio_world::{Handle, Kind, World};

use crate::ai::{pop_prop, props, set_render_flag, MonsterAi};
use crate::constants::{eye_rise_share, MONSTER_SHOOT_INTERVAL, MONSTER_SIGHT_RANGE};
use crate::crowd::{Crowd, Here};
use crate::facing;
use crate::host::monster_handles;
use crate::patrol::{patrol_mode, PatrolMode, WALK_TO};
use crate::projectile::{owner_handle, owner_key};
use crate::props::{
    hostile, pace_of, py_float, py_int, Side, Whom, FIRE_SCALE, LEAST_FIRE, SPEED_SCALE,
    TEAM_PLAYER,
};
use crate::supplies::{Kit, DEFAULT_AMMO};

/// Sides by number: none, the player's, and each team from there on as its
/// name is first met. (The numbers stay: [`crate::table`]'s codes do not.)
pub const NO_SIDE: u32 = 0;
pub const ALLY: u32 = 1;
/// A name nobody the roll has read bears.
const UNKNOWN_SIDE: u32 = u32::MAX;

pub(crate) fn side(id: u32) -> Side<u32> {
    match id {
        NO_SIDE => Side::None,
        ALLY => Side::Player,
        team => Side::Team(team),
    }
}

/// Whom a monster has turned on (`_aggro_target`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Aggro {
    No,
    On(Handle),
    /// It names nothing.
    Lost,
}

/// What the AI goes by of a monster's record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fact {
    pub dead: bool,
    pub awake: bool,
    pub triggered: bool,
    pub wake_on_sight: bool,
    pub can_hear: bool,
    pub non_hostile: bool,
    pub kill: bool,
    /// It has a `_kill`, whatever that says.
    pub has_kill: bool,
    /// `target_name` is set, to anything.
    pub named: bool,
    pub flying: bool,
    /// It opens doors.
    pub human: bool,
    pub drops: bool,
    /// Takes some kind of pickup.
    pub takes: bool,
    /// `alert_icon` is showing.
    pub icon: bool,
    /// It has an `is_shooting`, whatever that says.
    pub has_shooting: bool,
    pub aggro: Aggro,
    pub patrol: bool,
    pub patrol_mode: PatrolMode,
    /// It has a `patrol_target`, and a [`WALK_TO`].
    pub has_target: bool,
    pub has_errand: bool,
    pub portal_aware: bool,
    // -- what it has and takes (`crate::supplies`) --
    pub limited: bool,
    pub seeks: bool,
    /// How much it strays from its route, 0 to 100 ([`crate::nav`]).
    pub strays: u8,
    /// How much longer a way it may take than the shortest, in percent.
    pub detours: u8,
    /// How often it takes a rocket up to a ledge, 0 to 100 ([`crate::leap`]).
    pub rocket_jumps: u8,
    /// How often it jumps, 0 to 100 ([`crate::jump`]).
    pub jumps: u8,
    /// It takes out of its way what it walks into, or goes round it.
    pub moves_props: bool,
    /// It has lifts come and go.
    pub calls: bool,
    /// It minds who a blast of its own would reach.
    pub careful: bool,
    pub uses_weapons: bool,
    pub takes_health: bool,
    pub takes_ammo: bool,
    pub takes_keys: bool,
    /// `inventory_enabled`.
    pub carries: bool,
    pub health: i64,
    pub ammo: i64,
    pub damage: i64,
    pub side: u32,
    pub speed: f64,
    /// How much faster than usual it shoots.
    pub fires: f64,
    /// Seconds from shot to shot at the least, with whatever it shoots.
    pub shoots_every: f64,
    /// How far from its enemy one that flies stays, and shoots: 0, it comes
    /// as near as it can.
    pub keeps_off: f64,
    /// How much of its target's way it aims ahead with a shot that takes its
    /// time, 0 to 1.
    pub leads: f64,
    /// How good it is, 0 to 1 ([`crate::mindful`], as the next).
    pub skill: f64,
    pub fooled_by_dark: bool,
    pub remembers: bool,
    pub flees: bool,
    pub hunts: bool,
    /// Any of these is not as ever.
    pub thinks: bool,
    pub sprite_height: f64,
    pub sprite_width: f64,
    /// As wide as it goes through a portal.
    pub wide: f64,
    /// `monster_eye_rise`.
    pub eye_rise: f64,
    pub sight: f64,
    pub angle: f64,
    /// `is_shooting` as a number, `None` when it is not one (or not there).
    pub shooting: Option<f64>,
    /// `_vel_y`, likewise,
    pub vel_y: Option<f64>,
    /// and as what it is worked on from.
    pub falling: f64,
}

/// What Python compares numbers by ([`crate::props::py_eq`]).
fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

/// [`number`], or one written as text: that is how a game's code and wires
/// set a property.
fn told(v: &Value) -> Option<f64> {
    match v {
        Value::Str(s) => s.trim().parse().ok().filter(|n: &f64| n.is_finite()),
        _ => number(v),
    }
}

impl Fact {
    /// Of the record `p`: one pass over it, each key matched once.
    fn of(p: &Map, side_of: impl FnOnce(&str) -> u32) -> Fact {
        let mut f = Fact {
            dead: false,
            awake: false,
            triggered: false,
            wake_on_sight: true,
            can_hear: false,
            non_hostile: false,
            kill: false,
            has_kill: false,
            named: false,
            flying: false,
            human: false,
            drops: false,
            takes: false,
            icon: false,
            has_shooting: false,
            aggro: Aggro::No,
            patrol: false,
            patrol_mode: PatrolMode::Loop,
            has_target: false,
            has_errand: false,
            portal_aware: false,
            limited: false,
            seeks: false,
            strays: 0,
            detours: 0,
            rocket_jumps: 0,
            jumps: 0,
            moves_props: false,
            calls: false,
            careful: false,
            uses_weapons: false,
            takes_health: false,
            takes_ammo: false,
            takes_keys: false,
            carries: false,
            health: 100,
            ammo: DEFAULT_AMMO,
            damage: 20,
            side: NO_SIDE,
            speed: 1.0,
            fires: 1.0,
            shoots_every: MONSTER_SHOOT_INTERVAL,
            keeps_off: 0.0,
            leads: 0.0,
            skill: 1.0,
            fooled_by_dark: false,
            remembers: false,
            flees: false,
            hunts: false,
            thinks: false,
            sprite_height: 128.0,
            sprite_width: 64.0,
            wide: 64.0,
            eye_rise: 0.0,
            sight: MONSTER_SIGHT_RANGE,
            angle: 0.0,
            shooting: None,
            vel_y: None,
            falling: 0.0,
        };
        let float = |v: &Value, or: f64| py_float(v).unwrap_or(or);
        let whole = |v: &Value, or: i64| py_int(v).unwrap_or(or);
        let mut kind = "human";
        for (k, v) in p.entries() {
            match k.as_str() {
                "dead" => f.dead = v.truthy(),
                "awake" => f.awake = v.truthy(),
                "triggered" => f.triggered = v.truthy(),
                "wake_on_sight" => f.wake_on_sight = v.truthy(),
                "can_hear" => f.can_hear = v.truthy(),
                "non_hostile" => f.non_hostile = v.truthy(),
                "patrol" => f.patrol = v.truthy(),
                "patrol_mode" => f.patrol_mode = patrol_mode(v.as_str().unwrap_or("")),
                "patrol_target" => f.has_target = v.truthy(),
                WALK_TO => f.has_errand = v.truthy(),
                "portal_aware" => f.portal_aware = v.truthy(),
                "limited_ammo" => f.limited = v.truthy(),
                "seeks_pickups" => f.seeks = v.truthy(),
                "calls_lifts" => f.calls = v.truthy(),
                "strays" => f.strays = whole(v, 0).clamp(0, 100) as u8,
                "detours" => f.detours = whole(v, 0).clamp(0, 100) as u8,
                "shoots_every" => {
                    f.shoots_every = told(v)
                        .filter(|n| *n > 0.0)
                        .map_or(MONSTER_SHOOT_INTERVAL, |n| n.max(0.1))
                }
                "leads" => f.leads = told(v).map_or(0.0, |n| n.clamp(0.0, 100.0) / 100.0),
                "ai_skill" => f.skill = told(v).map_or(1.0, |n| n.clamp(0.0, 100.0) / 100.0),
                "fooled_by_dark" => f.fooled_by_dark = v.truthy(),
                "remembers" => f.remembers = v.truthy(),
                "flees" => f.flees = v.truthy(),
                "hunts" => f.hunts = v.truthy(),
                "keeps_off" => f.keeps_off = told(v).map_or(0.0, |n| n.clamp(0.0, 1000.0)),
                "rocket_jumps" => f.rocket_jumps = whole(v, 0).clamp(0, 100) as u8,
                "jumps" => f.jumps = whole(v, 0).clamp(0, 100) as u8,
                "moves_props" => f.moves_props = v.truthy(),
                "careful_fire" => f.careful = v.truthy(),
                "uses_weapons" => f.uses_weapons = v.truthy(),
                "takes_health" => f.takes_health = v.truthy(),
                "takes_ammo" => f.takes_ammo = v.truthy(),
                "takes_keys" => f.takes_keys = v.truthy(),
                "inventory_enabled" => f.carries = v.truthy(),
                "health" => f.health = whole(v, 100),
                "ammo" => f.ammo = whole(v, DEFAULT_AMMO).max(0),
                "damage" => f.damage = whole(v, 20),
                "drops_items" => f.drops = v.truthy(),
                "_kill" => (f.has_kill, f.kill) = (true, v.truthy()),
                "target_name" => f.named = !matches!(v, Value::Null),
                "_aggro_target" => {
                    f.aggro = match v {
                        Value::Null => Aggro::No,
                        v => py_int(v)
                            .and_then(owner_handle)
                            .map_or(Aggro::Lost, Aggro::On),
                    }
                }
                "alert_icon" => f.icon = v.truthy(),
                "is_shooting" => (f.has_shooting, f.shooting) = (true, number(v)),
                "_vel_y" => (f.vel_y, f.falling) = (number(v), float(v, 0.0)),
                SPEED_SCALE => f.speed = pace_of(v),
                FIRE_SCALE => f.fires = pace_of(v).max(LEAST_FIRE),
                "monster_type" => kind = v.as_str().unwrap_or("?"),
                "sprite_height" => f.sprite_height = float(v, 128.0),
                "sprite_width" => {
                    f.sprite_width = float(v, 64.0);
                    f.wide = if v.truthy() { f.sprite_width } else { 64.0 };
                }
                "sight" => f.sight = float(v, MONSTER_SIGHT_RANGE),
                "angle" => f.angle = float(v, 0.0),
                "team" => {
                    f.side = match v {
                        Value::Str(s) if s == TEAM_PLAYER => ALLY,
                        Value::Str(s) if !s.is_empty() => UNKNOWN_SIDE,
                        _ => NO_SIDE,
                    }
                }
                _ => {}
            }
        }
        if f.side == UNKNOWN_SIDE {
            f.side = side_of(crate::props::team(p).expect("a team"));
        }
        f.thinks = f.fooled_by_dark || f.remembers || f.flees || f.hunts || f.skill < 1.0;
        f.flying = kind == "flying";
        f.human = kind == "human";
        f.takes = f.uses_weapons || f.takes_health || f.takes_ammo || f.takes_keys;
        f.eye_rise = eye_rise_share(kind) * f.sprite_height;
        f
    }

    /// `hunts_player(props)`.
    pub fn hunts_player(&self) -> bool {
        hostile(side(self.side), Whom::Player)
    }

    /// It has a place to go when it has nothing better to do.
    pub fn is_posted(&self) -> bool {
        (self.patrol && self.has_target) || self.has_errand
    }

    /// Nothing sets its tick apart but, perhaps, whom it has turned on.
    pub fn regular(&self) -> bool {
        !(self.kill || self.named || self.non_hostile)
    }
}

/// A living monster of the running world, as what may hit it asks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub monster: Handle,
    pub pos: [f64; 3],
    /// Its side ([`MonsterAi::side_of`]).
    pub side: u32,
}

/// Who is told of the rows that changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Queue {
    /// The table's columns, at its next gather.
    Table,
    /// Of those, the ones the table has somewhere else, or on another side,
    /// than they are: who looks for monsters by where the table has them does
    /// not find these where they are filed.
    Displaced,
    /// Who asks for a nearest enemy ([`MonsterAi::columns_for_asking`]).
    Asked,
    /// The sleepers a monster may wake.
    Wake,
    /// The bodies lying about.
    Bodies,
    /// What the dead leave behind (`fio_sim::monsters`).
    Left,
    /// Who takes pickups, and may be able to use one ([`MonsterAi::needy`]).
    Needs,
}
const QUEUES: usize = 7;

/// A row as it was when a nearest enemy was last asked for: where it is, and
/// whether it is dead, hidden, there at all, and on which side.
type Noted = ([f64; 3], bool, bool, bool, u32);

#[derive(Debug, Default)]
pub struct Roll {
    cursor: Option<Cursor>,
    monsters: Vec<Handle>,
    /// By the World's slot: the row, or [`NOBODY`].
    row_of_slot: Vec<u32>,
    facts: Vec<Fact>,
    /// What each says in words, and carries.
    kits: Vec<Arc<Kit>>,
    /// The revision each fact was read at (`None`: to be read).
    read_at: Vec<Option<u32>>,
    /// The navigation's mesh each goes by, if any (`crate::nav`); `None`
    /// until it is looked for in its record as it is.
    meshes: Vec<Option<Option<usize>>>,
    /// Out of the running world: parked, or its record is away.
    pub(crate) parked: Vec<bool>,
    noted: Vec<Noted>,
    /// Every monster that is there and alive.
    pub(crate) living: Crowd,
    /// The rows of the living that can use some pickup, in order.
    needy: Vec<u32>,
    names: HashMap<String, u32>,
    /// The names, by the side's number.
    sides: Vec<String>,
    queues: [Vec<u32>; QUEUES],
    /// By row: a bit for each queue it is in.
    queued: Vec<u8>,
    /// The furthest any of them sees, and the tallest (at least).
    pub(crate) widest_sight: f64,
    pub(crate) tallest: f64,
    /// As far as any reaches from its middle, whichever way it is measured.
    largest: f64,
    /// A monster came or went since the list was read.
    strayed: bool,
    /// Moves on when the list is another one.
    pub(crate) generation: u64,
    /// Records read, and rows gone over, since the start: for the tests that
    /// count (nothing changed: neither moves).
    pub records_read: u64,
    pub rows_looked_at: u64,
    // Scratch.
    log: Vec<(u32, u8)>,
    news: Vec<u8>,
    touched: Vec<u32>,
}

const NOBODY: u32 = u32::MAX;
/// The living are filed in cells this wide: a search for the nearest enemy
/// seldom leaves the first few.
const CELL: f64 = 256.0;

impl Roll {
    pub(crate) fn new() -> Self {
        Roll {
            living: Crowd::new(CELL),
            sides: vec![String::new(), TEAM_PLAYER.into()],
            strayed: true,
            ..Default::default()
        }
    }

    /// What the row of one monster takes here.
    #[cfg(test)]
    pub fn bytes_a_row() -> usize {
        use std::mem::size_of;
        size_of::<(Handle, Fact, Arc<Kit>, Noted)>()
            + size_of::<(Option<u32>, Option<Option<usize>>, [u8; 3], u32)>()
    }

    /// Every monster of the map, in its order.
    pub fn monsters(&self) -> &[Handle] {
        &self.monsters
    }

    /// The row of `h`, a monster the list has.
    #[inline]
    pub fn row(&self, h: Handle) -> Option<usize> {
        let row = *self.row_of_slot.get(h.slot as usize)?;
        (row != NOBODY && self.monsters[row as usize] == h).then_some(row as usize)
    }

    #[inline]
    pub(crate) fn is_queued(&self, queue: Queue, row: usize) -> bool {
        self.queued[row] & 1 << queue as u8 != 0
    }

    /// The rows in `queue`, which stay there.
    #[inline]
    pub(crate) fn waiting(&self, queue: Queue) -> &[u32] {
        &self.queues[queue as usize]
    }

    /// Put the row in `queue`, unless it is there.
    pub(crate) fn tell(&mut self, queue: Queue, row: usize) {
        let bit = 1 << queue as u8;
        if self.queued[row] & bit == 0 {
            self.queued[row] |= bit;
            self.queues[queue as usize].push(row as u32);
        }
    }

    /// Nobody waits in `queue` any more.
    pub(crate) fn empty(&mut self, queue: Queue) {
        while self.pop(queue).is_some() {}
    }

    /// The next row of `queue`, taken out of it. (Last in, first out: who
    /// takes them in an order that matters sorts them.)
    pub(crate) fn pop(&mut self, queue: Queue) -> Option<usize> {
        let row = self.queues[queue as usize].pop()? as usize;
        self.queued[row] &= !(1 << queue as u8);
        Some(row)
    }

    fn side_id(&mut self, name: &str) -> u32 {
        if let Some(&id) = self.names.get(name) {
            return id;
        }
        let id = self.sides.len() as u32;
        self.sides.push(name.into());
        self.names.insert(name.into(), id);
        id
    }

    pub(crate) fn name_of(&self, side: u32) -> String {
        self.sides[side as usize].clone()
    }

    /// Whether the row's fact is what its record says now.
    #[inline]
    fn is_read(&self, world: &World, row: usize) -> bool {
        let t = &world.things;
        let r = t.row(self.monsters[row]);
        r.is_some_and(|r| self.read_at[row] == Some(t.revision[r]))
    }

    /// The row's fact, if it is as its record says now.
    #[inline]
    fn current(&self, world: &World, row: usize) -> Option<&Fact> {
        self.is_read(world, row).then(|| &self.facts[row])
    }

    /// The fact of a row as the last [`MonsterAi::sync`] left it.
    #[inline]
    pub(crate) fn fact(&self, row: usize) -> &Fact {
        &self.facts[row]
    }

    /// The AI's own write to a monster's record (of nothing its [`Kit`] has):
    /// `note` puts in the fact what
    /// `write` puts in the record, if the fact was current, so that nothing
    /// has to be read again.
    pub(crate) fn write<R>(
        &mut self,
        world: &mut World,
        monster: Handle,
        write: impl FnOnce(&mut World) -> R,
        note: impl FnOnce(&mut Fact),
    ) -> R {
        let row = self.row(monster).filter(|&row| self.is_read(world, row));
        let done = write(world);
        if let (Some(row), Some(r)) = (row, world.things.row(monster)) {
            note(&mut self.facts[row]);
            self.read_at[row] = Some(world.things.revision[r]);
        }
        done
    }

    /// The mesh `monster` was found to go by, if its record says what it did.
    pub(crate) fn mesh_of(&self, world: &World, monster: Handle) -> Option<Option<usize>> {
        let row = self.row(monster).filter(|&row| self.is_read(world, row))?;
        self.meshes[row]
    }

    pub(crate) fn goes_by(&mut self, world: &World, monster: Handle, mesh: Option<usize>) {
        if let Some(row) = self.row(monster).filter(|&row| self.is_read(world, row)) {
            self.meshes[row] = Some(mesh);
        }
    }

    /// Another navigation: its meshes are others.
    pub(crate) fn forget_meshes(&mut self) {
        self.meshes.fill(None);
    }

    /// Give the journal its cursor back.
    pub fn detach(&mut self, world: &mut World) {
        if let Some(c) = self.cursor.take() {
            world.unsubscribe_things(c);
        }
    }
}

impl MonsterAi {
    /// Every monster of the map, in its order.
    pub fn monsters(&self) -> &[Handle] {
        self.roll.monsters()
    }

    /// The rows of the monsters that are alive and there, by the table, and
    /// may stand between `lo` and `hi` (x and z), as it has them: a few too
    /// many, and some twice. (After [`MonsterAi::sync`].)
    pub fn standing_in(&self, lo: [f64; 2], hi: [f64; 2], mut f: impl FnMut(usize)) {
        self.roll.living.each(lo, hi, |h| {
            if !self.roll.is_queued(Queue::Displaced, h.row as usize) {
                f(h.row as usize);
            }
        });
        for &row in self.roll.waiting(Queue::Displaced) {
            f(row as usize);
        }
    }

    /// Every monster that is alive and in the running world and whose picture,
    /// laid down any way, may reach between `lo` and `hi` (x and z), in the
    /// map's order: some that do not, and none too few. As the World has them
    /// now.
    pub fn bodies_in(&mut self, world: &mut World, lo: [f64; 2], hi: [f64; 2]) -> Vec<Body> {
        self.sync(world);
        let roll = &self.roll;
        let pad = roll.largest + 1.0;
        let mut rows: Vec<u32> = Vec::new();
        roll.living
            .each(lo.map(|v| v - pad), hi.map(|v| v + pad), |h| {
                if !h.hidden {
                    rows.push(h.row);
                }
            });
        rows.sort_unstable();
        let body = |&row: &u32| {
            let (h, f) = (roll.living.get(row as usize)?, &roll.facts[row as usize]);
            Some(Body {
                monster: roll.monsters[row as usize],
                pos: h.pos,
                side: f.side,
            })
        };
        rows.iter().filter_map(body).collect()
    }

    /// The side a monster takes, as a number: [`NO_SIDE`], [`ALLY`], its
    /// team's.
    pub fn side_of(&self, world: &World, monster: Handle) -> u32 {
        self.fact(world, monster).side
    }

    /// Half of how tall the tallest is, at most.
    pub fn half_tallest(&self) -> f64 {
        self.roll.tallest * 0.5
    }

    /// Where they stand is not the table's to say while each is ticked on its
    /// own: put it there, of those that moved.
    pub fn place_moved(&mut self, world: &mut World) {
        self.sync(world);
        if self.table.rows_read == 0 {
            for &row in self.roll.waiting(Queue::Table) {
                let row = row as usize;
                if let Some(r) = world.things.row(self.roll.monsters[row]) {
                    self.table.put(row, world.things.pos[r].to_array());
                }
            }
        }
    }

    /// The first monster from `row` on, and its row, that is up and about and
    /// can use some kind of pickup, by [`MonsterAi::count_needy`].
    pub fn needy(&self, row: usize) -> Option<(usize, Handle)> {
        let list = &self.roll.needy;
        let at = list.partition_point(|&r| (r as usize) < row);
        let row = *list.get(at)? as usize;
        Some((row, self.roll.monsters[row]))
    }

    /// Who can use a pickup now, looked at again for those written to since
    /// this was last asked; `began`: the health and ammo one that has so much
    /// began with, which only a write to it changes.
    pub fn count_needy(
        &mut self,
        world: &mut World,
        began: impl Fn(Handle, (i64, i64)) -> (i64, i64),
    ) {
        self.sync(world);
        let is = |ai: &MonsterAi, row: usize| {
            let h = ai.roll.monsters[row];
            let f = ai.roll.fact(row);
            f.takes && !ai.roll.parked[row] && ai.about(world, h) && {
                let stock = ai.stock(world, h);
                let has = (f.health, f.ammo);
                stock.needs(|| began(h, has)).any()
            }
        };
        while let Some(row) = self.roll.pop(Queue::Needs) {
            let needs = is(self, row);
            let at = self.roll.needy.binary_search(&(row as u32));
            match (at, needs) {
                (Ok(at), false) => drop(self.roll.needy.remove(at)),
                (Err(at), true) => self.roll.needy.insert(at, row as u32),
                _ => {}
            }
        }
        #[cfg(debug_assertions)]
        fio_prof::tally::aside(|| {
            for row in 0..self.roll.monsters.len() {
                let there = world.things.row(self.roll.monsters[row]).is_some();
                let listed = self.roll.needy.binary_search(&(row as u32)).is_ok();
                assert!(!there || listed == is(self, row), "in need, unheard");
            }
        });
    }

    /// The monsters written to since this was last asked, in the map's order,
    /// that are dead and are to drop what they carry.
    pub fn newly_dead_droppers(&mut self, world: &mut World) -> Vec<Handle> {
        self.sync(world);
        let mut rows = Vec::new();
        while let Some(row) = self.roll.pop(Queue::Left) {
            if self.roll.facts[row].dead && self.roll.facts[row].drops {
                rows.push(row);
            }
        }
        rows.sort_unstable();
        rows.iter().map(|&row| self.roll.monsters[row]).collect()
    }

    /// What `monster`'s record says, read again only if it was written to
    /// since the last [`MonsterAi::sync`] (or is on no roll).
    #[inline]
    pub(crate) fn fact(&self, world: &World, monster: Handle) -> Fact {
        if let Some(row) = self.roll.row(monster) {
            if let Some(f) = self.roll.current(world, row) {
                return *f;
            }
        }
        let known = |name: &str| self.roll.names.get(name).copied();
        Fact::of(props(world, monster), |name| {
            known(name).unwrap_or(UNKNOWN_SIDE)
        })
    }

    /// What `monster` says in words, and what it carries, likewise.
    pub(crate) fn kit(&self, world: &World, monster: Handle) -> Arc<Kit> {
        match self.roll.row(monster) {
            Some(row) if self.roll.is_read(world, row) => self.roll.kits[row].clone(),
            _ => Arc::new(Kit::of(props(world, monster))),
        }
    }

    /// [`MonsterAi::sync`], and the list read again when a monster came or
    /// went: between steps only, as the rows may be others then.
    pub fn refresh(&mut self, world: &mut World) {
        self.sync(world);
        if std::mem::take(&mut self.roll.strayed) {
            self.enlist(world);
            self.gather(world);
        }
    }

    /// Take in what the journal says has changed since it was last asked. One
    /// that has come since then has no row yet, and one that has gone still
    /// has his ([`MonsterAi::refresh`]).
    pub(crate) fn sync(&mut self, world: &mut World) {
        let cursor = self.roll.cursor.filter(|&c| world.owns_thing_cursor(c));
        let Some(cursor) = cursor else {
            self.roll.cursor = Some(world.subscribe_things(ALL | TIER));
            self.roll.strayed = true;
            return;
        };
        let mut log = std::mem::take(&mut self.roll.log);
        let mut touched = std::mem::take(&mut self.roll.touched);
        touched.clear();
        log.clear();
        let heard = world.visit_things(cursor, |_, slot, flags| log.push((slot, flags)));
        let t = &world.things;
        let is_monster = |r: usize| t.kinds[r] == Kind::Monster;
        if !heard {
            // (Too much for the journal: any of them may have changed.)
            self.roll.strayed = true;
            touched.extend(0..self.roll.monsters.len() as u32);
            self.roll.news.fill(ALL | TIER);
        }
        for &(slot, flags) in &log {
            let row = self.roll.row_of_slot.get(slot as usize).copied();
            let Some(row) = row.filter(|&row| row != NOBODY) else {
                self.roll.strayed |= flags & STATE != 0 && t.slot_row(slot).is_some_and(is_monster);
                continue;
            };
            let news = &mut self.roll.news[row as usize];
            if *news == 0 {
                touched.push(row);
            }
            *news |= flags;
        }
        for &row in &touched {
            let flags = std::mem::take(&mut self.roll.news[row as usize]);
            match t.row(self.roll.monsters[row as usize]) {
                Some(r) => {
                    self.roll.strayed |= flags & STATE != 0 && !is_monster(r);
                    self.changed(world, row as usize, r, flags);
                }
                None => {
                    self.roll.strayed = true;
                    self.roll.living.take(row as usize);
                    self.roll.needy.retain(|&r| r != row);
                    self.sleepers.take(row as usize);
                }
            }
        }
        self.roll.log = log;
        self.roll.touched = touched;
    }

    /// The list again, and every row of it told of as if it had changed.
    fn enlist(&mut self, world: &World) {
        fio_prof::scope!("monsters listed");
        let monsters = monster_handles(world);
        let n = monsters.len();
        if monsters != self.roll.monsters {
            let from: Vec<Option<usize>> = monsters.iter().map(|&h| self.roll.row(h)).collect();
            self.pace.follow(&from);
            self.table.follow(&monsters, &from);
            let roll = &mut self.roll;
            let last = monsters.iter().map(|h| h.slot as usize + 1).max();
            roll.row_of_slot.clear();
            roll.row_of_slot.resize(last.unwrap_or(0), NOBODY);
            for (row, h) in monsters.iter().enumerate() {
                roll.row_of_slot[h.slot as usize] = row as u32;
            }
            roll.monsters = monsters;
            roll.generation += 1;
            // What was read of each goes with it: whose record says what it
            // did is not read again.
            fn follow<T: Copy>(column: &mut Vec<T>, from: &[Option<usize>], new: T) {
                let was = |was: &Option<usize>| was.map_or(new, |was| column[was]);
                *column = from.iter().map(was).collect();
            }
            let blank = Fact::of(&Map::new(), |_| NO_SIDE);
            follow(&mut roll.facts, &from, blank);
            let kit = |was: &Option<usize>| was.map(|was| roll.kits[was].clone());
            roll.kits = from
                .iter()
                .map(|was| kit(was).unwrap_or_default())
                .collect();
            follow(&mut roll.meshes, &from, None);
            follow(&mut roll.read_at, &from, None);
            follow(&mut roll.parked, &from, false);
        }
        let roll = &mut self.roll;
        for column in [&mut roll.queued, &mut roll.news] {
            column.clear();
            column.resize(n, 0);
        }
        // (Nobody was ever noted as this: all of them are news.)
        let nowhere = ([f64::NAN; 3], false, false, false, NO_SIDE);
        roll.noted.clear();
        roll.noted.resize(n, nowhere);
        roll.queues.iter_mut().for_each(Vec::clear);
        roll.living.clear(n);
        roll.needy.clear();
        (roll.widest_sight, roll.tallest, roll.largest) = (0.0, 0.0, 0.0);
        self.sleepers.clear(n);
        self.laid.clear();
        for row in 0..n {
            let r = world.things.row(self.roll.monsters[row]);
            self.changed(world, row, r.expect("listed"), ALL | TIER);
        }
    }

    /// Row `row`, the World's `r`, was written to, moved, parked or brought
    /// back. (`flags`: the journal's.)
    fn changed(&mut self, world: &World, row: usize, r: usize, flags: u8) {
        let t = &world.things;
        let roll = &mut self.roll;
        roll.rows_looked_at += 1;
        let mut new = flags == ALL | TIER;
        let was_dead = roll.facts[row].dead;
        let tier = match t.is_away(r) {
            true => TIER_DORMANT,
            false => t.tier_of(r),
        };
        let parked = tier >= TIER_DORMANT;
        // (One whose record is away is parked, and says what it said. The
        // record that comes back may be the map's own, at the same revision
        // and without a word: one that is back is read whatever that says.)
        let back = roll.parked[row] && !parked;
        let revision = t.revision[r];
        if !t.is_away(r) && (back || roll.read_at[row] != Some(revision)) {
            roll.records_read += 1;
            let mut name = String::new();
            let mut fact = Fact::of(&t.props[r], |team| {
                name.push_str(team);
                UNKNOWN_SIDE
            });
            if fact.side == UNKNOWN_SIDE {
                fact.side = roll.side_id(&name);
            }
            roll.facts[row] = fact;
            let kit = Kit::of(&t.props[r]);
            if *roll.kits[row] != kit {
                roll.kits[row] = Arc::new(kit);
            }
            roll.meshes[row] = None;
            roll.read_at[row] = Some(revision);
            new = true;
        }
        let fact = roll.facts[row];
        // (No number is never the widest; nor is one below none.)
        roll.widest_sight = roll.widest_sight.max(fact.sight);
        roll.tallest = roll.tallest.max(fact.sprite_height);
        let size = fact.sprite_height.max(fact.sprite_width).max(64.0);
        roll.largest = roll.largest.max(size);
        let (pos, hidden) = (t.pos[r].to_array(), t.hidden(r));
        roll.parked[row] = parked;
        let in_need = || roll.needy.binary_search(&(row as u32)).is_ok();
        if flags & !MOVED != 0 && (fact.takes || in_need()) {
            roll.tell(Queue::Needs, row);
        }
        if parked || fact.dead {
            roll.living.take(row);
        } else {
            roll.living.put(Here {
                pos,
                row: row as u32,
                side: fact.side,
                non_hostile: fact.non_hostile,
                hidden,
            });
        }
        // Who hears of it: whoever what it was matters to.
        let table = &self.table;
        if new
            || !table.says(
                row,
                pos,
                hidden,
                t.disabled(r),
                parked,
                (fact.dead, fact.awake),
            )
        {
            roll.tell(Queue::Table, row);
            if !table.has(row, pos, parked, fact.side) {
                roll.tell(Queue::Displaced, row);
            }
        }
        if roll.noted[row] != (pos, fact.dead, hidden, !parked, fact.side) {
            roll.tell(Queue::Asked, row);
        }
        roll.tell(Queue::Wake, row);
        if new || fact.dead {
            roll.tell(Queue::Left, row);
        }
        if fact.dead || was_dead {
            roll.tell(Queue::Bodies, row);
        }
        self.sleepers.take(row);
        self.pace.changed(row, tier);
    }

    /// Whether the World is as it was when this last was asked, for who looks
    /// for a nearest enemy; it is noted as it is now.
    pub(crate) fn note_asked(&mut self, world: &World) -> bool {
        let mut same = true;
        while let Some(row) = self.roll.pop(Queue::Asked) {
            let t = &world.things;
            let Some(r) = t.row(self.roll.monsters[row]) else {
                continue;
            };
            let f = &self.roll.facts[row];
            let there = !self.roll.parked[row];
            let now = (t.pos[r].to_array(), f.dead, t.hidden(r), there, f.side);
            same &= std::mem::replace(&mut self.roll.noted[row], now) == now;
        }
        same
    }

    /// Every row as if it had been written to, from the next step on: a saved
    /// game was put back.
    pub fn stir_all(&mut self) {
        self.roll.strayed = true;
        self.roll.read_at.fill(None);
    }

    // -- what the AI writes of a monster itself -------------------------------

    /// `thing.properties[key] = value`; `note` puts in its fact what that
    /// makes of it.
    pub(crate) fn set_key(
        &mut self,
        world: &mut World,
        monster: Handle,
        key: &str,
        value: Value,
        note: impl FnOnce(&mut Fact),
    ) {
        self.roll.write(
            world,
            monster,
            |w| w.set_thing_property(monster, key, value),
            note,
        );
    }

    /// `_set_render_flag(thing, 'is_shooting', on)`.
    pub(crate) fn shoots(&mut self, world: &mut World, monster: Handle, on: bool) {
        let now = Some(f64::from(u8::from(on)));
        if self.fact(world, monster).shooting != now {
            self.set_key(world, monster, "is_shooting", Value::Bool(on), |f| {
                (f.has_shooting, f.shooting) = (true, now);
            });
        }
    }

    /// `thing.properties.pop('is_shooting', None)`.
    pub(crate) fn holds_fire(&mut self, world: &mut World, monster: Handle) {
        if self.fact(world, monster).has_shooting {
            self.roll.write(
                world,
                monster,
                |w| w.remove_thing_property(monster, "is_shooting"),
                |f| (f.has_shooting, f.shooting) = (false, None),
            );
        }
    }

    /// `thing.properties.pop('_aggro_target', None)`.
    pub(crate) fn forgives(&mut self, world: &mut World, monster: Handle) {
        self.roll.write(
            world,
            monster,
            |w| pop_prop(w, monster, "_aggro_target"),
            |f| f.aggro = Aggro::No,
        );
    }

    /// It has turned on `foe`.
    pub(crate) fn turns_on(&mut self, world: &mut World, monster: Handle, foe: Handle) {
        let key = Value::Int(owner_key(foe));
        self.set_key(world, monster, "_aggro_target", key, |f| {
            f.aggro = Aggro::On(foe);
        });
    }

    /// `thing.properties['awake'] = True`.
    pub(crate) fn wakes(&mut self, world: &mut World, monster: Handle) {
        self.set_key(world, monster, "awake", Value::Bool(true), |f| {
            f.awake = true;
        });
    }

    /// `_set_render_flag(thing, 'dead', True)`.
    pub(crate) fn dies(&mut self, world: &mut World, monster: Handle) {
        let say = |w: &mut World| set_render_flag(w, monster, "dead", Value::Bool(true));
        self.roll.write(world, monster, say, |f| f.dead = true);
    }

    /// `face_direction(thing, direction)`.
    pub(crate) fn faces(&mut self, world: &mut World, monster: Handle, x: f64, z: f64) {
        let was = self.fact(world, monster).angle;
        if let Some(angle) = facing::turned_to(was, x, z) {
            self.set_key(world, monster, "angle", Value::Float(angle), |f| {
                f.angle = angle;
            });
        }
    }

    /// `set_angle(monster, angle)`.
    pub(crate) fn turns_to(&mut self, world: &mut World, monster: Handle, angle: f64) {
        let was = self.fact(world, monster).angle;
        if let Some(angle) = facing::turned(was, angle) {
            self.set_key(world, monster, "angle", Value::Float(angle), |f| {
                f.angle = angle;
            });
        }
    }

    /// `_vel_y` of a dead one; false if it said so already.
    pub(crate) fn falls_at(&mut self, world: &mut World, monster: Handle, vel_y: f64) -> bool {
        let new = self.fact(world, monster).vel_y != Some(vel_y);
        if new {
            self.set_key(world, monster, "_vel_y", Value::Float(vel_y), |f| {
                (f.vel_y, f.falling) = (Some(vel_y), vel_y);
            });
        }
        new
    }

    /// The roll against one made from nothing (`rows`: which of it).
    #[cfg(debug_assertions)]
    pub(crate) fn check_roll(&self, world: &World, rows: impl Iterator<Item = usize>) {
        let t = &world.things;
        for row in rows {
            let h = self.roll.monsters[row];
            let Some(r) = t.row(h) else {
                assert!(self.roll.strayed, "a monster that went without a word");
                continue;
            };
            let parked = t.is_away(r) || t.tier_of(r) >= TIER_DORMANT;
            assert_eq!(self.roll.parked[row], parked, "parked, or not, unheard");
            let f = &self.roll.facts[row];
            if !parked {
                let now = Fact::of(&t.props[r], |name| self.roll.names[name]);
                // (As text: what is no number is not equal to itself.)
                let [f, now] = [f, &now].map(|f| format!("{f:?}"));
                assert_eq!(f, now, "a write to a monster that was not committed");
                assert_eq!(*self.roll.kits[row], Kit::of(&t.props[r]), "likewise");
            }
            let filed = self.roll.living.get(row).map(|h| (h.pos, h.side, h.hidden));
            let there = !parked && !f.dead;
            let want = there.then(|| (t.pos[r].to_array(), f.side, t.hidden(r)));
            assert_eq!(filed, want, "not filed where it is");
        }
    }
}
