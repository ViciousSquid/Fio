//! The `World`: one live world shared by editor, simulation and renderer.

use crate::journal::{Cursor, Drained, Journal};
use crate::slots::{Handle, Turns};
use crate::store::{BrushStore, Parked, ThingStore};
use fio_format::ids::{is_official, official};
use fio_json::{Map, Value};
use fio_math::DVec3;
use std::collections::{HashMap, VecDeque};

/// What an id names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectRef {
    Brush(Handle),
    Thing(Handle),
}

/// Edit or Play. Play runs the simulation *on this same world*; nothing is
/// exported, and the editor may keep editing while it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Edit,
    Play,
}

#[derive(Debug, Default)]
pub struct World {
    pub brushes: BrushStore,
    pub things: ThingStore,
    /// Change journals, one per store (rows are store-local slots).
    pub brush_journal: Journal,
    pub thing_journal: Journal,
    /// Every top-level map key other than `brushes`/`things`, in file order,
    /// with placeholders marking where those two sat so saves keep key order.
    level_extra: Map,
    /// Names what the map's terrain keys hold: see [`World::terrain_stamp`].
    terrain_stamp: u64,
    /// How often `visgroups` or `cordon` has changed.
    groups_stamp: u64,
    /// Whose each id is: one object's, always ([`World::own_id`]).
    id_index: HashMap<Box<str>, ObjectRef>,
    pub mode: Mode,
    /// `[Settings] physics_mode = off`, for the Play that starts next: no
    /// body is made, and a prop_physics is scenery (`session_runtime.
    /// physics_enabled`).
    pub physics_off: bool,
    /// The Play that starts next keeps its I/O lines for the Debug Console,
    /// from its first output on (a Play nobody reads makes none).
    pub log_io: bool,
    /// Big World is switched off (Plugins menu), for the Play that starts
    /// next: the whole map is active.
    pub streaming_off: bool,
    /// The Play that starts next files a light volume in the one cell of its
    /// middle, as Python does, and not in every cell its box reaches
    /// (`fio_sim::streaming`): for a Play held against Python's recordings.
    pub light_volumes_as_python: bool,
    /// Bumped by any structural change (add/remove), for cheap staleness checks.
    pub epoch: u64,
    /// Bumped whenever a thing is added or removed. A count of things cannot
    /// tell that one left and another came in the same tick.
    pub thing_epoch: u64,
    /// The last things that came (`true`) or went, one for each step of
    /// `thing_epoch` ([`World::things_since`]).
    passed: VecDeque<(Handle, bool)>,
    /// `thing_epoch` at the last change those do not tell.
    untold: u64,
    /// Records away ([`World::page_out_brush`]).
    away: usize,
    /// The brushes whose record went away, for whoever keeps something made
    /// from one.
    pub paged_out: crate::change_log::ChangeLog<Handle>,
}

/// A raw entity record taken apart into the store's columns: type, pos,
/// properties, io_connections, and the record's own layout (key order, pos
/// spelling, extra keys) with `properties`/`io_connections` as placeholders.
fn split_thing_record(mut rec: Map) -> (String, DVec3, Map, Vec<Value>, Map) {
    let kind = rec
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let pos = rec
        .get("pos")
        .and_then(Value::as_vec3)
        .map(DVec3::from_array)
        .unwrap_or(DVec3::ZERO);
    let mut take = |key: &str| rec.get_mut(key).map(std::mem::take);
    let props = match take("properties") {
        Some(Value::Object(p)) => p,
        _ => Map::new(),
    };
    let io = match take("io_connections") {
        Some(Value::Array(io)) => io,
        _ => Vec::new(),
    };
    (kind, pos, props, io, rec)
}

/// Objects about to be removed together.
struct Going {
    /// In the order they were named, each once.
    hs: Vec<Handle>,
    /// Their rows, ascending.
    rows: Vec<usize>,
    /// For each of `hs`: which of `rows` is its, and the row it has when its
    /// turn comes.
    turns: Vec<(usize, usize)>,
}

impl Going {
    /// Those of `hs` that `row` finds among `len`.
    fn of(hs: &[Handle], len: usize, row: impl Fn(Handle) -> Option<usize>) -> Going {
        let named = hs.iter().filter_map(|&h| Some((h, row(h)?)));
        if let [_] = hs {
            let (hs, rows): (Vec<_>, Vec<_>) = named.unzip();
            let turns = rows.iter().map(|&r| (0, r)).collect();
            return Going { hs, rows, turns };
        }
        let mut seen = std::collections::HashSet::new();
        let (hs, at): (Vec<_>, Vec<_>) = named.filter(|n| seen.insert(n.1)).unzip();
        let mut rows = at.clone();
        rows.sort_unstable();
        let mut left = Turns::new(len);
        let turns = at
            .into_iter()
            .map(|r| (rows.partition_point(|&x| x < r), left.take_row(r)))
            .collect();
        Going { hs, rows, turns }
    }

    /// `recs`, in the order of `rows`, in the order of `hs`: each with the
    /// row it had when its turn came.
    fn in_turn(&self, recs: Vec<Map>) -> Vec<(usize, Map)> {
        let mut recs: Vec<Option<Map>> = recs.into_iter().map(Some).collect();
        (self.turns.iter())
            .map(|&(i, row)| (row, recs[i].take().expect("each once")))
            .collect()
    }
}

/// Where rows inserted at `rows` one after another into `len` end up.
fn settled(len: usize, rows: impl ExactSizeIterator<Item = usize>) -> Vec<usize> {
    let mut to: Vec<usize> = rows.enumerate().map(|(i, r)| r.min(len + i)).collect();
    // Nothing moves the last one again; the one before it only the last ...
    let mut left = Turns::new(len + to.len());
    for r in to.iter_mut().rev() {
        *r = left.take_nth(*r);
    }
    to
}

const BRUSHES: &str = "brushes";
const THINGS: &str = "things";
/// How many comings and goings of things are remembered: more than a tick
/// has, unless a map is put in or taken out, and then all are looked at.
const PASSED_KEPT: usize = 256;

/// The keys [`World::terrain_stamp`] names.
const TERRAIN_KEYS: [&str; 2] = ["terrain_data", "additional_terrains"];

/// A number no other call gives.
fn next_stamp() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[derive(Debug, PartialEq)]
pub enum LoadError {
    NotAnObject,
    BadList(&'static str),
    BadRecord(&'static str, usize),
}

/// A brush record as `_serialize_brushes` writes it: its connections, if
/// it has any, are the last key.
pub fn saved_brush(mut rec: Map) -> Map {
    if let Some(conns) = rec.remove("io_connections") {
        if conns.as_array().is_none_or(|a| !a.is_empty()) {
            rec.insert("io_connections", conns);
        }
    }
    rec
}

impl World {
    pub fn new() -> Self {
        Self::default()
    }

    /// Populate from an already validated and migrated level document.
    /// Version migration and validation are `fio-format`'s job; this only
    /// takes the document apart losslessly.
    pub fn from_level(level: &Value) -> Result<World, LoadError> {
        Self::from_level_owned(level.clone())
    }

    /// [`World::from_level`] taking the document: its records move into
    /// the stores instead of being copied (loading a map).
    pub fn from_level_owned(level: Value) -> Result<World, LoadError> {
        let Value::Object(doc) = level else {
            return Err(LoadError::NotAnObject);
        };
        let mut w = World::new();
        let list = |v: Value, key: &'static str| match v {
            Value::Null => Ok(Vec::new()),
            Value::Array(a) => Ok(a),
            _ => Err(LoadError::BadList(key)),
        };
        for (k, v) in doc {
            match k.as_str() {
                BRUSHES => {
                    for (i, b) in list(v, BRUSHES)?.into_iter().enumerate() {
                        let Value::Object(mut rec) = b else {
                            return Err(LoadError::BadRecord(BRUSHES, i));
                        };
                        // (A map saved during Play by an older Fio.)
                        crate::spatial::forget_streaming(&mut rec);
                        w.add_brush(rec);
                    }
                    w.level_extra.insert(BRUSHES, Value::Null);
                }
                THINGS => {
                    for (i, t) in list(v, THINGS)?.into_iter().enumerate() {
                        let Value::Object(mut rec) = t else {
                            return Err(LoadError::BadRecord(THINGS, i));
                        };
                        if let Some(p) = rec.get_mut("properties").and_then(Value::as_object_mut) {
                            crate::spatial::forget_streaming(p);
                        }
                        w.add_thing(rec);
                    }
                    w.level_extra.insert(THINGS, Value::Null);
                }
                _ => {
                    if TERRAIN_KEYS.contains(&k.as_str()) {
                        w.terrain_stamp = next_stamp();
                    }
                    w.level_extra.insert(k, v);
                }
            }
        }
        Ok(w)
    }

    /// The level document, keys in their loaded order.
    pub fn to_level(&self) -> Value {
        self.level_with(self.brushes_value(), self.things_value())
    }

    /// [`World::to_level`] with the brush and thing lists given: the
    /// document's other keys, and its order.
    pub fn level_with(&self, brushes: Value, things: Value) -> Value {
        let (mut brushes, mut things) = (Some(brushes), Some(things));
        let mut out = Map::with_capacity(self.level_extra.len() + 2);
        for (k, v) in self.level_extra.iter() {
            let v = match k.as_str() {
                BRUSHES => brushes.take(),
                THINGS => things.take(),
                _ => Some(v.clone()),
            };
            if let Some(v) = v {
                out.insert(k.clone(), v);
            }
        }
        for (k, v) in [(BRUSHES, brushes), (THINGS, things)] {
            if let Some(v) = v {
                out.insert(k, v);
            }
        }
        Value::Object(out)
    }

    /// A world holding only the given brush and thing rows (in the order
    /// given), with every other top-level key of the level: the window a
    /// streamed map's editor works in (`fio_sim::streaming::edit_view`).
    /// Costs what it copies, not the size of this world.
    pub fn subset(&self, brush_rows: &[usize], thing_rows: &[usize]) -> World {
        let mut w = World::new();
        w.level_extra = self.level_extra.clone();
        self.all_here();
        w.terrain_stamp = self.terrain_stamp;
        for &r in brush_rows {
            w.add_brush(self.brushes.records[r].clone());
        }
        for &r in thing_rows {
            w.add_thing_record(&self.thing_record(r));
        }
        w
    }

    /// Take a brush's record away, `stand_in` left in its place: the row,
    /// its handle and its columns stay as they are, and nobody is told
    /// (nothing about the brush has changed). For a system that keeps the
    /// record elsewhere and brings it back ([`World::page_in_brush`]) before
    /// anything reads or writes it. `None` when it is already away.
    pub fn page_out_brush(&mut self, h: Handle, stand_in: Map) -> Option<Map> {
        let r = self.brushes.row(h).filter(|&r| !self.brushes.away[r])?;
        self.brushes.away[r] = true;
        self.away += 1;
        self.paged_out.note(h);
        self.paged_out.trim(0);
        Some(std::mem::replace(&mut self.brushes.records[r], stand_in))
    }

    /// Put back the record [`World::page_out_brush`] took.
    pub fn page_in_brush(&mut self, h: Handle, rec: Map) -> bool {
        let Some(r) = self.brushes.row(h).filter(|&r| self.brushes.away[r]) else {
            return false;
        };
        self.brushes.away[r] = false;
        self.away -= 1;
        self.brushes.records[r] = rec;
        self.brushes.file(r);
        true
    }

    /// [`World::page_out_brush`] for a thing: its properties and its
    /// record's layout. One with I/O connections stays.
    pub fn page_out_thing(&mut self, h: Handle, stand_in: Map) -> Option<(Map, Map)> {
        let r = self.things.row(h)?;
        let t = &mut self.things;
        if t.away[r] || !t.io[r].is_empty() {
            return None;
        }
        t.away[r] = true;
        self.away += 1;
        let props = std::mem::replace(&mut t.props[r], stand_in);
        Some((props, std::mem::take(&mut t.shape[r])))
    }

    /// Put back what [`World::page_out_thing`] took.
    pub fn page_in_thing(&mut self, h: Handle, props: Map, shape: Map) -> bool {
        let Some(r) = self.things.row(h).filter(|&r| self.things.away[r]) else {
            return false;
        };
        self.things.away[r] = false;
        self.away -= 1;
        self.things.props[r] = props;
        self.things.shape[r] = shape;
        self.things.file(r);
        true
    }

    /// A thing's raw record taken apart as [`World::page_out_thing`] gives
    /// it: its properties, and its layout.
    pub fn split_record(rec: &Map) -> (Map, Map) {
        let (_, _, props, _, shape) = split_thing_record(rec.clone());
        (props, shape)
    }

    /// How many objects' records are away.
    pub fn away(&self) -> usize {
        self.away
    }

    /// Every top-level map key other than `brushes`/`things`.
    pub fn level_values(&self) -> impl Iterator<Item = &Value> {
        self.level_extra.values()
    }

    /// A document of stand-ins would be a map with its objects gone.
    fn all_here(&self) {
        assert!(
            self.away == 0,
            "{} records are away: bring them back first",
            self.away
        );
    }

    fn brushes_value(&self) -> Value {
        self.all_here();
        Value::Array(
            self.brushes
                .records
                .iter()
                .cloned()
                .map(Value::Object)
                .collect(),
        )
    }

    fn things_value(&self) -> Value {
        self.all_here();
        let s = &self.things;
        Value::Array(
            (0..s.len())
                .map(|r| Value::Object(self.thing_record(r)))
                .collect(),
        )
    }

    /// One entity as its map record. Raw form: `type`, `pos`, `properties`,
    /// `io_connections` plus any other keys the record carried, in order.
    pub fn thing_record(&self, row: usize) -> Map {
        let s = &self.things;
        self.thing_record_with(row, s.pos[row], s.props[row].clone())
    }

    /// [`World::thing_record`] with `pos` and `props` in place of the
    /// row's own.
    pub fn thing_record_with(&self, row: usize, pos: DVec3, props: Map) -> Map {
        let s = &self.things;
        let mut rec = s.shape[row].clone();
        if let Some(Value::Array(p)) = rec.get_mut("pos") {
            // Keep the authored int/float spelling when the value is unchanged.
            let same = p.len() == 3
                && p.iter()
                    .zip(pos.to_array())
                    .all(|(a, b)| a.as_f64() == Some(b));
            if !same {
                *p = pos.to_array().iter().map(|x| Value::Float(*x)).collect();
            }
        } else {
            rec.insert("pos", Value::vec3(pos.to_array()));
        }
        rec.insert("properties", Value::Object(props));
        if rec.contains_key("io_connections") || !s.io[row].is_empty() {
            rec.insert("io_connections", Value::Array(s.io[row].clone()));
        }
        rec
    }

    /// `id`, if nobody has it; another object's, or its UUID written another
    /// way: `Some`, one made from it that nobody has. No two objects of a World
    /// ever share an id, whoever puts them there: two would be one to all that
    /// goes by it (a connection, a saved game, the streaming's file).
    fn own_id(&self, id: &str) -> Option<String> {
        let held = |id: &str| self.id_index.contains_key(id);
        let taken = !id.is_empty()
            && (held(id) || !is_official(id) && official(id).is_some_and(|other| held(&other)));
        taken.then(|| crate::ids::free(id, 1, held))
    }

    /// [`World::own_id`] for a record about to join, or whose object has had
    /// no id until now.
    fn own_id_in(&self, rec: &mut Map) {
        let own = rec
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| self.own_id(id));
        if let Some(own) = own {
            rec.insert("id", Value::Str(own));
        }
    }

    pub fn add_brush(&mut self, mut record: Map) -> Handle {
        self.own_id_in(&mut record);
        let id: Option<Box<str>> = record.get("id").and_then(Value::as_str).map(Into::into);
        let h = self.brushes.push(record, &mut self.brush_journal);
        if let Some(id) = id {
            self.file_id(&id, ObjectRef::Brush(h));
        }
        self.epoch += 1;
        h
    }

    /// Add an entity from its raw map record (`type`/`pos`/`properties`/...).
    pub fn add_thing_record(&mut self, rec: &Map) -> Handle {
        self.add_thing(rec.clone())
    }

    /// [`World::add_thing_record`] taking the record.
    pub fn add_thing(&mut self, rec: Map) -> Handle {
        let (kind, pos, mut props, io, shape) = split_thing_record(rec);
        self.own_id_in(&mut props);
        let id: Option<Box<str>> = props.get("id").and_then(Value::as_str).map(Into::into);
        let h = self
            .things
            .push(&kind, pos, props, io, shape, &mut self.thing_journal);
        if let Some(id) = id {
            self.file_id(&id, ObjectRef::Thing(h));
        }
        self.passed(h, true);
        h
    }

    fn passed(&mut self, h: Handle, came: bool) {
        self.epoch += 1;
        self.thing_epoch += 1;
        if self.passed.len() == PASSED_KEPT {
            self.passed.pop_front();
        }
        self.passed.push_back((h, came));
    }

    /// The things that came (`true`: after all there were) or went, in
    /// order, since `thing_epoch` was `epoch`: who keeps a list of some of
    /// them brings it up to date by these, and need not look at every thing
    /// there is. One that came may have gone again. `None`: they were too
    /// many, or one was put in between others or made another kind.
    pub fn things_since(&self, epoch: u64) -> Option<Vec<(Handle, bool)>> {
        if epoch < self.untold {
            return None;
        }
        let n = usize::try_from(self.thing_epoch.checked_sub(epoch)?).ok()?;
        let from = self.passed.len().checked_sub(n)?;
        Some(self.passed.range(from..).copied().collect())
    }

    pub fn remove_brush(&mut self, h: Handle) -> Option<Map> {
        self.remove_brushes(&[h]).pop().map(|(_, rec)| rec)
    }

    /// Remove brushes, the others' order kept: the same as one after another,
    /// in one pass over the store. Each with the row it had when its turn
    /// came (what an undo step keeps); one already gone is passed over.
    pub fn remove_brushes(&mut self, hs: &[Handle]) -> Vec<(usize, Map)> {
        let going = Going::of(hs, self.brushes.len(), |h| self.brushes.row(h));
        assert!(
            !going.rows.iter().any(|&r| self.brushes.away[r]),
            "the brush's record is away"
        );
        let recs = self
            .brushes
            .remove_rows(&going.hs, &going.rows, &mut self.brush_journal);
        let recs = going.in_turn(recs);
        for (&h, (_, rec)) in going.hs.iter().zip(&recs) {
            if let Some(id) = rec.get("id").and_then(Value::as_str) {
                self.unfile_id(id, ObjectRef::Brush(h));
            }
        }
        self.epoch += recs.len() as u64;
        recs
    }

    /// Insert a brush at `row` (clamped to the end), keeping the order of
    /// every other row: the inverse of [`World::remove_brush`].
    pub fn insert_brush_at(&mut self, row: usize, record: Map) -> Handle {
        let h = self.add_brush(record);
        let row = row.min(self.brushes.len() - 1);
        self.brushes.place_last(&[row]);
        h
    }

    /// [`World::insert_brush_at`] one after another, in one pass over the
    /// store: the inverse of [`World::remove_brushes`], last removed first.
    pub fn insert_brushes_at(&mut self, records: Vec<(usize, Map)>) -> Vec<Handle> {
        let rows = settled(self.brushes.len(), records.iter().map(|r| r.0));
        let hs = records.into_iter().map(|r| self.add_brush(r.1)).collect();
        self.brushes.place_last(&rows);
        hs
    }

    /// Insert an entity record at `row` (clamped), keeping the order of every
    /// other row: the inverse of [`World::remove_thing`].
    pub fn insert_thing_record_at(&mut self, row: usize, rec: &Map) -> Handle {
        let h = self.add_thing_record(rec);
        let row = row.min(self.things.len() - 1);
        self.put_in(&[row]);
        h
    }

    /// [`World::insert_brushes_at`] for entities.
    pub fn insert_thing_records_at(&mut self, records: &[(usize, &Map)]) -> Vec<Handle> {
        let rows = settled(self.things.len(), records.iter().map(|r| r.0));
        let hs = records.iter().map(|r| self.add_thing_record(r.1)).collect();
        self.put_in(&rows);
        hs
    }

    /// The last things there are, to `rows`. If that puts one before another
    /// that was there, [`World::things_since`] cannot tell it.
    fn put_in(&mut self, rows: &[usize]) {
        self.things.place_last(rows);
        let first = self.things.len() - rows.len();
        if rows.iter().enumerate().any(|(i, &r)| r != first + i) {
            self.untold = self.thing_epoch;
        }
    }

    /// Remove an entity preserving authored order; returns its map record.
    pub fn remove_thing(&mut self, h: Handle) -> Option<Map> {
        self.remove_things(&[h]).pop().map(|(_, rec)| rec)
    }

    /// [`World::remove_brushes`] for entities.
    pub fn remove_things(&mut self, hs: &[Handle]) -> Vec<(usize, Map)> {
        let going = Going::of(hs, self.things.len(), |h| self.things.row(h));
        assert!(
            !going.rows.iter().any(|&r| self.things.away[r]),
            "the thing's record is away"
        );
        let recs = going.rows.iter().map(|&r| self.thing_record(r)).collect();
        let recs = going.in_turn(recs);
        let ids: Vec<Box<str>> = (going.hs.iter())
            .map(|&h| {
                self.things
                    .row(h)
                    .map_or("".into(), |r| self.things.ids[r].clone())
            })
            .collect();
        self.things
            .remove_rows(&going.hs, &going.rows, &mut self.thing_journal);
        for (&h, id) in going.hs.iter().zip(&ids) {
            self.unfile_id(id, ObjectRef::Thing(h));
            self.passed(h, false);
        }
        recs
    }

    /// The brushes at `rows`, each as the rows stand once those before it
    /// are gone (an undo step's removals, done again).
    pub fn brushes_in_turn(&self, rows: impl Iterator<Item = usize>) -> Vec<Handle> {
        let mut turns = Turns::new(self.brushes.len());
        rows.map(|r| self.brushes.handle(turns.take_nth(r)))
            .collect()
    }

    /// [`World::brushes_in_turn`] for entities.
    pub fn things_in_turn(&self, rows: impl Iterator<Item = usize>) -> Vec<Handle> {
        let mut turns = Turns::new(self.things.len());
        rows.map(|r| self.things.handle(turns.take_nth(r)))
            .collect()
    }

    /// Replace an entity's whole record in place (type, pos, properties,
    /// io_connections), keeping its handle and row: the editor's restore of
    /// one row.
    pub fn replace_thing_record(&mut self, h: Handle, rec: &Map) -> bool {
        let Some(r) = self.things.row(h) else {
            return false;
        };
        assert!(!self.things.away[r], "the thing's record is away");
        let given = self.things.ids[r].is_empty();
        let (kind, pos, mut props, io, shape) = split_thing_record(rec.clone());
        if given {
            self.own_id_in(&mut props);
        }
        let t = &mut self.things;
        t.set_kind(r, &kind);
        t.pos[r] = DVec3::from_array(crate::reach::into_world(pos.to_array()));
        t.props[r] = props;
        t.io[r] = io;
        t.shape[r] = shape;
        self.untold = self.thing_epoch + 1;
        let ok = self
            .things
            .commit(h, crate::journal::ALL, &mut self.thing_journal);
        if given {
            self.file_thing(h);
        }
        ok
    }

    /// Replace a brush's whole record in place, keeping its handle.
    pub fn replace_brush_record(&mut self, h: Handle, rec: Map) -> bool {
        let Some(r) = self.brushes.row(h) else {
            return false;
        };
        assert!(!self.brushes.away[r], "the brush's record is away");
        self.brushes.records[r] = rec;
        self.commit_brush(h, crate::journal::ALL)
    }

    /// Replace an entity's `io_connections`.
    pub fn set_thing_io(&mut self, h: Handle, io: Vec<Value>) -> bool {
        self.things.set_io(h, io, &mut self.thing_journal)
    }

    /// The object whose id is `id` (`EditorState.find_entity_by_id`): there is
    /// one, or none.
    pub fn lookup_id(&self, id: &str) -> Option<ObjectRef> {
        self.id_index.get(id).copied()
    }

    /// `o` has `id` from now on, which nobody has ([`World::own_id`]).
    fn file_id(&mut self, id: &str, o: ObjectRef) {
        if id.is_empty() {
            return;
        }
        let other = self.id_index.insert(id.into(), o);
        assert!(
            other.is_none_or(|h| h == o),
            "two objects share the id {id}"
        );
    }

    /// `o` is gone, and its id with it.
    fn unfile_id(&mut self, id: &str, o: ObjectRef) {
        let held = self.id_index.remove(id);
        debug_assert!(id.is_empty() || held == Some(o), "{id} was {o:?}'s");
    }

    /// Set a brush field (the one write path for brushes).
    pub fn set_brush_field(&mut self, h: Handle, key: &str, mut value: Value) -> bool {
        if key == "id" {
            let none = self
                .brushes
                .row(h)
                .is_some_and(|r| self.brushes.ids[r].is_empty());
            self.own_given(none, &mut value);
        }
        let ok = self.brushes.set(h, key, value, &mut self.brush_journal);
        if ok && key == "id" {
            self.file_brush(h);
        }
        ok
    }

    /// The id an object that had `none` is about to be given.
    fn own_given(&self, none: bool, value: &mut Value) {
        if let Some(own) = value
            .as_str()
            .filter(|_| none)
            .and_then(|id| self.own_id(id))
        {
            *value = Value::Str(own);
        }
    }

    /// File a brush that has just been given its id (it never changes).
    fn file_brush(&mut self, h: Handle) {
        if let Some(r) = self.brushes.row(h) {
            let id = self.brushes.ids[r].clone();
            self.file_id(&id, ObjectRef::Brush(h));
        }
    }

    /// [`World::file_brush`] for a thing.
    fn file_thing(&mut self, h: Handle) {
        if let Some(r) = self.things.row(h) {
            let id = self.things.ids[r].clone();
            self.file_id(&id, ObjectRef::Thing(h));
        }
    }

    pub fn remove_brush_field(&mut self, h: Handle, key: &str) -> Option<Value> {
        self.brushes.remove_field(h, key, &mut self.brush_journal)
    }

    pub fn set_thing_property(&mut self, h: Handle, key: &str, mut value: Value) -> bool {
        if key == "id" {
            let none = self
                .things
                .row(h)
                .is_some_and(|r| self.things.ids[r].is_empty());
            self.own_given(none, &mut value);
        }
        let ok = self.things.set(h, key, value, &mut self.thing_journal);
        if ok && key == "id" {
            self.file_thing(h);
        }
        ok
    }

    /// Remove a property (Python's `thing.properties.pop(key, None)`): the
    /// old value, journalled only when it was present.
    pub fn remove_thing_property(&mut self, h: Handle, key: &str) -> Option<Value> {
        self.things.remove(h, key, &mut self.thing_journal)
    }

    /// False, and it stays where it is: gone, or `pos` is no number or out of
    /// the world ([`crate::reach`]).
    pub fn set_thing_pos(&mut self, h: Handle, pos: DVec3) -> bool {
        self.things.set_pos(h, pos, &mut self.thing_journal)
    }

    /// The brush record, for a caller that must hand out `&mut Map` (the
    /// simulation's I/O host: `fio_logic::IoHost::props_mut`). Every such
    /// mutation must be followed by [`World::commit_brush`], which keeps the
    /// hot columns, the id index and the journal in step.
    pub fn brush_record_mut(&mut self, h: Handle) -> Option<&mut Map> {
        let r = self.brushes.row(h)?;
        debug_assert!(
            !self.brushes.away[r],
            "a write to a brush whose record is away"
        );
        Some(&mut self.brushes.records[r])
    }

    /// A place or size out of the world, just written in brush `h`'s record,
    /// made what it was ([`crate::reach`]): for who notes the record's keys
    /// before it calls [`World::commit_brush`], which does it too.
    pub fn hold_brush(&mut self, h: Handle) {
        if let Some(r) = self.brushes.row(h).filter(|&r| !self.brushes.away[r]) {
            self.brushes.hold_place(r);
        }
    }

    /// Re-derive a brush's columns after an in-place mutation of its record
    /// and journal `flags` (see [`crate::journal`]).
    pub fn commit_brush(&mut self, h: Handle, flags: u8) -> bool {
        let Some(r) = self.brushes.row(h) else {
            return false;
        };
        let given = self.brushes.ids[r].is_empty();
        if given {
            let id = self.brushes.records[r].get("id").and_then(Value::as_str);
            if let Some(own) = id.and_then(|id| self.own_id(id)) {
                self.brushes.records[r].insert("id", Value::Str(own));
            }
        }
        let ok = self.brushes.commit(h, flags, &mut self.brush_journal);
        if given {
            self.file_brush(h);
        }
        ok
    }

    /// [`World::commit_brush`] where only `keys` were written in place.
    pub fn commit_brush_keys(&mut self, h: Handle, keys: &[&str], flags: u8) -> bool {
        if keys.contains(&"id") {
            return self.commit_brush(h, flags);
        }
        self.brushes
            .commit_keys(h, keys, flags, &mut self.brush_journal)
    }

    /// Bumped when a brush comes, goes or is put in another place: `epoch`
    /// without the things'.
    pub fn brush_epoch(&self) -> u64 {
        self.epoch.wrapping_sub(self.thing_epoch)
    }

    /// The streaming switches brushes off or on again: a flag of each row's
    /// column. No record is read or written.
    pub fn park_brushes(&mut self, rows: impl IntoIterator<Item = usize>, parked: bool) {
        for r in rows {
            self.brushes.park(r, parked, &mut self.brush_journal);
        }
    }

    /// [`World::park_brushes`] for things.
    pub fn park_things(&mut self, rows: impl IntoIterator<Item = usize>, parked: Parked) {
        for r in rows {
            self.things.park(r, parked, &mut self.thing_journal);
        }
    }

    /// The simulation tier of the thing in row `r` (`crate::spatial`).
    pub fn set_tier(&mut self, r: usize, tier: u8) {
        self.things.set_tier(r, tier, &mut self.thing_journal);
    }

    /// Whether `o` is hidden in the running world: by its record, or parked.
    pub fn is_hidden(&self, o: ObjectRef) -> bool {
        let (b, t) = (&self.brushes, &self.things);
        match o {
            ObjectRef::Brush(h) => b.row(h).is_some_and(|r| b.hidden(r)),
            ObjectRef::Thing(h) => t.row(h).is_some_and(|r| t.hidden(r)),
        }
    }

    /// The sections of these brushes are all off, or one is on again: beside
    /// what the streaming says of them, which stays as it is
    /// ([`World::park_brushes`]). No record is read or written.
    pub fn section_brushes(&mut self, rows: impl IntoIterator<Item = usize>, off: bool) {
        for r in rows {
            self.brushes.section(r, off, &mut self.brush_journal);
        }
    }

    /// [`World::section_brushes`] for things. One that is off is DORMANT,
    /// whatever tier the streaming gives it.
    pub fn section_things(&mut self, rows: impl IntoIterator<Item = usize>, off: Parked) {
        for r in rows {
            self.things.section(r, off, &mut self.thing_journal);
        }
    }

    /// How many objects are parked by their sections.
    pub fn section_off(&self) -> usize {
        self.brushes.section_off() + self.things.section_off()
    }

    /// Nothing is parked by its sections any more. A compare when nothing was.
    pub fn unpark_sections(&mut self) {
        if self.brushes.section_off() > 0 {
            self.section_brushes(0..self.brushes.len(), false);
        }
        if self.things.section_off() > 0 {
            self.section_things(0..self.things.len(), Parked::No);
        }
    }

    /// Everything is live, whoever parked it, and has no tier.
    pub fn unpark_all(&mut self) {
        self.unpark_sections();
        self.unpark_streamed();
    }

    /// The streaming has stopped: what it parked is live, and has no tier.
    /// (What its sections have off stays so.)
    pub fn unpark_streamed(&mut self) {
        self.park_brushes(0..self.brushes.len(), false);
        self.park_things(0..self.things.len(), Parked::No);
        for r in 0..self.things.len() {
            self.set_tier(r, crate::spatial::NO_TIER);
        }
    }

    /// A thing's property bag, for in-place mutation; follow with
    /// [`World::commit_thing`].
    pub fn thing_props_mut(&mut self, h: Handle) -> Option<&mut Map> {
        let r = self.things.row(h)?;
        debug_assert!(
            !self.things.away[r],
            "a write to a thing whose record is away"
        );
        Some(&mut self.things.props[r])
    }

    /// Re-derive a thing's mirrored columns after an in-place mutation of its
    /// properties and journal `flags`.
    pub fn commit_thing(&mut self, h: Handle, flags: u8) -> bool {
        let Some(r) = self.things.row(h) else {
            return false;
        };
        let given = self.things.ids[r].is_empty();
        if given {
            let id = self.things.props[r].get("id").and_then(Value::as_str);
            if let Some(own) = id.and_then(|id| self.own_id(id)) {
                self.things.props[r].insert("id", Value::Str(own));
            }
        }
        let ok = self.things.commit(h, flags, &mut self.thing_journal);
        if given {
            self.file_thing(h);
        }
        ok
    }

    /// [`World::commit_thing`] where only `keys` were written in place.
    pub fn commit_thing_keys(&mut self, h: Handle, keys: &[&str], flags: u8) -> bool {
        if keys.contains(&"id") {
            return self.commit_thing(h, flags);
        }
        self.things
            .commit_keys(h, keys, flags, &mut self.thing_journal)
    }

    /// A top-level map key other than `brushes`/`things` (`visgroups`,
    /// `created`, ...), as loaded.
    pub fn level_value(&self, key: &str) -> Option<&Value> {
        match key {
            BRUSHES | THINGS => None,
            _ => self.level_extra.get(key),
        }
    }

    /// Set (or, with `None`, remove) a top-level map key other than
    /// `brushes`/`things`; a new key goes last. Whether that changed it.
    pub fn set_level_value(&mut self, key: &str, value: Option<Value>) -> bool {
        if matches!(key, BRUSHES | THINGS) {
            return false;
        }
        let changed = match value {
            Some(v) => {
                if self.level_extra.get(key) == Some(&v) {
                    return false;
                }
                self.level_extra.insert(key, v);
                true
            }
            None => self.level_extra.remove(key).is_some(),
        };
        if changed && TERRAIN_KEYS.contains(&key) {
            self.terrain_stamp = next_stamp();
        }
        self.groups_stamp += u64::from(changed && matches!(key, "visgroups" | "cordon"));
        changed
    }

    /// How often the visgroups or the cordon have changed: who keeps a copy
    /// of them (the editor's View filters) reads them again.
    pub fn groups_stamp(&self) -> u64 {
        self.groups_stamp
    }

    /// A number that names this world's terrain data: two worlds of one
    /// run with the same stamp hold the same `terrain_data` and
    /// `additional_terrains` (0: neither was ever there), so what was made
    /// of them for one serves the other.
    pub fn terrain_stamp(&self) -> u64 {
        self.terrain_stamp
    }

    pub fn subscribe_brushes(&mut self, watch: u8) -> Cursor {
        self.brush_journal.subscribe(watch)
    }
    pub fn drain_brushes(&mut self, c: Cursor) -> Drained {
        self.brush_journal.drain(c)
    }
    /// This world among all there have been in the process: two of them
    /// give their first objects the same handles and revisions.
    pub fn identity(&self) -> u64 {
        self.brush_journal.uid()
    }
    /// Whether `c` is a live cursor on this world's brush journal.
    pub fn owns_brush_cursor(&self, c: Cursor) -> bool {
        self.brush_journal.owns(c)
    }
    /// Whether `c` has drained every brush change so far.
    pub fn brush_cursor_caught_up(&self, c: Cursor) -> bool {
        self.brush_journal.caught_up(c)
    }
    /// The brush changes `c` has yet to drain ([`Journal::pending`]).
    pub fn pending_brushes(&self, c: Cursor) -> Option<&[(crate::journal::Row, u8)]> {
        self.brush_journal.pending(c)
    }
    pub fn unsubscribe_brushes(&mut self, c: Cursor) {
        self.brush_journal.unsubscribe(c)
    }
    pub fn subscribe_things(&mut self, watch: u8) -> Cursor {
        self.thing_journal.subscribe(watch)
    }
    /// Whether `c` is a live cursor on this world's thing journal.
    pub fn owns_thing_cursor(&self, c: Cursor) -> bool {
        self.thing_journal.owns(c)
    }
    pub fn unsubscribe_things(&mut self, c: Cursor) {
        self.thing_journal.unsubscribe(c)
    }
    pub fn drain_things(&mut self, c: Cursor) -> Drained {
        self.thing_journal.drain(c)
    }
    /// [`World::drain_things`], of the slots `of` says are asked for.
    pub fn drain_things_of(&mut self, c: Cursor, of: impl Fn(u32) -> bool) -> Drained {
        self.thing_journal.drain_of(c, of)
    }
    /// Each record of the thing journal `c` has not seen, given to `see`
    /// with the thing that now has its slot (`crate::journal::Journal::visit`).
    pub fn visit_things(&mut self, c: Cursor, mut see: impl FnMut(&ThingStore, u32, u8)) -> bool {
        let (journal, things) = (&mut self.thing_journal, &self.things);
        journal.visit(c, |slot, flags| see(things, slot, flags))
    }
    /// [`World::visit_things`], `c` left where it is.
    pub fn peek_things(&self, c: Cursor, mut see: impl FnMut(u32, u8)) -> bool {
        self.thing_journal.peek(c, |slot, flags| see(slot, flags))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::{MOVED, STATE};
    use fio_json::parse;

    #[test]
    fn who_came_and_went_is_told_or_said_not_to_be_known() {
        let lamp = || {
            let rec =
                r#"{"type": "light", "pos": [0, 0, 0], "properties": {}, "io_connections": []}"#;
            parse(rec).unwrap().as_object().unwrap().clone()
        };
        let mut w = World::new();
        let from = w.thing_epoch;
        let (a, b) = (w.add_thing_record(&lamp()), w.add_thing_record(&lamp()));
        w.remove_thing(a);
        let told = w.things_since(from).unwrap();
        assert_eq!(told, [(a, true), (b, true), (a, false)]);
        assert_eq!(w.things_since(w.thing_epoch).unwrap(), []);
        // Put in between the others: a list in their order is made anew.
        let before = w.thing_epoch;
        w.insert_thing_record_at(0, &lamp());
        assert_eq!(w.things_since(before), None);
        // Many at once: told if they are the last, in their order.
        let lamp = lamp();
        let (before, end) = (w.thing_epoch, w.things.len());
        let hs = w.insert_thing_records_at(&[(end, &lamp), (end + 1, &lamp)]);
        w.remove_things(&[hs[1], hs[0]]);
        let told = [(hs[0], true), (hs[1], true), (hs[1], false), (hs[0], false)];
        assert_eq!(w.things_since(before).unwrap(), told);
        for rows in [[end, end], [0, 1]] {
            let before = w.thing_epoch;
            w.insert_thing_records_at(&[(rows[0], &lamp), (rows[1], &lamp)]);
            assert_eq!(w.things_since(before), None);
            assert_eq!(w.things_since(w.thing_epoch).unwrap(), []);
        }
        // More than are kept.
        let before = w.thing_epoch;
        for _ in 0..=PASSED_KEPT {
            w.add_thing_record(&lamp);
        }
        assert_eq!(w.things_since(before), None);
        assert_eq!(w.things_since(before + 1).unwrap().len(), PASSED_KEPT);
    }

    /// Every object's id is its own, and leads to it.
    fn all_apart(w: &World) {
        let brushes = (0..w.brushes.len()).map(|r| {
            let id = w.brushes.records[r].get("id").and_then(Value::as_str);
            assert_eq!(id.unwrap_or(""), &*w.brushes.ids[r]);
            (&w.brushes.ids[r], ObjectRef::Brush(w.brushes.handle(r)))
        });
        let things = (0..w.things.len()).map(|r| {
            let id = w.things.props[r].get("id").and_then(Value::as_str);
            assert_eq!(id.unwrap_or(""), &*w.things.ids[r]);
            (&w.things.ids[r], ObjectRef::Thing(w.things.handle(r)))
        });
        let mut n = 0;
        for (id, o) in brushes.chain(things).filter(|(id, _)| !id.is_empty()) {
            assert_eq!(w.lookup_id(id), Some(o), "{id} is another's too");
            n += 1;
        }
        assert_eq!(w.id_index.len(), n);
    }

    #[test]
    fn a_write_of_one_key_keeps_every_column_in_step() {
        let src = r#"{"brushes": [{"pos": [0, 0, 0], "size": [8, 8, 8], "id": "a"}], "things": [{"type": "light", "pos": [1, 2, 3], "properties": {"id": "t"}, "io_connections": []}]}"#;
        let mut w = World::from_level(&parse(src).unwrap()).unwrap();
        let (b, t) = (w.brushes.handle(0), w.things.handle(0));
        let some = |key: &str| match key {
            "geometry" => parse("{}").unwrap(),
            "pos" | "size" => Value::vec3([16.0, 24.0, 32.0]),
            "name" | "brush_group" => Value::Str("hall".into()),
            _ => Value::Bool(true),
        };
        let columns = |w: &World| {
            let (b, t) = (&w.brushes, &w.things);
            let brush = (b.flags[0], b.pos[0], b.size[0], b.ids[0].clone());
            let brush = (brush, b.named("hall"), b.grouped("hall"));
            let thing = (t.flags[0], t.names[0].clone(), t.ids[0].clone());
            (brush, (thing, t.named("hall"), t.grouped("hall")))
        };
        columns(&w);
        let keys = [
            "hidden",
            "lock",
            "collision_of",
            "disabled",
            "is_trigger",
            "is_water",
            "geometry",
            "is_mover",
            "is_door",
            "patch",
            "pos",
            "size",
            "name",
            "brush_group",
            "io_enabled",
            "id",
            "speed",
        ];
        for round in 0..3 {
            for key in keys {
                match round {
                    0 | 2 => {
                        w.set_brush_field(b, key, some(key));
                        w.set_thing_property(t, key, some(key));
                    }
                    _ => {
                        w.remove_brush_field(b, key);
                        w.remove_thing_property(t, key);
                    }
                }
                if round == 2 {
                    // Written in place.
                    w.brush_record_mut(b).unwrap().remove(key);
                    w.commit_brush_keys(b, &[key], crate::journal::ALL);
                    w.thing_props_mut(t).unwrap().remove(key);
                    w.commit_thing_keys(t, &[key], crate::journal::ALL);
                }
                let now = columns(&w);
                assert_eq!(
                    w.brushes.flags[0],
                    crate::store::brush_flags_of(&w.brushes.records[0])
                );
                // Everything read again.
                w.commit_brush(b, crate::journal::ALL);
                w.commit_thing(t, crate::journal::ALL);
                assert_eq!(now, columns(&w), "{key}");
            }
        }
    }

    #[test]
    fn a_kind_few_things_are_of_is_found_by_its_list() {
        let rec = |kind: &str| {
            let rec = format!(r#"{{"type": "{kind}", "pos": [0, 0, 0], "properties": {{}}}}"#);
            parse(&rec).unwrap().as_object().unwrap().clone()
        };
        let mut w = World::new();
        for i in 0..200 {
            w.add_thing_record(&rec(if i % 70 == 5 { "path_node" } else { "light" }));
        }
        let check = |w: &World| {
            for kind in [
                crate::Kind::PathNode,
                crate::Kind::Light,
                crate::Kind::Other,
            ] {
                let t = &w.things;
                let rows: Vec<usize> = (0..t.len()).filter(|&r| t.kinds[r] == kind).collect();
                assert_eq!(t.of_kind(kind).collect::<Vec<_>>(), rows, "{kind:?}");
            }
        };
        check(&w);
        assert_eq!(w.things.of_kind(crate::Kind::PathNode).count(), 3);
        w.insert_thing_record_at(20, &rec("path_node"));
        check(&w);
        w.replace_thing_record(w.things.handle(20), &rec("somebodys_own"));
        w.replace_thing_record(w.things.handle(90), &rec("path_node"));
        check(&w);
        w.remove_things(&[w.things.handle(5), w.things.handle(3), w.things.handle(90)]);
        check(&w);
    }

    #[test]
    fn a_map_that_shares_an_id_is_taken_in_without() {
        let src = r#"{"brushes": [{"pos": [0, 0, 0], "size": [8, 8, 8], "id": "a"}, {"pos": [9, 0, 0], "size": [8, 8, 8], "id": "a"}], "things": [{"type": "light", "pos": [1, 2, 3], "properties": {"id": "a"}, "io_connections": []}]}"#;
        let mut w = World::from_level(&parse(src).unwrap()).unwrap();
        all_apart(&w);
        // The first keeps it; when it goes, the id is nobody's.
        let b0 = w.brushes.handle(0);
        assert_eq!(w.lookup_id("a"), Some(ObjectRef::Brush(b0)));
        let rec = w.remove_brush(b0).unwrap();
        assert_eq!(w.lookup_id("a"), None);
        all_apart(&w);
        // Undone, it is there again under its own id.
        let b0 = w.insert_brush_at(0, rec);
        assert_eq!(w.lookup_id("a"), Some(ObjectRef::Brush(b0)));
        all_apart(&w);
    }

    #[test]
    fn a_uuid_written_another_way_is_the_same_uuid() {
        let id = "0a1b2c3d-0000-4000-8000-00000000abcd";
        let thing = |id: &str| {
            let rec =
                format!(r#"{{"type": "light", "pos": [0, 0, 0], "properties": {{"id": "{id}"}}}}"#);
            parse(&rec).unwrap().as_object().unwrap().clone()
        };
        let mut w = World::new();
        let first = w.add_thing(thing(id));
        for other in [id.to_uppercase(), id.replace('-', ""), format!("{{{id}}}")] {
            let h = w.add_thing(thing(&other));
            let has = &w.things.ids[w.things.row(h).unwrap()];
            assert!(is_official(has) && **has != *id, "{other}: {has}");
        }
        assert_eq!(w.lookup_id(id), Some(ObjectRef::Thing(first)));
        all_apart(&w);
    }

    /// Every way there is to put an object in or to give it an id, in any
    /// order, with a handful of ids to clash over.
    #[test]
    fn no_way_in_lets_two_objects_share_an_id() {
        let ids = [
            "",
            "a",
            "b",
            "c",
            "0a1b2c3d-0000-4000-8000-00000000abcd",
            "0A1B2C3D-0000-4000-8000-00000000ABCD",
        ];
        let map = |id: &str, thing: bool| {
            let id = if id.is_empty() {
                String::new()
            } else {
                format!(r#""id": "{id}""#)
            };
            let rec = if thing {
                format!(r#"{{"type": "light", "pos": [0, 0, 0], "properties": {{{id}}}}}"#)
            } else {
                let comma = if id.is_empty() { "" } else { ", " };
                format!(r#"{{"pos": [0, 0, 0], "size": [8, 8, 8]{comma}{id}}}"#)
            };
            parse(&rec).unwrap().as_object().unwrap().clone()
        };
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut roll = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut w = World::new();
        let mut gone: Vec<(bool, Map)> = Vec::new();
        for step in 0..4000 {
            let (id, thing) = (ids[roll(ids.len())], roll(2) == 0);
            let len = if thing {
                w.things.len()
            } else {
                w.brushes.len()
            };
            let row = roll(len.max(1));
            let what = if len == 0 { 0 } else { roll(12) };
            let more = [ids[roll(ids.len())], id, ids[roll(ids.len())]];
            let new = Value::Str(id.into());
            let brush = |w: &World| w.brushes.handle(row);
            let a_thing = |w: &World| w.things.handle(row);
            match (what, thing) {
                (0, true) => drop(w.add_thing(map(id, true))),
                (0, false) => drop(w.add_brush(map(id, false))),
                (1, true) => drop(w.insert_thing_record_at(row, &map(id, true))),
                (1, false) => drop(w.insert_brush_at(row, map(id, false))),
                (2 | 3, true) => gone.push((true, w.remove_thing(a_thing(&w)).unwrap())),
                (2 | 3, false) => gone.push((false, w.remove_brush(brush(&w)).unwrap())),
                (4, true) => drop(w.replace_thing_record(a_thing(&w), &map(id, true))),
                (4, false) => drop(w.replace_brush_record(brush(&w), map(id, false))),
                (5, true) => drop(w.set_thing_property(a_thing(&w), "id", new)),
                (5, false) => drop(w.set_brush_field(brush(&w), "id", new)),
                (6, true) => {
                    let h = a_thing(&w);
                    w.thing_props_mut(h).unwrap().insert("id", new);
                    w.commit_thing(h, crate::journal::ALL);
                }
                (6, false) => {
                    let h = brush(&w);
                    w.brush_record_mut(h).unwrap().insert("id", new);
                    w.commit_brush(h, crate::journal::ALL);
                }
                (7, true) => drop(w.remove_thing_property(a_thing(&w), "id")),
                // Many at once.
                (9, true) => {
                    let recs = more.map(|id| map(id, true));
                    let recs: Vec<(usize, &Map)> = recs.iter().map(|r| (row, r)).collect();
                    w.insert_thing_records_at(&recs);
                }
                (9, false) => {
                    let recs = more.iter().map(|id| (row, map(id, false)));
                    w.insert_brushes_at(recs.collect());
                }
                (10, true) => {
                    let hs: Vec<_> = (row..len.min(row + 3))
                        .map(|r| w.things.handle(r))
                        .collect();
                    gone.extend(w.remove_things(&hs).into_iter().map(|r| (true, r.1)));
                }
                (10, false) => {
                    let hs: Vec<_> = (row..len.min(row + 3))
                        .map(|r| w.brushes.handle(r))
                        .collect();
                    gone.extend(w.remove_brushes(&hs).into_iter().map(|r| (false, r.1)));
                }
                (11, true) => {
                    let h = a_thing(&w);
                    w.thing_props_mut(h).unwrap().insert("id", new);
                    w.commit_thing_keys(h, &["id"], crate::journal::ALL);
                }
                (11, false) => {
                    let h = brush(&w);
                    w.brush_record_mut(h).unwrap().insert("id", new);
                    w.commit_brush_keys(h, &["id"], crate::journal::ALL);
                }
                (7, false) => drop(w.remove_brush_field(brush(&w), "id")),
                _ => match gone.pop() {
                    Some((true, rec)) => drop(w.insert_thing_record_at(row, &rec)),
                    Some((false, rec)) => drop(w.insert_brush_at(row, rec)),
                    None => {}
                },
            }
            if step % 40 == 0 {
                all_apart(&w);
            }
        }
        all_apart(&w);
        let part = w.subset(&[0], &[0]);
        all_apart(&part);
        assert_eq!(part.things.ids[0], w.things.ids[0]);
        all_apart(&World::from_level(&w.to_level()).unwrap());
    }

    #[test]
    fn raw_round_trip_small() {
        let src = r#"{"version": 5, "brushes": [{"pos": [0, 1.5, 2], "size": [8, 8, 8], "id": "b1"}], "created": "x", "things": [{"type": "light", "pos": [1, 2, 3], "properties": {"name": "Light_1", "id": "t1"}, "io_connections": []}, {"type": "x", "pos": [0.0, 0.0, 0.0], "properties": {}, "extra": 1}]}"#;
        let v = parse(src).unwrap();
        let w = World::from_level(&v).unwrap();
        assert_eq!(w.brushes.len(), 1);
        assert_eq!(w.things.len(), 2);
        assert_eq!(w.to_level(), v);
        assert_eq!(
            w.lookup_id("b1"),
            Some(ObjectRef::Brush(w.brushes.handle(0)))
        );
        assert_eq!(
            w.lookup_id("t1"),
            Some(ObjectRef::Thing(w.things.handle(0)))
        );
    }

    #[test]
    fn writes_update_columns_and_journal() {
        let v = parse(r#"{"brushes": [{"pos": [0,0,0], "size": [1,1,1], "id": "a"}, {"pos": [5,5,5], "size": [1,1,1], "id": "b"}], "things": []}"#).unwrap();
        let mut w = World::from_level(&v).unwrap();
        let c = w.subscribe_brushes(crate::journal::ALL);
        let b = w.brushes.handle(1);
        w.set_brush_field(b, "pos", Value::vec3([9.0, 9.0, 9.0]));
        w.set_brush_field(b, "hidden", Value::Bool(true));
        assert_eq!(w.brushes.pos[1], DVec3::new(9.0, 9.0, 9.0));
        assert!(w.brushes.flags[1] & crate::store::brush_flags::HIDDEN != 0);
        match w.drain_brushes(c) {
            Drained::Rows(rows) => {
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].0, b.slot);
                assert_ne!(rows[0].1 & MOVED, 0);
                assert_ne!(rows[0].1 & STATE, 0);
            }
            Drained::Overflow => panic!(),
        }
        // A shape edit is distinguishable from a flag flip.
        w.set_brush_field(b, "size", Value::vec3([2.0, 2.0, 2.0]));
        match w.drain_brushes(c) {
            Drained::Rows(rows) => {
                assert_eq!(rows.len(), 1);
                assert_ne!(rows[0].1 & crate::journal::SHAPE, 0);
                assert_ne!(rows[0].1 & STATE, 0);
            }
            Drained::Overflow => panic!(),
        }
        w.set_brush_field(b, "hidden", Value::Bool(false));
        match w.drain_brushes(c) {
            Drained::Rows(rows) => assert_eq!(rows[0].1 & crate::journal::SHAPE, 0),
            Drained::Overflow => panic!(),
        }
    }

    #[test]
    fn remove_thing_property_pops_and_journals_only_when_present() {
        let v = parse(r#"{"brushes": [], "things": [{"type": "monster", "pos": [0,0,0], "properties": {"name": "m", "hidden": true, "is_shooting": true}}]}"#).unwrap();
        let mut w = World::from_level(&v).unwrap();
        let c = w.subscribe_things(crate::journal::ALL);
        let h = w.things.handle(0);
        let _ = w.drain_things(c);
        assert_eq!(
            w.remove_thing_property(h, "is_shooting"),
            Some(Value::Bool(true))
        );
        assert!(!w.things.props[0].contains_key("is_shooting"));
        match w.drain_things(c) {
            Drained::Rows(rows) => assert_eq!(rows.len(), 1),
            Drained::Overflow => panic!(),
        }
        assert_eq!(w.remove_thing_property(h, "is_shooting"), None);
        match w.drain_things(c) {
            Drained::Rows(rows) => assert!(rows.is_empty()),
            Drained::Overflow => panic!(),
        }
        // The mirrored flags follow.
        assert!(w.things.flags[0] & crate::store::thing_flags::HIDDEN != 0);
        w.remove_thing_property(h, "hidden");
        assert_eq!(w.things.flags[0] & crate::store::thing_flags::HIDDEN, 0);
    }

    #[test]
    fn remove_keeps_authored_order_and_handles() {
        let v = parse(r#"{"brushes": [{"id": "a", "pos":[0,0,0]}, {"id": "b", "pos":[0,0,0]}, {"id": "c", "pos":[0,0,0]}], "things": []}"#).unwrap();
        let mut w = World::from_level(&v).unwrap();
        let a = w.brushes.handle(0);
        let c = w.brushes.handle(2);
        w.remove_brush(a);
        let ids: Vec<&str> = w.brushes.ids.iter().map(|s| &**s).collect();
        assert_eq!(ids, ["b", "c"]);
        assert_eq!(w.brushes.row(c), Some(1));
        assert_eq!(w.lookup_id("a"), None);
    }

    #[test]
    fn ordered_insert_and_remove_are_inverses() {
        let src = r#"{"brushes": [{"id": "a", "pos":[0,0,0]}, {"id": "b", "pos":[1,0,0]}, {"id": "c", "pos":[2,0,0]}], "things": [{"type": "light", "pos": [1, 2, 3], "properties": {"name": "L1", "id": "t1"}, "io_connections": []}, {"type": "light", "pos": [4, 5, 6], "properties": {"name": "L2", "id": "t2"}, "io_connections": []}]}"#;
        let v = parse(src).unwrap();
        let mut w = World::from_level(&v).unwrap();
        let b = w.brushes.handle(1);
        let rec = w.remove_brush(b).unwrap();
        let nb = w.insert_brush_at(1, rec);
        assert_eq!(w.brushes.row(nb), Some(1));
        assert_eq!(w.lookup_id("b"), Some(ObjectRef::Brush(nb)));
        let t = w.things.handle(0);
        let trec = w.remove_thing(t).unwrap();
        assert_eq!(w.lookup_id("t1"), None);
        assert_eq!(w.things.names[0].as_ref(), "L2");
        let nt = w.insert_thing_record_at(0, &trec);
        assert_eq!(w.things.row(nt), Some(0));
        assert_eq!(w.lookup_id("t1"), Some(ObjectRef::Thing(nt)));
        assert_eq!(w.to_level(), v);
        // In-place replacement keeps the handle and the row.
        let t2 = w.things.handle(1);
        let mut r = w.thing_record(1);
        r.get_mut("properties")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("id", Value::Str("t9".into()));
        assert!(w.replace_thing_record(t2, &r));
        assert_eq!(w.things.row(t2), Some(1));
        assert_eq!(
            w.lookup_id("t2"),
            Some(ObjectRef::Thing(t2)),
            "its id stays"
        );
        assert_eq!(w.lookup_id("t9"), None);
    }

    /// Whatever comes, goes, moves or is made another, each row's number is
    /// that of its token, and an unknown kind keeps its text.
    #[test]
    fn a_things_number_goes_with_its_kind() {
        use crate::Kind;
        let v = parse(r#"{"brushes": [], "things": [{"type": "Monster", "pos": [0,0,0]}, {"type": "prop_physics", "pos": [0,0,0]}, {"type": "Some_Bodys_Own", "pos": [0,0,0]}, {"type": "PathNode", "pos": [0,0,0]}]}"#).unwrap();
        let mut w = World::from_level(&v).unwrap();
        fn check(w: &World, want: &[Kind]) {
            assert_eq!(w.things.kinds, want);
            let of: Vec<Kind> = w.things.kind.iter().map(|k| Kind::of(k)).collect();
            assert_eq!(of, want);
        }
        use Kind::{Monster, Other, PathNode, PropPhysics};
        check(&w, &[Monster, PropPhysics, Other, PathNode]);
        assert_eq!(&*w.things.kind[2], "somebodysown");
        assert_eq!(w.things.of_kind(PathNode).collect::<Vec<_>>(), [3]);

        let (monster, prop) = (w.things.handle(0), w.things.handle(1));
        let rec = w.remove_thing(monster).unwrap();
        check(&w, &[PropPhysics, Other, PathNode]);
        assert!(!w.things.is_a(monster, Monster), "it is gone");
        w.insert_thing_record_at(1, &rec);
        check(&w, &[PropPhysics, Monster, Other, PathNode]);

        // Made another where it stands: counted, and only then.
        assert_eq!(w.things.rekinded, 0);
        let same = w.thing_record(0);
        w.replace_thing_record(prop, &same);
        assert_eq!(w.things.rekinded, 0);
        w.replace_thing_record(prop, &rec);
        check(&w, &[Monster, Monster, Other, PathNode]);
        assert_eq!(w.things.rekinded, 1);
        assert!(w.things.is_a(prop, Monster));
    }

    /// Whatever writes to an object, by whichever way in, its id stays.
    #[test]
    fn no_write_changes_an_id() {
        let v = parse(r#"{"brushes": [{"id": "a", "pos": [0,0,0], "size": [8,8,8]}], "things": [{"type": "light", "pos": [1, 2, 3], "properties": {"name": "L", "id": "t"}, "io_connections": []}]}"#).unwrap();
        let mut w = World::from_level(&v).unwrap();
        let (b, t) = (w.brushes.handle(0), w.things.handle(0));
        let other = || Value::Str("z".into());
        let check = |w: &World, what: &str| {
            assert_eq!(
                w.brushes.records[0].get("id").unwrap().as_str(),
                Some("a"),
                "{what}"
            );
            assert_eq!(
                w.things.props[0].get("id").unwrap().as_str(),
                Some("t"),
                "{what}"
            );
            assert_eq!(
                (&*w.brushes.ids[0], &*w.things.ids[0]),
                ("a", "t"),
                "{what}"
            );
            assert_eq!(
                (w.lookup_id("a"), w.lookup_id("t"), w.lookup_id("z")),
                (Some(ObjectRef::Brush(b)), Some(ObjectRef::Thing(t)), None),
                "{what}"
            );
        };
        w.set_brush_field(b, "id", other());
        w.set_thing_property(t, "id", other());
        check(&w, "a field");
        w.remove_brush_field(b, "id");
        w.remove_thing_property(t, "id");
        check(&w, "a field taken out");
        w.brush_record_mut(b).unwrap().insert("id", other());
        w.commit_brush(b, STATE);
        w.thing_props_mut(t).unwrap().insert("id", other());
        w.commit_thing(t, STATE);
        check(&w, "in place");
        w.replace_brush_record(
            b,
            parse(r#"{"pos": [0,0,0], "size": [8,8,8]}"#)
                .unwrap()
                .as_object()
                .unwrap()
                .clone(),
        );
        w.replace_thing_record(
            t,
            parse(r#"{"type": "light", "pos": [0,0,0], "properties": {"id": "z"}}"#)
                .unwrap()
                .as_object()
                .unwrap(),
        );
        check(&w, "whole records");
    }

    #[test]
    fn shipped_maps_raw_round_trip() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        let mut n = 0;
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let v = fio_json::parse_bytes(&std::fs::read(&p).unwrap()).unwrap();
            let w = World::from_level(&v).unwrap();
            assert_eq!(w.to_level(), v, "{}", p.display());
            n += 1;
        }
        assert!(n > 30);
    }
}
