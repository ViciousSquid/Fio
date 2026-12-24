//! Disk streaming: what Big World has parked far from the player is taken
//! out of memory, and is back before the player can be near it.
//!
//! Streaming ([`super`]) parks what is outside the cells round the player;
//! by itself that switches objects off and keeps every record. With a
//! [`Paging`] attached (every Big World map in Play, unless its switch
//! entity says `keep_in_memory`), a parked object's record, its entry in
//! the write log and (a monster) the AI's copy of it go to a file
//! ([`super::page_store`]) and are freed. The contract is that **Play is
//! the same, bit for bit, as with everything in memory**:
//!
//! * An object goes only while it is parked, and comes back exactly as it
//!   went (record, key order, write log) before the streaming switches it
//!   on. Its row in the World, its handle, its place in every order and its
//!   columns (position, size, flags, id, name) never go: nothing that lists,
//!   counts, finds or measures objects by those can tell.
//! * What reads a parked object's *record* must read the same from the
//!   stand-in left behind. So only objects whose record says nothing to
//!   anyone while parked may go ([`Paging::may_go`]): brushes made of
//!   nothing but shape and looks, lights, and monsters (whose stand-in
//!   keeps what the AI's table reads of a parked one). A door, a mover, a
//!   trigger, water, a gravity volume, a GUI screen, a path node, a logic
//!   entity, a physics body, a scenery model, a group's member: these stay.
//! * An object something else names (an I/O target, a parent, a patrol, a
//!   visgroup, a cutscene's actor: any string of the map or of a cutscene
//!   it plays that is its name or id) stays, so I/O never finds a stand-in.
//! * Parked solids still stand in the way of sight, bodies and distant
//!   monsters, as with everything in memory: the collision grid keeps its
//!   compact rows for them.
//! * Timing cannot show. Reading and decoding happen on the store's thread,
//!   asked for [`AHEAD`] units before an object can be switched on; one
//!   that is late is waited for. What a tick computes does not depend on
//!   when the disk answered.
//!
//! A player who is put elsewhere in one tick would have to wait, so what is
//! round the places known of beforehand is read ahead ([`Paging::know`]):
//! where one who is dead or falling out of the map starts again, and the far
//! side of each portal and teleport trigger a player is near. Only a jump
//! nobody could tell of (a script's, the console's) is waited for, and what
//! is switched on at once is read before what is further off.
//!
//! The rows stay because the editor's World is the one Play runs on: Stop
//! puts every record back.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use fio_json::{Key, Map, Value};
use fio_physics::SpatialGrid;
use fio_world::fasthash::{FastMap, FastSet};
use fio_world::spatial::{cells_in, cells_within, Cell};
use fio_world::{ObjectRef, World};

use super::page_store::{PageStore, Paged, Reply, Request, StoreOptions};
use super::{Cells, Filing, Players, NONE};
use crate::entity_table::SPRITE_INPUTS;
use crate::monsters::Monsters;
use crate::writes::WriteLog;

/// Where a paged out brush's middle is, in its stand-in, when that is not
/// its `pos`.
const CENTRE_KEY: &str = "_centre";

/// The middle of the brush in `row`, whose record is away.
pub(crate) fn centre_away(world: &World, row: usize) -> [f64; 3] {
    let kept = world.brushes.records[row]
        .get(CENTRE_KEY)
        .and_then(Value::as_vec3);
    kept.unwrap_or(world.brushes.pos[row].to_array())
}

/// How far beyond the cells that can be live records are read ahead.
pub const AHEAD: f64 = 512.0;
/// How much further one read stays.
const SLACK: f64 = 512.0;
/// The player's position is looked at again each time it has moved this far.
const STRIDE: f64 = 128.0;
/// A speed (units a second) from which where the player is heading is read
/// ahead too, and one above which the move was no movement but a teleport.
const FAST: f64 = 600.0;
const TELEPORT: f64 = 12_000.0;
/// Objects looked at to be taken out a tick: the world empties over the
/// first seconds of Play, not in one long tick.
const OUT_PER_TICK: usize = 512;
/// Objects whose strings are read a tick when `names` is gathered again.
const NAMED_PER_TICK: usize = 2048;
/// Objects asked for in one request.
const ASK: usize = 1024;

/// How the store is made, and where the map came from.
#[derive(Clone, Debug, Default)]
pub struct PagingOptions {
    pub store: StoreOptions,
    /// The map's file: where a record the store cannot give back is read
    /// again.
    pub map: Option<PathBuf>,
}

/// The ground `[x0, z0, x1, z1]` from which a player may be put at a place.
pub(crate) type Way = ([f64; 4], [f64; 2]);

/// Whether `p` is over the ground `from`, or no further than `reach` from it.
fn within(from: [f64; 4], p: &[f64; 3], reach: f64) -> bool {
    let dx = (from[0] - p[0]).max(p[0] - from[2]).max(0.0);
    let dz = (from[1] - p[2]).max(p[2] - from[3]).max(0.0);
    dx * dx + dz * dz <= reach * reach
}

/// Where a record is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Here,
    /// In the store.
    Away,
    /// In the store, and asked for.
    Asked,
}

#[derive(Clone, Copy, Debug, Default)]
struct State {
    phase: Phase,
    /// In `queue`.
    queued: bool,
    /// The number the answer to the last question carries.
    asked: u32,
}

/// What paging has done, for tests and measurements.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PagingCounts {
    /// Records away now.
    pub away: usize,
    /// Records ever taken out, and brought back.
    pub out: u64,
    pub back: u64,
    /// Times the simulation waited for a record that was late.
    pub waits: u64,
    /// Records the store could not give back.
    pub lost: u64,
    /// Bytes written and read, and the file's size.
    pub written: u64,
    pub read: u64,
    pub file: u64,
}

#[derive(Debug)]
pub(crate) struct Paging {
    store: PageStore,
    map: Option<PathBuf>,
    names: Names,
    /// The World has been edited from outside: `names` is gathered again
    /// before anything more goes.
    stale: bool,
    /// That, some objects a tick: the names so far, how many objects have
    /// been read, and the World's epoch, in which their rows stay theirs.
    /// (What the simulation writes meanwhile it might write after, too.)
    gathering: Option<(Names, usize, u64)>,
    /// Objects someone outside the simulation holds (the editor's
    /// selection), and names it has used: they stay.
    held: FastSet<ObjectRef>,
    kept: Vec<Box<str>>,
    /// The sky cycle drives lights by patterns of their names: all stay.
    lights_stay: bool,
    brushes: Vec<State>,
    things: Vec<State>,
    /// The cells whose objects are kept or brought to memory: those round
    /// the players, and those round the places they may be put.
    wanted: FastSet<Cell>,
    round: FastSet<Cell>,
    known: FastSet<Cell>,
    /// Where players are about to start again, as `known` was worked out for.
    starts: Vec<[f64; 3]>,
    /// The teleport triggers: the ground each covers and where it leads.
    teleports: Vec<Way>,
    /// Where the portals and triggers lead that a player was near.
    leads: Vec<[f64; 2]>,
    /// A player has moved since `known` was worked out.
    strode: bool,
    near: f64,
    far: f64,
    /// Where `wanted` was worked out for.
    at: Vec<[i64; 4]>,
    last: Vec<[f64; 2]>,
    /// Objects that may be ready to go.
    queue: VecDeque<ObjectRef>,
    arrived: FastMap<ObjectRef, Paged>,
    /// Objects away that differ from how they were authored.
    changed: FastSet<ObjectRef>,
    /// Monsters were taken out or brought back since the AI was last told.
    monsters: bool,
    notices: Vec<String>,
    /// The disk refused: everything comes back and stays.
    failed: bool,
    counts: PagingCounts,
}

/// The names and ids the map's strings may mean.
#[derive(Debug, Default)]
struct Names {
    words: FastSet<Box<str>>,
    /// Strings of more than one word, for names that have spaces.
    phrases: Vec<Box<str>>,
    /// Where each of the first `listed` phrases has a character that is no
    /// word's, by what it says from there on: `(phrase, byte)`. A name with
    /// such a character is found by its first, not by reading the phrases.
    breaks: Vec<(u32, u32)>,
    listed: usize,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

impl Names {
    fn add(&mut self, s: &str) {
        if s.is_empty() || self.words.contains(s) {
            return;
        }
        self.words.insert(s.into());
        if !s.contains(|c| !is_word(c)) {
            return;
        }
        for part in s.split(|c| !is_word(c)).filter(|p| !p.is_empty()) {
            if !self.words.contains(part) {
                self.words.insert(part.into());
            }
        }
        self.phrases.push(s.into());
    }

    /// Whether a string is `name`, has it for a word, or (a name that is more
    /// than a word) has it anywhere in it.
    fn holds(&mut self, name: &str) -> bool {
        if name.is_empty() || self.words.contains(name) {
            return !name.is_empty();
        }
        let Some(at) = name.find(|c| !is_word(c)) else {
            return false;
        };
        self.list();
        let (head, tail) = name.split_at(at);
        let from = |&(p, i): &(u32, u32)| self.phrases[p as usize].split_at(i as usize);
        let first = self.breaks.partition_point(|b| from(b).1 < tail);
        self.breaks[first..]
            .iter()
            .map(from)
            .take_while(|(_, after)| after.starts_with(tail))
            .any(|(before, _)| before.ends_with(head))
    }

    /// The phrases that came since the last look, in `breaks`.
    fn list(&mut self) {
        if self.listed == self.phrases.len() {
            return;
        }
        for (p, phrase) in self.phrases.iter().enumerate().skip(self.listed) {
            let breaks = phrase.char_indices().filter(|c| !is_word(c.1));
            self.breaks
                .extend(breaks.map(|(i, _)| (p as u32, i as u32)));
        }
        self.listed = self.phrases.len();
        let phrases = &self.phrases;
        let after = |&(p, i): &(u32, u32)| &phrases[p as usize][i as usize..];
        self.breaks.sort_unstable_by(|a, b| after(a).cmp(after(b)));
    }
}

fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::Str(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
        Value::Object(m) => m.iter().for_each(|(k, v)| {
            // An object may be keyed by names.
            out.push(k);
            strings(v, out);
        }),
        _ => {}
    }
}

/// Keys of a brush that is nothing but a shape and its looks: what one that
/// may go is made of. A key not here may mean anything, so it stays.
const PLAIN_BRUSH_KEYS: [&str; 31] = [
    "id",
    "name",
    "pos",
    "size",
    "geometry",
    "operation",
    "lock",
    "texture",
    "textures",
    "texture_scale",
    "texture_tiling",
    "plain_face_textures",
    "tint",
    "colour",
    "color",
    "shader",
    "uv_angle",
    "uv_natural",
    "uv_scale",
    "uv_shift",
    "original_pos",
    "glass_color",
    "glass_distortion",
    "glass_fresnel",
    "glass_opacity",
    "glass_refraction",
    "glass_roughness",
    "glow_color",
    "glow_intensity",
    "hidden",
    "disabled",
];

/// Keys that keep a light or a monster here when they say anything: what
/// moves it, groups it or makes it more than one of its kind.
const THING_STAYS: [&str; 11] = [
    "model_path",
    "parent",
    "parent_mover",
    "path_target",
    "brush_group",
    "group",
    "gui_faces",
    "bw_persistent",
    "cookie_enabled",
    "_cutscene_temporary",
    "io_connections",
];

/// What of a parked monster is still read: the AI's table (its team, dead or
/// not, hostile or not, its size), and whoever lists monsters by name.
const MONSTER_KEEPS: [&str; 20] = [
    "angle",
    "_sprite_up",
    "_wounds",
    "type",
    "name",
    "id",
    "lock",
    "team",
    "monster_type",
    "sprite_width",
    "sprite_height",
    "dead",
    "awake",
    "triggered",
    "wake_on_sight",
    "can_hear",
    "non_hostile",
    "health",
    "hidden",
    "disabled",
];

const LIGHT_KEEPS: [&str; 8] = [
    "sprite_size",
    "type",
    "name",
    "id",
    "lock",
    "state",
    "hidden",
    "disabled",
];

fn truthy(m: &Map, k: &str) -> bool {
    m.get(k).is_some_and(Value::truthy)
}

fn plain_brush(rec: &Map) -> bool {
    rec.iter().all(|(k, v)| {
        PLAIN_BRUSH_KEYS.contains(&k.as_str())
            // `is_trigger: false` and its like: written by tools, meaning
            // nothing (the key's presence means something for these two).
            || (k.starts_with("is_") && !matches!(k.as_str(), "is_mover" | "is_door") && !v.truthy())
    }) && rec.get("shader").and_then(Value::as_str) != Some("Water")
}

/// What a thing's stand-in keeps: `keys`, and what its sprite is chosen by
/// (the entity table is read whether or not a thing is drawn).
fn stand_in(rec: &Map, keys: &[&str]) -> Map {
    part_of(rec, &[keys, &SPRITE_INPUTS].concat())
}

fn part_of(rec: &Map, keys: &[&str]) -> Map {
    let kept: Vec<(Key, Value)> = rec
        .iter()
        .filter(|(k, _)| keys.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Map::from_unique_entries(kept)
}

/// The strings of the cutscene files the map's strings name.
fn add_cutscenes(names: &mut Names, root: &Path) {
    let files: Vec<Box<str>> = names
        .words
        .iter()
        .filter(|w| {
            w.len() > 5
                && w.get(w.len() - 5..)
                    .is_some_and(|e| e.eq_ignore_ascii_case(".json"))
        })
        .cloned()
        .collect();
    for f in files {
        let packed = fio_format::package_session::cutscene(root, &f);
        let own = |f: &str| fio_format::user_files::find(root, f);
        let loose = [own(&f), own(&format!("cutscenes/{f}"))];
        let loose = loose
            .iter()
            .filter_map(|p| fio_json::parse_bytes(&std::fs::read(p).ok()?).ok());
        for doc in packed.into_iter().chain(loose) {
            let mut found = Vec::new();
            strings(&doc, &mut found);
            found.into_iter().for_each(|s| names.add(s));
        }
    }
}

impl Paging {
    /// Every parked object far from the players is set to go over the coming
    /// ticks. An error when no file can be made.
    pub fn new(
        world: &World,
        cells: &Cells,
        root: &Path,
        options: &PagingOptions,
        players: Players,
        teleports: Vec<Way>,
    ) -> std::io::Result<Paging> {
        fio_prof::scope!("paging start");
        let store = PageStore::new(&options.store)?;
        let mut p = Paging {
            store,
            map: options.map.clone(),
            names: Names::default(),
            stale: false,
            gathering: None,
            held: FastSet::default(),
            kept: Vec::new(),
            lights_stay: false,
            brushes: vec![State::default(); cells.brush_handles.len()],
            things: vec![State::default(); cells.thing_handles.len()],
            wanted: FastSet::default(),
            round: FastSet::default(),
            known: FastSet::default(),
            starts: Vec::new(),
            teleports,
            leads: Vec::new(),
            strode: true,
            near: 0.0,
            far: 0.0,
            at: Vec::new(),
            last: Vec::new(),
            queue: VecDeque::new(),
            arrived: FastMap::default(),
            changed: FastSet::default(),
            monsters: false,
            notices: Vec::new(),
            failed: false,
            counts: PagingCounts::default(),
        };
        p.near = cells.deactivation_radius.max(0.0) + AHEAD;
        p.far = p.near + SLACK;
        p.gather_names(world, root, usize::MAX);
        p.look(cells, players);
        p.queue_all(cells);
        Ok(p)
    }

    /// Everything the map's strings may mean, with the whole World here:
    /// the strings of the next `most` objects. Whether that was all of them.
    fn gather_names(&mut self, world: &World, root: &Path, most: usize) -> bool {
        fio_prof::scope!("paging names");
        let begun = self.gathering.take().filter(|g| g.2 == world.epoch);
        let (mut names, from, epoch) = begun.unwrap_or_else(|| {
            let mut names = Names::default();
            // What any record says, but a thing's own name, id and kind. A
            // brush that may go names nothing.
            let mut found = Vec::new();
            for v in world.level_values() {
                strings(v, &mut found);
            }
            found.into_iter().for_each(|s| names.add(s));
            (names, 0, world.epoch)
        });
        // Read on every core, a run of objects at a time: the things, then
        // the brushes.
        const RUN: usize = 512;
        let (nt, nb) = (world.things.len(), world.brushes.len());
        let to = from.saturating_add(most).min(nt + nb);
        let read = fio_par::map_range((to - from).div_ceil(RUN), 2, |i| {
            let mut found = Vec::new();
            let first = from + i * RUN;
            for o in first..to.min(first + RUN) {
                if let Some(r) = o.checked_sub(nt) {
                    let rec = &world.brushes.records[r];
                    if plain_brush(rec) {
                        continue;
                    }
                    for (k, v) in rec.iter() {
                        if !matches!(k.as_str(), "name" | "id") {
                            strings(v, &mut found);
                        }
                    }
                } else {
                    for (k, v) in world.things.props[o].iter() {
                        if !matches!(k.as_str(), "name" | "id" | "type") {
                            strings(v, &mut found);
                        }
                    }
                    let io = world.things.io[o].iter();
                    io.for_each(|v| strings(v, &mut found));
                }
            }
            found.sort_unstable();
            found.dedup();
            found
        });
        read.into_iter().flatten().for_each(|s| names.add(s));
        if to < nt + nb {
            self.gathering = Some((names, to, epoch));
            return false;
        }
        add_cutscenes(&mut names, root);
        let sky = |r: usize| world.things.props[r].contains_key(crate::sky_cycle::PROPERTY);
        self.lights_stay = (0..world.things.len()).any(sky);
        self.kept.iter().for_each(|k| names.add(k));
        self.names = names;
        self.stale = false;
        true
    }

    /// Queue every object no wanted cell holds, a cell's objects together
    /// (they lie together in the file, and are read together).
    fn queue_all(&mut self, cells: &Cells) {
        let mut order: Vec<usize> = (0..cells.coords.len()).collect();
        order.sort_unstable_by_key(|&i| cells.coords[i]);
        for i in order {
            for &s in &cells.cell_brushes[i] {
                if let Some(h) = cells.brush_handle(s) {
                    self.left(cells, ObjectRef::Brush(h));
                }
            }
            for &s in cells.cell_things[i].iter().chain(&cells.cell_lights[i]) {
                if let Some(h) = cells.thing_handle(s) {
                    self.left(cells, ObjectRef::Thing(h));
                }
            }
        }
    }

    fn state(&mut self, o: ObjectRef) -> Option<&mut State> {
        match o {
            ObjectRef::Brush(h) => self.brushes.get_mut(h.slot as usize),
            ObjectRef::Thing(h) => self.things.get_mut(h.slot as usize),
        }
    }

    fn phase(&self, o: ObjectRef) -> Phase {
        let s = match o {
            ObjectRef::Brush(h) => self.brushes.get(h.slot as usize),
            ObjectRef::Thing(h) => self.things.get(h.slot as usize),
        };
        s.map_or(Phase::Here, |s| s.phase)
    }

    /// Whether some wanted cell holds `o`.
    fn is_wanted(&self, cells: &Cells, o: ObjectRef) -> bool {
        match o {
            ObjectRef::Brush(h) => match cells.brush_range.get(h.slot as usize) {
                Some(&range) => {
                    let (x0, z0, x1, z1) = range;
                    let many = (x1 - x0 + 1).saturating_mul(z1 - z0 + 1);
                    match many > self.wanted.len() as i64 {
                        true => self.wanted.iter().any(|&c| super::in_range(range, c)),
                        false => cells_in(range).any(|c| self.wanted.contains(&c)),
                    }
                }
                None => true,
            },
            ObjectRef::Thing(h) => match cells.filing.get(h.slot as usize) {
                Some(Filing::Point) => {
                    let id = cells.thing_cell[h.slot as usize];
                    id == NONE || self.wanted.contains(&cells.coords[id as usize])
                }
                Some(Filing::Light) => {
                    let filed = cells.light_cells.get(&h.slot);
                    filed.is_none_or(|(in_cells, ..)| {
                        in_cells.iter().any(|c| self.wanted.contains(c))
                    })
                }
                _ => true,
            },
        }
    }

    /// `o` may have left the wanted cells: it is queued to go, or what was
    /// asked for is no longer waited for.
    fn left(&mut self, cells: &Cells, o: ObjectRef) {
        if self.is_wanted(cells, o) {
            return;
        }
        let Some(s) = self.state(o) else { return };
        match s.phase {
            Phase::Here if !s.queued => {
                s.queued = true;
                self.queue.push_back(o);
            }
            Phase::Asked => {
                s.phase = Phase::Away;
                s.asked = s.asked.wrapping_add(1);
                self.arrived.remove(&o);
            }
            _ => {}
        }
    }

    /// Ask the store for what of `objects` is away.
    fn ask(&mut self, objects: impl IntoIterator<Item = ObjectRef>) {
        let mut batch = Vec::new();
        for o in objects {
            let Some(s) = self.state(o) else { continue };
            if s.phase != Phase::Away {
                continue;
            }
            s.phase = Phase::Asked;
            s.asked = s.asked.wrapping_add(1);
            batch.push((o, s.asked));
            if batch.len() == ASK {
                self.store.send(Request::Get(std::mem::take(&mut batch)));
            }
        }
        if !batch.is_empty() {
            self.store.send(Request::Get(batch));
        }
    }

    /// Once a tick: when a player has moved, work out again which cells
    /// are wanted; what comes into them is asked for, what leaves is queued.
    pub fn look(&mut self, cells: &Cells, players: Players) {
        fio_prof::scope!("paging look");
        while let Some(reply) = self.store.poll() {
            self.take(reply);
        }
        // Where each is, and where a fast one will be in a second.
        let mut ahead = [[0.0f64; 4]; super::play::MOST_PLACES];
        let ahead = &mut ahead[..players.len()];
        for (i, (to, p)) in ahead.iter_mut().zip(players).enumerate() {
            let (px, pz) = (p[0], p[2]);
            *to = [px, pz, px, pz];
            let Some([x, z]) = self.last.get(i) else {
                continue;
            };
            let (vx, vz) = (
                (px - x) / crate::session::TICK_DT,
                (pz - z) / crate::session::TICK_DT,
            );
            let speed = fio_physics::num::py_hypot(vx, vz);
            if speed > FAST && speed < TELEPORT {
                *to = [px, pz, px + vx, pz + vz];
            }
        }
        self.last.clear();
        self.last.extend(players.iter().map(|p| [p[0], p[2]]));
        let step = |v: f64| (v / STRIDE).floor() as i64;
        let at = ahead.iter().map(|a| a.map(step));
        if at.clone().eq(self.at.iter().copied()) || self.failed {
            return;
        }
        self.at.clear();
        self.at.extend(at);
        let within = |x, z, r| cells_within(&cells.ids, x, z, r, cells.cell_size);
        let mut now = FastSet::default();
        for &[px, pz, ax, az] in ahead.iter() {
            now.extend(within(px, pz, self.near));
            if (ax, az) != (px, pz) {
                now.extend(within(ax, az, self.near));
            }
            now.extend(
                within(px, pz, self.far)
                    .into_iter()
                    .filter(|c| self.round.contains(c)),
            );
        }
        self.round = now;
        self.strode = true;
        self.want(cells, players);
    }

    /// After [`Paging::look`]: players are about to start again at `starts`,
    /// and the portals lead as `portals` says. What a player would find
    /// there is read ahead. A compare until somebody has moved.
    pub fn know(
        &mut self,
        cells: &Cells,
        players: Players,
        starts: &[[f64; 3]],
        portals: impl Iterator<Item = Way>,
    ) {
        let moved = std::mem::take(&mut self.strode);
        if self.failed || !(moved || self.starts != starts) {
            return;
        }
        if self.starts != starts {
            self.starts = starts.to_vec();
        }
        let mut leads = Vec::new();
        for (from, to) in self.teleports.iter().copied().chain(portals) {
            let reach = match self.leads.contains(&to) {
                true => AHEAD + SLACK,
                false => AHEAD,
            };
            let near = players.iter().any(|p| within(from, p, reach));
            if near && !leads.contains(&to) {
                leads.push(to);
            }
        }
        self.leads = leads;
        // As far as cells are switched on round whoever sees furthest.
        let far = (0..players.len()).map(|i| cells.radii(i).0);
        // (Nobody lands on the spot to a unit.)
        let far = far.fold(0.0, f64::max) + STRIDE;
        let places = self.starts.iter().map(|s| [s[0], s[2]]);
        let known: FastSet<Cell> = places
            .chain(self.leads.iter().copied())
            .flat_map(|[x, z]| cells_within(&cells.ids, x, z, far, cells.cell_size))
            .collect();
        if known != self.known {
            self.known = known;
            self.want(cells, players);
        }
    }

    /// `wanted` is `round` and `known`: what comes into it is asked for,
    /// what leaves it is queued.
    fn want(&mut self, cells: &Cells, players: Players) {
        let now: FastSet<Cell> = self.round.union(&self.known).copied().collect();
        let mut coming: Vec<Cell> = now.difference(&self.wanted).copied().collect();
        let mut going: Vec<Cell> = self.wanted.difference(&now).copied().collect();
        coming.sort_unstable();
        going.sort_unstable();
        self.wanted = now;
        // What this very tick may switch on is read first.
        let (first, rest): (Vec<Cell>, Vec<Cell>) = coming
            .into_iter()
            .partition(|&c| cells.in_reach(c, players));
        self.ask_cells(cells, first);
        self.ask_cells(cells, rest);
        for c in going {
            let id = cells.ids[&c] as usize;
            for &s in &cells.cell_brushes[id] {
                if let Some(h) = cells.brush_handle(s) {
                    self.left(cells, ObjectRef::Brush(h));
                }
            }
            for &s in cells.cell_things[id].iter().chain(&cells.cell_lights[id]) {
                if let Some(h) = cells.thing_handle(s) {
                    self.left(cells, ObjectRef::Thing(h));
                }
            }
        }
    }

    fn ask_cells(&mut self, cells: &Cells, coming: Vec<Cell>) {
        let mut ask = Vec::new();
        for c in coming {
            let id = cells.ids[&c] as usize;
            for &s in &cells.cell_brushes[id] {
                ask.extend(cells.brush_handle(s).map(ObjectRef::Brush));
            }
            let things = cells.cell_things[id].iter().chain(&cells.cell_lights[id]);
            ask.extend(
                things
                    .filter_map(|&s| cells.thing_handle(s))
                    .map(ObjectRef::Thing),
            );
        }
        self.ask(ask);
    }

    /// What is called `name` (or has it for its id) stays from now on.
    pub fn stays(&mut self, name: &str) {
        self.kept.push(name.into());
        self.names.add(name);
    }

    /// `objects`, and nothing else, are held from outside: they stay here.
    pub fn hold(&mut self, cells: &Cells, objects: &[ObjectRef]) {
        let was = std::mem::replace(&mut self.held, objects.iter().copied().collect());
        for o in was {
            self.left(cells, o);
        }
    }

    pub fn holds(&self, objects: &[ObjectRef]) -> bool {
        self.held.len() == objects.len() && objects.iter().all(|o| self.held.contains(o))
    }

    /// The World is about to be changed by someone else than the
    /// simulation, all of it here.
    pub fn edited(&mut self) {
        self.stale = true;
        self.gathering = None;
    }

    /// The streaming has parked `o`, wherever it went.
    pub fn parked(&mut self, cells: &Cells, o: ObjectRef) {
        self.left(cells, o);
    }

    fn take(&mut self, reply: Reply) {
        match reply {
            Reply::Failed(why) => {
                self.failed = true;
                self.notices.push(format!(
                    "Disk streaming stopped: the disk would not take more ({why}). The world is kept in memory."
                ));
            }
            Reply::Got(found) => {
                for (o, asked, paged) in found {
                    let current = self
                        .state(o)
                        .is_some_and(|s| s.phase == Phase::Asked && s.asked == asked);
                    if current {
                        // One that did not read back whole is found by its
                        // absence of a write log entry and record: see
                        // `install`.
                        self.arrived.insert(
                            o,
                            paged.unwrap_or(Paged {
                                rec: Map::new(),
                                shape: None,
                                writes: None,
                            }),
                        );
                    }
                }
            }
        }
    }

    /// Whether the record of the parked object `o` says nothing to anyone
    /// until it is switched on again.
    fn may_go(&mut self, world: &World, o: ObjectRef) -> bool {
        if self.held.contains(&o) {
            return false;
        }
        match o {
            ObjectRef::Brush(h) => {
                let Some(r) = world.brushes.row(h) else {
                    return false;
                };
                let rec = &world.brushes.records[r];
                world.brushes.is_parked(r)
                    && plain_brush(rec)
                    && !self.names.holds(&world.brushes.ids[r])
                    && !rec
                        .get("name")
                        .and_then(Value::as_str)
                        .is_some_and(|n| self.names.holds(n))
            }
            ObjectRef::Thing(h) => {
                let t = &world.things;
                let Some(r) = t.row(h) else { return false };
                let p = &t.props[r];
                let kind = match &*t.kind[r] {
                    "light" => !self.lights_stay,
                    fio_ai::host::MONSTER_KIND => true,
                    _ => false,
                };
                kind && t.is_parked(r)
                    && t.io[r].is_empty()
                    && !THING_STAYS.iter().any(|k| truthy(p, k))
                    && !self.names.holds(&t.ids[r])
                    && !self.names.holds(&t.names[r])
            }
        }
    }

    /// Take out what is ready to go, some of it a tick. Between ticks.
    pub fn page_out(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        cells: &Cells,
        grid: &mut SpatialGrid,
        solver: &dyn fio_geometry::brush::Solver,
        monsters: &Monsters,
        root: &Path,
    ) {
        if self.failed || self.queue.is_empty() || log.has_pending() {
            return;
        }
        if self.stale {
            if world.away() > 0 {
                return; // the next change from outside brings them back
            }
            if !self.gather_names(world, root, NAMED_PER_TICK) {
                return;
            }
        }
        fio_prof::scope!("page out");
        let mut batch = Vec::new();
        for _ in 0..OUT_PER_TICK.min(self.queue.len()) {
            let Some(o) = self.queue.pop_front() else {
                break;
            };
            if let Some(s) = self.state(o) {
                s.queued = false;
            }
            if self.phase(o) != Phase::Here || self.is_wanted(cells, o) || !self.may_go(world, o) {
                continue;
            }
            let written = log.writes(o).map_or(&[][..], |w| &w.keys);
            let mut changed = written.iter().any(|(_, w)| w.original != w.last);
            let paged = match o {
                ObjectRef::Brush(h) => {
                    let Some(r) = world.brushes.row(h) else {
                        continue;
                    };
                    let rec = &world.brushes.records[r];
                    grid.settle(h, rec, world.brushes.revision[r]);
                    let mut stand_in = part_of(rec, &["name", "hidden", "lock"]);
                    // A shape need not have its middle at its `pos`.
                    let b = fio_geometry::placement::authored_box(rec, solver);
                    let centre = [b[0], b[1], b[2]];
                    if world.brushes.pos[r].to_array() != centre {
                        stand_in
                            .insert(CENTRE_KEY, Value::Array(centre.map(Value::Float).to_vec()));
                    }
                    world.page_out_brush(h, stand_in).map(|rec| (rec, None))
                }
                ObjectRef::Thing(h) => {
                    let Some(r) = world.things.row(h) else {
                        continue;
                    };
                    let p = &world.things.props[r];
                    changed |= log.has_moved(h);
                    let monster = &*world.things.kind[r] == fio_ai::host::MONSTER_KIND;
                    if monster && !monsters.settled(world, h) {
                        self.left(cells, o); // next time
                        continue;
                    }
                    let stand_in = stand_in(
                        p,
                        if monster {
                            &MONSTER_KEEPS
                        } else {
                            &LIGHT_KEEPS
                        },
                    );
                    if monster {
                        self.monsters = true;
                    }
                    world
                        .page_out_thing(h, stand_in)
                        .map(|(p, shape)| (p, Some(shape)))
                }
            };
            let Some((rec, shape)) = paged else { continue };
            if changed {
                self.changed.insert(o);
            }
            if let Some(s) = self.state(o) {
                s.phase = Phase::Away;
            }
            let writes = log.take_writes(o);
            batch.push((o, Paged { rec, shape, writes }));
        }
        self.counts.out += batch.len() as u64;
        if !batch.is_empty() {
            self.store.send(Request::Put(batch));
        }
    }

    /// Bring back what of `objects` is away, waiting for the store where it
    /// has not answered yet.
    pub fn bring(
        &mut self,
        world: &mut World,
        log: &mut WriteLog,
        cells: &Cells,
        objects: &[ObjectRef],
    ) {
        if world.away() == 0 {
            return;
        }
        self.ask(objects.iter().copied());
        let mut waited = None;
        for &o in objects {
            if self.phase(o) != Phase::Asked {
                continue;
            }
            let paged = loop {
                if let Some(p) = self.arrived.remove(&o) {
                    break p;
                }
                if waited.is_none() {
                    waited = Some(fio_prof::Scope::new("waiting for the disk"));
                    self.counts.waits += 1;
                }
                let reply = self.store.wait();
                self.take(reply);
            };
            self.install(world, log, o, paged);
            // One brought back for itself (a save), not for the player.
            self.left(cells, o);
        }
    }

    fn install(&mut self, world: &mut World, log: &mut WriteLog, o: ObjectRef, paged: Paged) {
        let paged = if paged.rec.is_empty() {
            self.recover(world, o)
        } else {
            paged
        };
        match o {
            ObjectRef::Brush(h) => {
                world.page_in_brush(h, paged.rec);
            }
            ObjectRef::Thing(h) => {
                self.monsters |= world
                    .things
                    .row(h)
                    .is_some_and(|r| &*world.things.kind[r] == fio_ai::host::MONSTER_KIND);
                world.page_in_thing(h, paged.rec, paged.shape.unwrap_or_default());
            }
        }
        if let Some(w) = paged.writes {
            log.put_writes(o, w);
        }
        self.changed.remove(&o);
        if let Some(s) = self.state(o) {
            s.phase = Phase::Here;
        }
        self.counts.back += 1;
    }

    /// The store could not give `o` back (a damaged file): as the map file
    /// has it; failing that, what the World's columns still say.
    fn recover(&mut self, world: &World, o: ObjectRef) -> Paged {
        self.counts.lost += 1;
        if self.counts.lost == 1 {
            self.notices.push(
                "Disk streaming: part of the parked world could not be read back; what is missing is put back as the map file has it. Check the disk."
                    .into(),
            );
        }
        let (key, id) = match o {
            ObjectRef::Brush(h) => (
                "brushes",
                world.brushes.row(h).map(|r| world.brushes.ids[r].clone()),
            ),
            ObjectRef::Thing(h) => (
                "things",
                world.things.row(h).map(|r| world.things.ids[r].clone()),
            ),
        };
        let id = id.unwrap_or_default();
        let mut doc = self
            .map
            .as_ref()
            .and_then(|m| std::fs::read(m).ok())
            .and_then(|b| fio_json::parse_bytes(&b).ok());
        let id_of = |v: &Value| -> Option<String> {
            let v = if key == "things" {
                v.get("properties")?
            } else {
                v
            };
            v.get("id")?.as_str().map(String::from)
        };
        // (The map's ids were put right as it opened; the file's may not be.)
        let has = |d: &Value| {
            d.get(key)
                .and_then(Value::as_array)
                .is_some_and(|a| a.iter().any(|v| id_of(v).as_deref() == Some(&*id)))
        };
        if let Some(level) = doc
            .as_mut()
            .filter(|d| !has(d))
            .and_then(Value::as_object_mut)
        {
            fio_world::ids::mend(level);
        }
        let saved = doc
            .as_ref()
            .and_then(|d| {
                d.get(key)?
                    .as_array()?
                    .iter()
                    .find(|v| !id.is_empty() && id_of(v).as_deref() == Some(&*id))
            })
            .and_then(Value::as_object);
        let (rec, shape) = match (o, saved) {
            (ObjectRef::Brush(_), Some(rec)) => (rec.clone(), None),
            (ObjectRef::Thing(_), Some(rec)) => {
                let (props, shape) = World::split_record(rec);
                (props, Some(shape))
            }
            (ObjectRef::Brush(h), None) => {
                let r = world
                    .brushes
                    .row(h)
                    .expect("only a live brush is brought back");
                let mut m = world.brushes.records[r].clone();
                m.remove(CENTRE_KEY);
                m.insert("id", Value::Str(id.into()));
                m.insert("pos", Value::vec3(world.brushes.pos[r].to_array()));
                m.insert("size", Value::vec3(world.brushes.size[r].to_array()));
                (m, None)
            }
            (ObjectRef::Thing(h), None) => {
                let r = world
                    .things
                    .row(h)
                    .expect("only a live thing is brought back");
                let m = world.things.props[r].clone();
                let mut shape = Map::new();
                shape.insert("type", Value::Str(world.things.kind[r].to_string()));
                (m, Some(shape))
            }
        };
        Paged {
            writes: None,
            rec,
            shape,
        }
    }

    /// Bring everything back (Stop, an edit, a load, a console command).
    pub fn bring_all(&mut self, world: &mut World, log: &mut WriteLog, cells: &Cells) {
        if world.away() == 0 {
            return;
        }
        fio_prof::scope!("page in all");
        let brushes = (0..world.brushes.len())
            .filter(|&r| world.brushes.is_away(r))
            .map(|r| ObjectRef::Brush(world.brushes.handle(r)));
        let things = (0..world.things.len())
            .filter(|&r| world.things.is_away(r))
            .map(|r| ObjectRef::Thing(world.things.handle(r)));
        let all: Vec<ObjectRef> = brushes.chain(things).collect();
        self.bring(world, log, cells, &all);
        debug_assert_eq!(world.away(), 0);
    }

    /// The objects away that differ from how they were authored: what a
    /// save has to see.
    pub fn changed(&self) -> Vec<ObjectRef> {
        self.changed.iter().copied().collect()
    }

    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Whether monsters went or came since this was last asked.
    pub fn take_monsters(&mut self) -> bool {
        std::mem::take(&mut self.monsters)
    }

    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// Nothing is queued to go, and the store has worked off everything.
    pub fn settled(&self) -> bool {
        self.queue.is_empty() && self.store.idle()
    }

    pub fn counts(&self, world: &World) -> PagingCounts {
        let s = &self.store.stats;
        PagingCounts {
            away: world.away(),
            written: s.written.load(Ordering::Relaxed),
            read: s.read.load(Ordering::Relaxed),
            file: s.file.load(Ordering::Relaxed),
            ..self.counts
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Letters of more than one byte where a file's ending would be.
    #[test]
    fn a_name_with_spaces_is_found_wherever_a_phrase_has_it() {
        let mut names = Names::default();
        names.add("open the old gate now");
        assert!(names.holds("old gate") && names.holds("gate") && !names.holds(""));
        assert!(!names.holds("red lamp") && !names.holds("red lamp"));
        assert_eq!(names.listed, 1);
        names.add("light the red lamp");
        assert!(names.holds("red lamp") && names.holds("old gate"));
        assert_eq!(names.listed, 2);
        // As reading every phrase through would have it.
        let said = [
            "Rooms/Halls/D5EA_InTray",
            "Rooms/Halls/Col_4_-476",
            "a.b.c",
            "é 漢 🙂 x",
            "!player",
            "  two  spaces ",
            "gate.",
        ];
        said.iter().for_each(|s| names.add(s));
        let phrases = names.phrases.clone();
        let mut found = 0;
        for s in phrases
            .iter()
            .map(|p| &**p)
            .chain(["D5EA/Halls", "c.b", " é"])
        {
            let ends: Vec<usize> = s.char_indices().map(|c| c.0).chain([s.len()]).collect();
            for (i, &from) in ends.iter().enumerate() {
                for &to in &ends[i + 1..] {
                    for name in [s[from..to].to_string(), format!("{}/", &s[from..to])] {
                        let read = names.words.contains(&*name)
                            || name.contains(|c| !is_word(c))
                                && phrases.iter().any(|p| p.contains(&*name));
                        assert_eq!(names.holds(&name), read, "{name:?}");
                        found += usize::from(read);
                    }
                }
            }
        }
        assert!(found > 500, "{found}");
    }

    /// What the loops left here cost beside the other way, microseconds
    /// (DATA_LAYOUT.md, "Streaming's waits"). Built for release:
    /// `cargo test --release -p fio-sim --lib -- --ignored --nocapture ways_and_names`.
    #[test]
    #[ignore]
    fn what_the_ways_and_names_cost() {
        let time = |f: &mut dyn FnMut() -> usize| {
            let mut took: Vec<f64> = (0..41)
                .map(|_| {
                    let from = std::time::Instant::now();
                    (0..100).for_each(|_| _ = std::hint::black_box(f()));
                    from.elapsed().as_secs_f64() * 1e4
                })
                .collect();
            took.sort_by(f64::total_cmp);
            took[20]
        };
        println!("ways: | all looked at | filed by cell");
        for n in [10, 100, 1000, 10_000] {
            let ways: Vec<Way> = (0..n)
                .map(|i| {
                    let (x, z) = ((i % 100) as f64 * 700.0, (i / 100) as f64 * 700.0);
                    ([x, z, x + 64.0, z + 64.0], [x, z])
                })
                .collect();
            let mut filed: FastMap<Cell, Vec<usize>> = FastMap::default();
            for (i, w) in ways.iter().enumerate() {
                let cell = fio_world::spatial::cell_of_point(w.0[0], w.0[1], 512.0);
                filed.entry(cell).or_default().push(i);
            }
            let p = [350.0, 0.0, 350.0];
            let mut all = || ways.iter().filter(|w| within(w.0, &p, AHEAD)).count();
            let mut some = || {
                let round = (-1..=2).flat_map(|x| (-1..=2).map(move |z| (x, z)));
                let near = round.filter_map(|c| filed.get(&c)).flatten();
                near.filter(|&&i| within(ways[i].0, &p, AHEAD)).count()
            };
            println!(
                "{n:>6} | {:>8.3} | {:>8.3}",
                time(&mut all),
                time(&mut some)
            );
        }
        println!("phrases: | read through | found by a break | listing them, once");
        for n in [10, 100, 1000, 10_000] {
            let mut names = Names::default();
            (0..n).for_each(|i| names.add(&format!("Rooms/Halls/D{i}_Light Dark")));
            let from = std::time::Instant::now();
            names.list();
            let listed = from.elapsed().as_secs_f64() * 1e6;
            let phrases = names.phrases.clone();
            let name = "Rooms/Office/Desk_7";
            let mut read = || phrases.iter().filter(|p| p.contains(name)).count();
            let read = time(&mut read);
            let found = time(&mut || usize::from(names.holds(name)));
            println!("{n:>6} | {read:>8.3} | {found:>8.3} | {listed:>8.1}");
        }
    }

    #[test]
    fn a_name_in_any_letters_names_no_cutscene() {
        let mut names = Names::default();
        for s in ["é漢🙂", "漢漢", "é.json", "x漢json", "🙂🙂🙂"] {
            names.add(s);
        }
        let before = names.words.len();
        add_cutscenes(&mut names, Path::new("/nowhere"));
        assert_eq!(names.words.len(), before);
    }
}
