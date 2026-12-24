//! What the running session wrote into the authored world, so Stop can put
//! it back.
//!
//! Python's runtime writes straight into the editor's brush dicts and Thing
//! properties (a door's `door_locked`, a mover's `start_on`, a timer's
//! `timer_enabled`, a brush hidden by I/O, a grouped brush made a follower,
//! a carried entity's position) and the editor optionally snapshots the
//! whole world at Play to restore it (`MainWindow._capture_pre_play_world`).
//! Here every runtime write goes through the session's host, which records,
//! per object and key, the authored value before the session's first write
//! and the value the session last wrote. At Stop each such key goes back to
//! its authored value **unless the editor has changed it since** (its value
//! is no longer the one the session wrote): an edit made during Play
//! survives Stop, play state does not. Key order is restored too, so
//! `World::to_level()` after Stop is the document from before Play.

use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::fasthash::FastMap;
use fio_world::journal::{MOVED, SHAPE, STATE, TURNED, VISIBILITY};
use fio_world::store::is_live_key;
use fio_world::{Handle, ObjectRef, World};

/// One key's history in this session.
#[derive(Clone, Debug)]
pub(crate) struct KeyWrite {
    /// The authored value (`None`: the key was absent).
    pub(crate) original: Option<Value>,
    /// What the session last wrote (`None`: it removed the key).
    pub(crate) last: Option<Value>,
    /// A session-internal write (group followers, carried entities): put
    /// back under every [`StopPolicy`].
    pub(crate) internal: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct ObjectWrites {
    /// The record's keys, in order, before the session's first write (what
    /// Stop restores the order from; the values are in `keys`).
    pub(crate) order: Vec<fio_json::Key>,
    pub(crate) keys: Vec<(fio_json::Key, KeyWrite)>,
}

impl ObjectWrites {
    /// The entry of an object written once, from `was` to `now`.
    pub(crate) fn between(was: &Map, now: &Map) -> ObjectWrites {
        let mut keys = Vec::new();
        diff_keys(&mut keys, was, now, false);
        ObjectWrites {
            order: was.keys().cloned().collect(),
            keys,
        }
    }
}

#[derive(Clone, Debug)]
struct PosWrite {
    original: DVec3,
    last: DVec3,
    internal: bool,
}

/// What Stop restores.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StopPolicy {
    /// Everything the session wrote goes back (Python with "Restore the
    /// world when leaving Play" on; this crate's default).
    #[default]
    RestoreAuthored,
    /// Only the session's internal bookkeeping goes back (group followers,
    /// carried entities, mover/door transforms, which live in the session
    /// anyway): hidden or killed objects, unlocked doors, ... stay as play
    /// left them (Python's default).
    KeepPlayChanges,
}

/// Rows from which [`WriteLog::write_rows`] works on every core.
pub const ROWS_PARALLEL_MIN: usize = 512;

/// Which of the World's stores [`WriteLog::write_rows`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    Brushes,
    Things,
}

impl Store {
    fn object(self, world: &World, r: usize) -> ObjectRef {
        match self {
            Store::Brushes => ObjectRef::Brush(world.brushes.handle(r)),
            Store::Things => ObjectRef::Thing(world.things.handle(r)),
        }
    }
}

/// What one row's steps wrote ([`write_steps`]).
struct RowWrites {
    /// The record's keys before them, for an object not logged before.
    order: Vec<fio_json::Key>,
    keys: Vec<(fio_json::Key, KeyWrite)>,
    flags: u8,
}

/// Every step of one row, each logged as `write_keys` logs it. `None` when
/// no step changed anything.
fn write_steps(
    rec: &mut Map,
    keys: &[&str],
    names: &[fio_json::Key],
    new: bool,
    internal: bool,
    mut step: impl FnMut(usize, &mut Map) -> bool,
) -> Option<RowWrites> {
    #[cfg(debug_assertions)]
    let whole = rec.clone();
    let mut before: Vec<Option<Value>> = keys.iter().map(|k| rec.get(k).cloned()).collect();
    rec.reserve_exact(before.iter().filter(|v| v.is_none()).count());
    let order: Vec<fio_json::Key> = if new {
        rec.keys().cloned().collect()
    } else {
        Vec::new()
    };
    let mut out: Vec<(fio_json::Key, KeyWrite)> = Vec::new();
    let mut flags = 0;
    let mut i = 0;
    while step(i, rec) {
        i += 1;
        for ((key, name), b) in keys.iter().zip(names).zip(&mut before) {
            let after = rec.get(key);
            if b.as_ref() == after {
                continue;
            }
            flags |= STATE | key_flags(name);
            let after = after.cloned();
            match out.iter_mut().find(|(n, _)| n == name) {
                Some((_, kw)) => {
                    kw.last = after.clone();
                    *b = after;
                }
                None => {
                    let original = std::mem::replace(b, after.clone());
                    out.push((
                        name.clone(),
                        KeyWrite {
                            original,
                            last: after,
                            internal,
                        },
                    ));
                }
            }
        }
    }
    #[cfg(debug_assertions)]
    for (k, v) in whole.iter().chain(rec.iter()) {
        debug_assert!(
            keys.contains(&k.as_str()) || whole.get(k) == rec.get(k),
            "write_rows: {k} changed but was not named ({v:?})"
        );
    }
    (!out.is_empty()).then_some(RowWrites {
        order,
        keys: out,
        flags,
    })
}

/// The journal flags a change of `key` adds to `STATE`.
fn key_flags(key: &str) -> u8 {
    match key {
        "pos" => MOVED,
        "size" | "geometry" | "patch" => SHAPE,
        "hidden" => VISIBILITY,
        _ => 0,
    }
}

/// The session's write log.
#[derive(Debug, Default)]
pub struct WriteLog {
    objects: FastMap<ObjectRef, ObjectWrites>,
    order: Vec<ObjectRef>,
    positions: FastMap<Handle, PosWrite>,
    pos_order: Vec<Handle>,
    /// Records handed out for in-place mutation, with their state before.
    pending: Vec<(ObjectRef, Map, bool)>,
}

fn props_of(world: &World, o: ObjectRef) -> Option<&Map> {
    match o {
        ObjectRef::Brush(h) => world.brushes.record(h),
        ObjectRef::Thing(h) => world.things.row(h).map(|r| &world.things.props[r]),
    }
}

/// Journal flags for a change from `before` to `after`.
fn change_flags(before: &Map, after: &Map) -> u8 {
    let mut f = STATE;
    let differs = |k: &str| before.get(k) != after.get(k);
    if differs("pos") {
        f |= MOVED;
    }
    if differs("size") || differs("geometry") || differs("patch") {
        f |= SHAPE;
    }
    if differs("hidden") {
        f |= VISIBILITY;
    }
    f
}

impl WriteLog {
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty() && self.positions.is_empty()
    }

    /// Note that `o`'s record is about to be mutated in place (its state now
    /// is the "before" of the coming change). Idempotent until flushed.
    pub fn begin(&mut self, world: &World, o: ObjectRef, internal: bool) {
        if self.pending.iter().any(|(p, _, _)| *p == o) {
            return;
        }
        if let Some(m) = props_of(world, o) {
            self.pending.push((o, m.clone(), internal));
        }
    }

    /// The log as text, objects in the order first written (tests).
    #[cfg(test)]
    pub(crate) fn dump(&self) -> String {
        let w: Vec<_> = self.order.iter().map(|o| (o, &self.objects[o])).collect();
        format!("{w:?}")
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Record every pending mutation and commit it to the world (columns,
    /// id index, journal). Returns the objects that actually changed.
    pub fn flush(&mut self, world: &mut World) -> Vec<ObjectRef> {
        let pending = std::mem::take(&mut self.pending);
        let mut changed = Vec::new();
        for (o, before, internal) in pending {
            hold(world, o);
            let Some(after) = props_of(world, o) else {
                continue;
            };
            if *after == before {
                continue;
            }
            let flags = change_flags(&before, after);
            self.record_change_owned(o, before, after, internal);
            match o {
                ObjectRef::Brush(h) => world.commit_brush(h, flags),
                ObjectRef::Thing(h) => world.commit_thing(h, flags),
            };
            changed.push(o);
        }
        changed
    }

    /// Record writes a system already made through the world's own write
    /// paths: `before` is `o`'s record as it was before them. Nothing is
    /// cloned unless the record changed.
    pub fn record_direct(
        &mut self,
        world: &World,
        o: ObjectRef,
        before: &Map,
        internal: bool,
    ) -> bool {
        match props_of(world, o) {
            Some(after) if after != before => {
                self.record_change(o, before, after, internal);
                true
            }
            _ => false,
        }
    }

    /// [`WriteLog::record_direct`] against `after` directly, with the same
    /// result: records nothing when `after == before`, else the changes
    /// `diff_keys` finds, in its order. Found in one positional pass when
    /// both records hold the same keys in the same order (an AI tick
    /// rewriting values), else with lookups hinted by position. Returns
    /// whether `after` differed.
    pub fn record_against(
        &mut self,
        o: ObjectRef,
        before: &Map,
        after: &Map,
        internal: bool,
    ) -> bool {
        match diff_records(before, after) {
            Some(changes) => {
                self.record_changes(o, before, &changes, internal);
                true
            }
            None => false,
        }
    }

    /// Record `o`'s `changes` from [`diff_records`] (`before` is the record
    /// they were found against).
    pub fn record_changes(
        &mut self,
        o: ObjectRef,
        before: &Map,
        changes: &[Change<'_>],
        internal: bool,
    ) {
        if !self.objects.contains_key(&o) {
            self.order.push(o);
            self.objects.insert(
                o,
                ObjectWrites {
                    order: before.keys().cloned().collect(),
                    keys: Vec::new(),
                },
            );
        }
        let w = self.objects.get_mut(&o).unwrap();
        for &(k, x, y) in changes {
            match w.keys.iter_mut().find(|(n, _)| n == k) {
                Some((_, kw)) => {
                    kw.last = y.cloned();
                    kw.internal &= internal;
                }
                None => w.keys.push((
                    k.clone(),
                    KeyWrite {
                        original: x.cloned(),
                        last: y.cloned(),
                        internal,
                    },
                )),
            }
        }
    }

    /// Flush only `o` (the host's `touch`).
    pub fn flush_one(&mut self, world: &mut World, o: ObjectRef) -> bool {
        let Some(i) = self.pending.iter().position(|(p, _, _)| *p == o) else {
            return false;
        };
        let (o, before, internal) = self.pending.remove(i);
        hold(world, o);
        let Some(after) = props_of(world, o) else {
            return false;
        };
        if *after == before {
            return false;
        }
        let flags = change_flags(&before, after);
        self.record_change_owned(o, before, after, internal);
        match o {
            ObjectRef::Brush(h) => world.commit_brush(h, flags),
            ObjectRef::Thing(h) => world.commit_thing(h, flags),
        };
        true
    }

    fn record_change(&mut self, o: ObjectRef, before: &Map, after: &Map, internal: bool) {
        match self.objects.get_mut(&o) {
            Some(w) => diff_keys(&mut w.keys, before, after, internal),
            None => self.record_new(o, before.clone(), after, internal),
        }
    }

    /// As `record_change`, taking the snapshot `begin` made: the first write
    /// of an object keeps it as its `before` instead of copying it again.
    fn record_change_owned(&mut self, o: ObjectRef, before: Map, after: &Map, internal: bool) {
        match self.objects.get_mut(&o) {
            Some(w) => diff_keys(&mut w.keys, &before, after, internal),
            None => self.record_new(o, before, after, internal),
        }
    }

    /// `o`'s first write: `order` holds exactly the objects in `objects`,
    /// in first-write order, so a new entry is a push (no scan).
    fn record_new(&mut self, o: ObjectRef, before: Map, after: &Map, internal: bool) {
        self.order.push(o);
        let w = self.objects.entry(o).or_insert(ObjectWrites {
            order: before.keys().cloned().collect(),
            keys: Vec::new(),
        });
        diff_keys(&mut w.keys, &before, after, internal);
    }

    /// Mutate `o`'s record in place with `f`, which changes only `keys`, and
    /// record and journal the change: what `begin`, the mutation and
    /// `flush_one` do, without copying or comparing the rest of the record
    /// (a brush's geometry). The streaming hot path (thousands of parks at
    /// F5). Returns whether anything changed.
    pub fn write_keys(
        &mut self,
        world: &mut World,
        o: ObjectRef,
        keys: &[&str],
        internal: bool,
        f: impl FnOnce(&mut Map),
    ) -> bool {
        let Some(rec) = props_of(world, o) else {
            return false;
        };
        let before: Vec<Option<Value>> = keys.iter().map(|k| rec.get(*k).cloned()).collect();
        let order =
            (!self.objects.contains_key(&o)).then(|| rec.keys().cloned().collect::<Vec<_>>());
        #[cfg(debug_assertions)]
        let whole = rec.clone();
        let rec = match o {
            ObjectRef::Brush(h) => world.brush_record_mut(h),
            ObjectRef::Thing(h) => world.thing_props_mut(h),
        };
        let Some(rec) = rec else { return false };
        f(rec);
        hold(world, o);
        let Some(rec) = props_of(world, o) else {
            return false;
        };
        #[cfg(debug_assertions)]
        for (k, v) in whole.iter().chain(rec.iter()) {
            // (A NaN, which an input may have left, is not equal to itself.)
            let same = |a: Option<&Value>, b: Option<&Value>| {
                a == b || format!("{a:?}") == format!("{b:?}")
            };
            debug_assert!(
                keys.contains(&k.as_str()) || same(whole.get(k), rec.get(k)),
                "write_keys: {k} changed but was not named ({v:?})"
            );
        }
        let mut flags = STATE;
        let (mut changed, mut live) = (false, true);
        for (k, b) in keys.iter().zip(before) {
            let a = rec.get(*k);
            if a == b.as_ref() {
                continue;
            }
            changed = true;
            live &= is_live_key(k);
            flags |= key_flags(k);
            let a = a.cloned();
            if let Some(order) = &order {
                if !self.objects.contains_key(&o) {
                    self.order.push(o);
                    self.objects.insert(
                        o,
                        ObjectWrites {
                            order: order.clone(),
                            keys: Vec::new(),
                        },
                    );
                }
            }
            let w = self.objects.get_mut(&o).expect("recorded above or earlier");
            match w.keys.iter_mut().find(|(n, _)| n == k) {
                Some((_, kw)) => {
                    kw.last = a;
                    kw.internal &= internal;
                }
                None => w.keys.push((
                    fio_json::Key::new(k),
                    KeyWrite {
                        original: b,
                        last: a,
                        internal,
                    },
                )),
            }
        }
        if changed {
            match o {
                ObjectRef::Brush(h) if live => world.commit_brush_live(h, flags),
                ObjectRef::Brush(h) => world.commit_brush(h, flags),
                ObjectRef::Thing(h) => world.commit_thing(h, flags),
            };
        }
        changed
    }

    /// [`WriteLog::write_keys`] over many rows of one store at once, on every
    /// core: the objects of `rows`, each named once. The `n`th of them gets
    /// `step(n, 0, rec)`, `step(n, 1, rec)`, ... until one answers `false`
    /// (no such step, `rec` untouched): the writes `write_keys` would have
    /// been given one after another. A step changes only `keys`, and depends
    /// only on the row and its record.
    ///
    /// The log is what those `write_keys` calls make it, in the order of
    /// `rows`. The journal gets one entry a changed row, the union of its
    /// steps' flags, and the row's revision goes up once. Streaming's Play
    /// start (every object of a big map parked), and the cells it switches
    /// as the player walks.
    pub fn write_rows(
        &mut self,
        world: &mut World,
        store: Store,
        rows: &[usize],
        keys: &[&str],
        internal: bool,
        step: impl Fn(usize, usize, &mut Map) -> bool + Sync + Send,
    ) {
        let live = keys.iter().all(|k| is_live_key(k));
        // Interned once, not once a row.
        let names: Vec<fio_json::Key> = keys.iter().map(|k| fio_json::Key::new(k)).collect();
        // (row, its place in `rows`, the object), by row: the records are
        // lent out in one pass over the store.
        let mut listed: Vec<(usize, usize, ObjectRef)> = rows
            .iter()
            .enumerate()
            .map(|(n, &r)| (r, n, store.object(world, r)))
            .collect();
        listed.sort_unstable_by_key(|&(r, n, _)| (r, n));
        debug_assert!(
            listed.windows(2).all(|w| w[0].0 < w[1].0),
            "write_rows: a row named twice"
        );
        listed.dedup_by_key(|l| l.0);
        let mut records = match store {
            Store::Brushes => &mut world.brushes.records[..],
            Store::Things => &mut world.things.props[..],
        };
        let mut work: Vec<(usize, usize, ObjectRef, &mut Map)> = Vec::with_capacity(listed.len());
        let mut from = 0;
        for (r, n, o) in listed {
            let (rec, rest) = std::mem::take(&mut records)[r - from..]
                .split_first_mut()
                .expect("a row of the store");
            work.push((r, n, o, rec));
            (records, from) = (rest, r + 1);
        }
        let logged = &self.objects;
        let stage = fio_prof::Scope::new("rows written");
        let mut done = fio_par::map_owned(work, ROWS_PARALLEL_MIN, |(r, n, o, rec)| {
            let new = !logged.contains_key(&o);
            let w = write_steps(rec, keys, &names, new, internal, |i, rec| step(n, i, rec));
            let columns = match store {
                Store::Brushes => fio_world::store::brush_flags_of(rec),
                Store::Things => fio_world::store::thing_flags_of(rec),
            };
            (n, r, o, columns, w)
        });
        drop(stage);
        fio_prof::scope!("rows logged");
        done.sort_unstable_by_key(|d| d.0);
        self.objects.reserve(done.len());
        for (_, r, o, columns, w) in done {
            let Some(w) = w else { continue };
            match self.objects.get_mut(&o) {
                None => {
                    self.order.push(o);
                    self.objects.insert(
                        o,
                        ObjectWrites {
                            order: w.order,
                            keys: w.keys,
                        },
                    );
                }
                Some(have) => {
                    for (k, kw) in w.keys {
                        match have.keys.iter_mut().find(|(n, _)| *n == k) {
                            Some((_, old)) => {
                                old.last = kw.last;
                                old.internal &= internal;
                            }
                            None => have.keys.push((k, kw)),
                        }
                    }
                }
            }
            match store {
                Store::Brushes => world.commit_brush_flags(r, columns, w.flags, live),
                Store::Things => world.commit_thing_flags(r, columns, w.flags),
            }
        }
    }

    /// `write(n, rec)` on the `n`th object of `rows`, each named once, as
    /// that many [`WriteLog::write_keys`]: on every core when there are rows
    /// enough and cores to share them ([`WriteLog::write_rows`]), else one
    /// after another, which one core does sooner.
    pub fn write_each(
        &mut self,
        world: &mut World,
        store: Store,
        rows: &[usize],
        keys: &[&str],
        write: impl Fn(usize, &mut Map) + Sync + Send,
    ) {
        if rows.len() >= ROWS_PARALLEL_MIN && fio_par::threads() > 1 {
            return self.write_rows(world, store, rows, keys, false, |n, step, rec| {
                if step == 0 {
                    write(n, rec);
                }
                step == 0
            });
        }
        for (n, &r) in rows.iter().enumerate() {
            let o = store.object(world, r);
            self.write_keys(world, o, keys, false, |rec| write(n, rec));
        }
    }

    /// Every object the session has written to, in no order worth anything.
    pub fn written(&self) -> impl Iterator<Item = ObjectRef> + '_ {
        let moved = self.positions.keys().map(|h| ObjectRef::Thing(*h));
        self.objects.keys().copied().chain(moved)
    }

    /// Take `o`'s entry out of the log, its place in the order kept: the
    /// object's record is going away with it (`crate::paging`). It must be
    /// put back ([`WriteLog::put_writes`]) before the object is written to
    /// again, and before [`WriteLog::restore`].
    pub(crate) fn take_writes(&mut self, o: ObjectRef) -> Option<ObjectWrites> {
        self.objects.remove(&o)
    }

    pub(crate) fn writes(&self, o: ObjectRef) -> Option<&ObjectWrites> {
        self.objects.get(&o)
    }

    /// The entry [`WriteLog::take_writes`] took, back.
    pub(crate) fn put_writes(&mut self, o: ObjectRef, writes: ObjectWrites) {
        self.objects.insert(o, writes);
    }

    /// Whether the session has moved thing `h` from where it was authored.
    pub(crate) fn has_moved(&self, h: Handle) -> bool {
        self.positions.contains_key(&h)
    }

    /// Where thing `h` stands now, and its `rotation`, are authored from now
    /// on: Stop leaves them (`save_play_placement`).
    pub fn keep_placement(&mut self, h: Handle) {
        if self.positions.remove(&h).is_some() {
            self.pos_order.retain(|x| *x != h);
        }
        if let Some(w) = self.objects.get_mut(&ObjectRef::Thing(h)) {
            w.keys.retain(|(k, _)| k.as_str() != "rotation");
        }
    }

    /// `o`'s record as authored: what Stop would make of it now.
    pub fn authored(&self, world: &World, o: ObjectRef) -> Option<Map> {
        let now = props_of(world, o)?.clone();
        Some(match self.objects.get(&o) {
            Some(w) => restored(now, w, StopPolicy::RestoreAuthored).0,
            None => now,
        })
    }

    /// One value of [`WriteLog::authored`]'s record, without making it.
    pub fn authored_value<'a>(
        &'a self,
        world: &'a World,
        o: ObjectRef,
        key: &str,
    ) -> Option<&'a Value> {
        let logged = self
            .objects
            .get(&o)
            .and_then(|w| w.keys.iter().find(|(k, _)| k.as_str() == key));
        match logged {
            Some((_, w)) => w.original.as_ref(),
            None => props_of(world, o)?.get(key),
        }
    }

    /// The health and ammo monster `h` began with (`fio_ai::supplies`).
    pub fn began_with(&self, world: &World, h: Handle) -> (i64, i64) {
        let of = |key| {
            self.authored_value(world, ObjectRef::Thing(h), key)
                .and_then(fio_ai::props::py_int)
        };
        (
            of("health").unwrap_or(100),
            of("ammo").unwrap_or(fio_ai::supplies::DEFAULT_AMMO).max(0),
        )
    }

    /// Where a thing was authored: where Stop would put it now.
    pub fn authored_pos(&self, world: &World, h: Handle) -> Option<DVec3> {
        let now = world.things.pos[world.things.row(h)?];
        let moved = self.positions.get(&h).filter(|w| w.last == now);
        Some(moved.map_or(now, |w| w.original))
    }

    /// The session moves a thing (a carried entity): journalled, logged.
    pub fn set_thing_pos(&mut self, world: &mut World, h: Handle, pos: DVec3, internal: bool) {
        let Some(r) = world.things.row(h) else { return };
        let old = world.things.pos[r];
        if old == pos || !fio_world::reach::in_world(pos.to_array()) {
            return;
        }
        match self.positions.get_mut(&h) {
            Some(w) => {
                w.last = pos;
                w.internal &= internal;
            }
            None => {
                self.positions.insert(
                    h,
                    PosWrite {
                        original: old,
                        last: pos,
                        internal,
                    },
                );
                self.pos_order.push(h);
            }
        }
        world.set_thing_pos(h, pos);
    }

    /// The session turns a thing (a body that rolled): its `rotation`,
    /// logged, and journalled as a write of its state and as a turn.
    pub fn set_thing_turn(&mut self, world: &mut World, h: Handle, turn: [f64; 3]) {
        let o = ObjectRef::Thing(h);
        // What a host handed out and has not told of yet comes before it.
        self.flush_one(world, o);
        let turn = Value::Array(turn.map(Value::Float).to_vec());
        if self.write_keys(world, o, &["rotation"], false, |props| {
            props.insert("rotation", turn);
        }) {
            world.commit_thing(h, TURNED);
        }
    }

    /// Put back what the session wrote (see the module docs). Writes go
    /// through the world's write paths, so every consumer is told.
    pub fn restore(&mut self, world: &mut World, policy: StopPolicy) {
        self.pending.clear();
        // Each record is taken out, put back as it was on every core (it
        // depends on nothing but itself and its log), then committed in the
        // order of the session's first writes.
        let mut work: Vec<(ObjectRef, Map, ObjectWrites)> = Vec::with_capacity(self.order.len());
        for o in std::mem::take(&mut self.order) {
            let Some(writes) = self.objects.remove(&o) else {
                continue;
            };
            let rec = match o {
                ObjectRef::Brush(h) => world.brush_record_mut(h),
                ObjectRef::Thing(h) => world.thing_props_mut(h),
            };
            if let Some(rec) = rec {
                work.push((o, std::mem::take(rec), writes));
            }
        }
        let done = fio_par::map_owned(work, ROWS_PARALLEL_MIN, |(o, now, writes)| {
            let (rec, flags) = restored(now, &writes, policy);
            (o, rec, flags)
        });
        // Every record is back before the first commit: a commit that
        // moves an id looks through the other objects.
        let mut changed: Vec<(ObjectRef, u8)> = Vec::with_capacity(done.len());
        for (o, rec, flags) in done {
            let place = match o {
                ObjectRef::Brush(h) => world.brush_record_mut(h),
                ObjectRef::Thing(h) => world.thing_props_mut(h),
            };
            if let Some(place) = place {
                *place = rec;
            }
            changed.extend(flags.map(|f| (o, f)));
        }
        for (o, flags) in changed {
            match o {
                ObjectRef::Brush(h) => world.commit_brush(h, flags),
                ObjectRef::Thing(h) => world.commit_thing(h, flags),
            };
        }
        self.objects.clear();
        for h in std::mem::take(&mut self.pos_order) {
            let Some(w) = self.positions.remove(&h) else {
                continue;
            };
            let take = w.internal || policy == StopPolicy::RestoreAuthored;
            let Some(r) = world.things.row(h) else {
                continue;
            };
            if take && world.things.pos[r] == w.last {
                world.set_thing_pos(h, w.original);
            }
        }
        self.positions.clear();
    }
}

/// Before what was written is noted: `World::hold_brush`.
fn hold(world: &mut World, o: ObjectRef) {
    if let ObjectRef::Brush(h) = o {
        world.hold_brush(h);
    }
}

/// `now` with what the session wrote put back, and the journal flags of the
/// change (`None`: nothing changed, not even the keys' order). The keys the
/// record had before the session come first, in their order, then the rest
/// in theirs. Values are moved, never copied (an angled brush's geometry).
fn restored(now: Map, writes: &ObjectWrites, policy: StopPolicy) -> (Map, Option<u8>) {
    let keys_now: Vec<fio_json::Key> = now.keys().cloned().collect();
    let mut left: Vec<(fio_json::Key, Option<Value>)> = now
        .into_entries()
        .into_iter()
        .map(|(k, v)| (k, Some(v)))
        .collect();
    let (mut changed, mut flags) = (false, STATE);
    // The key's value after Stop, given its value now.
    let mut settle = |k: &fio_json::Key, v: Option<Value>| -> Option<Value> {
        let Some((_, w)) = writes.keys.iter().find(|(n, _)| n == k) else {
            return v;
        };
        let take = w.internal || policy == StopPolicy::RestoreAuthored;
        // The editor changed it after the session's last write: keep.
        if !take || v != w.last {
            return v;
        }
        if w.original != v {
            changed = true;
            flags |= key_flags(k);
        }
        w.original.clone()
    };
    let mut out: Vec<(fio_json::Key, Value)> = Vec::with_capacity(left.len());
    let mut hint = 0;
    for k in &writes.order {
        // Mostly in the same order: look where the last one was found first.
        let at = (hint..left.len())
            .chain(0..hint.min(left.len()))
            .find(|&i| left[i].0 == *k);
        let v = at.and_then(|i| {
            hint = i + 1;
            left[i].1.take()
        });
        if let Some(v) = settle(k, v) {
            out.push((k.clone(), v));
        }
    }
    for (k, v) in left {
        if let Some(v) = v.and_then(|v| settle(&k, Some(v))) {
            out.push((k, v));
        }
    }
    let same_order =
        out.len() == keys_now.len() && out.iter().zip(&keys_now).all(|((k, _), n)| k == n);
    let rec = Map::from_unique_entries(out);
    (rec, (changed || !same_order).then_some(flags))
}

/// Note in `keys` every key whose value differs between `before` and
/// `after`: its first original and its latest value.
/// One key's change: `(key, before value, after value)`.
pub type Change<'a> = (&'a fio_json::Key, Option<&'a Value>, Option<&'a Value>);

/// How `after` differs from `before`, in `diff_keys` order (keys of
/// `before` whose value changed or went, then keys `after` added); `None`
/// when the records are equal (same keys, same order, same values). One
/// positional pass when both hold the same keys in the same order (an AI
/// tick rewriting values), else lookups hinted by position. Read-only, so
/// many records can be compared at once.
pub fn diff_records<'a>(before: &'a Map, after: &'a Map) -> Option<Vec<Change<'a>>> {
    let (b, a) = (before.entries(), after.entries());
    let mut changes: Vec<Change<'a>> = Vec::new();
    if before.same_keys(after) {
        for ((k, x), (_, y)) in b.iter().zip(a) {
            if x != y {
                changes.push((k, Some(x), Some(y)));
            }
        }
        return (!changes.is_empty()).then_some(changes);
    }
    let mut hint = 0;
    for (k, x) in b {
        match fio_json::find_hinted(a, k, hint) {
            Some(j) => {
                hint = j + 1;
                if a[j].1 != *x {
                    changes.push((k, Some(x), Some(&a[j].1)));
                }
            }
            None => changes.push((k, Some(x), None)),
        }
    }
    for (j, (k, y)) in a.iter().enumerate() {
        if fio_json::find_hinted(b, k, j).is_none() {
            changes.push((k, None, Some(y)));
        }
    }
    // Same entries in another order: no key changed, but the records
    // differ (the general path records the object all the same).
    Some(changes)
}

fn diff_keys(keys: &mut Vec<(fio_json::Key, KeyWrite)>, before: &Map, after: &Map, internal: bool) {
    let changed = before
        .iter()
        .filter(|(k, b)| after.get(*k) != Some(*b))
        .map(|(k, _)| k)
        .chain(after.keys().filter(|k| !before.contains_key(*k)));
    for k in changed {
        let (b, a) = (before.get(k), after.get(k));
        match keys.iter_mut().find(|(n, _)| n == k) {
            Some((_, w)) => {
                w.last = a.cloned();
                w.internal &= internal;
            }
            None => keys.push((
                k.clone(),
                KeyWrite {
                    original: b.cloned(),
                    last: a.cloned(),
                    internal,
                },
            )),
        }
    }
}

#[cfg(test)]
mod record_against_tests {
    use super::*;

    /// A turn is logged, journalled and taken back as a write through
    /// `begin` and `flush_one` is, whatever the map says of the thing's
    /// rotation, and while a host's write to the same thing is waiting.
    #[test]
    fn a_turn_is_written_as_the_general_path_writes_it() {
        let doc = fio_json::parse(
            r#"{"brushes": [], "things": [
            {"type": "Model", "pos": [0, 0, 0], "properties": {"id": "a", "rotation": [0, 90, 0], "x": 1}},
            {"type": "Model", "pos": [0, 0, 0], "properties": {"id": "b", "rotation": "none"}},
            {"type": "Model", "pos": [0, 0, 0], "properties": {"id": "c"}}]}"#,
        )
        .unwrap();
        let run = |fast: bool, policy: StopPolicy| {
            let mut world = World::from_level(&doc).unwrap();
            let cursor = world.subscribe_things(fio_world::journal::ALL);
            let mut log = WriteLog::default();
            let mut seen = Vec::new();
            let turns = [
                [0.0, 90.0, 0.0],
                [1.0, 2.0, 3.0],
                [1.0, 2.0, 3.0],
                [-0.0, 2.0, 3.5],
            ];
            for (step, turn) in turns.into_iter().enumerate() {
                for row in 0..3 {
                    let h = world.things.handle(row);
                    let o = ObjectRef::Thing(h);
                    if step == 1 {
                        log.begin(&world, o, false);
                        world
                            .thing_props_mut(h)
                            .unwrap()
                            .insert("waiting", Value::Int(row as i64));
                    }
                    if fast {
                        log.set_thing_turn(&mut world, h, turn);
                    } else {
                        log.begin(&world, o, false);
                        let turn = Value::Array(turn.map(Value::Float).to_vec());
                        world.thing_props_mut(h).unwrap().insert("rotation", turn);
                        if log.flush_one(&mut world, o) {
                            world.commit_thing(h, TURNED);
                        }
                    }
                }
                seen.push(format!(
                    "{:?} {} {:?}",
                    world.drain_things(cursor),
                    log.dump(),
                    world.things.props
                ));
            }
            log.restore(&mut world, policy);
            (seen, fio_json::dumps_compact(&world.to_level()))
        };
        for policy in [StopPolicy::RestoreAuthored, StopPolicy::KeepPlayChanges] {
            let (fast, general) = (run(true, policy), run(false, policy));
            assert_eq!(fast, general);
        }
        let authored = fio_json::dumps_compact(&World::from_level(&doc).unwrap().to_level());
        assert_eq!(run(true, StopPolicy::RestoreAuthored).1, authored);
    }

    #[test]
    fn record_against_logs_what_the_general_path_logs() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let long = "a_property_name_long_enough_not_to_be_interned_at_all_here";
        let pool: Vec<String> = (0..10)
            .map(|i| format!("k{i}"))
            .chain([long.to_string()])
            .collect();
        let value = |v: u64| match v % 4 {
            0 => Value::Int(v as i64),
            1 => Value::Bool(v % 8 == 1),
            2 => Value::Str(format!("s{v}").into()),
            _ => Value::Float(v as f64 / 2.0),
        };
        let random_map = |next: &mut dyn FnMut(u64) -> u64| {
            let mut m = Map::new();
            for k in &pool {
                if next(3) != 0 {
                    m.insert(k.as_str(), value(next(6)));
                }
            }
            m
        };
        let objects: Vec<ObjectRef> = (0..4u32)
            .map(|i| ObjectRef::Thing(Handle { slot: i, gen: 0 }))
            .collect();
        for round in 0..400 {
            let (mut general, mut fast) = (WriteLog::default(), WriteLog::default());
            for step in 0..12 {
                let o = objects[next(4) as usize];
                let before = random_map(&mut next);
                // After: the same record edited a little (values changed,
                // keys popped and set again, keys added or removed), or a
                // fresh one.
                let mut after = before.clone();
                match next(5) {
                    0 => after = random_map(&mut next),
                    1 => {}
                    _ => {
                        for _ in 0..next(4) {
                            let k = &pool[next(pool.len() as u64) as usize];
                            match next(3) {
                                0 => {
                                    after.remove(k);
                                }
                                1 => {
                                    let v = after.remove(k).unwrap_or(Value::Null);
                                    after.insert(k.as_str(), v);
                                }
                                _ => {
                                    after.insert(k.as_str(), value(next(6)));
                                }
                            }
                        }
                    }
                }
                let internal = next(2) == 0;
                if after != before {
                    general.record_change(o, &before, &after, internal);
                }
                let r = fast.record_against(o, &before, &after, internal);
                assert_eq!(r, after != before, "round {round} step {step}");
                assert_eq!(
                    format!("{general:?}"),
                    format!("{fast:?}"),
                    "round {round} step {step}"
                );
            }
        }
    }

    /// Moved, then put out of the world by any of the ways to write (which
    /// leaves it where it was), an object is back at Stop where it began.
    #[test]
    fn what_was_put_out_of_the_world_is_back_at_stop() {
        let doc = r#"{"brushes":[{"id":"b","pos":[1,2,3],"size":[64,64,64]}],"things":[{"type":"light","pos":[4,5,6],"properties":{"id":"t"}}]}"#;
        for way in 0..3 {
            let mut w = World::from_level(&fio_json::parse(doc).unwrap()).unwrap();
            let (b, t) = (w.brushes.handle(0), w.things.handle(0));
            let mut log = WriteLog::default();
            for x in [100.0, 1e300, f64::NAN] {
                let v = Value::vec3([x, 0.0, 0.0]);
                let o = ObjectRef::Brush(b);
                if way == 0 {
                    log.write_keys(&mut w, o, &["pos"], false, |r| {
                        r.insert("pos", v);
                    });
                } else {
                    log.begin(&w, o, false);
                    w.brush_record_mut(b).unwrap().insert("pos", v);
                    if way == 1 {
                        log.flush(&mut w);
                    } else {
                        log.flush_one(&mut w, o);
                    }
                }
                log.set_thing_pos(&mut w, t, DVec3::new(x, 0.0, 0.0), false);
            }
            assert_eq!(
                w.brushes.records[0].get("pos").unwrap().as_vec3(),
                Some([100.0, 0.0, 0.0]),
                "{way}"
            );
            assert_eq!(w.things.pos[0].to_array(), [100.0, 0.0, 0.0]);
            log.restore(&mut w, StopPolicy::RestoreAuthored);
            assert_eq!(
                w.brushes.records[0].get("pos").unwrap().as_vec3(),
                Some([1.0, 2.0, 3.0]),
                "{way}"
            );
            assert_eq!(w.things.pos[0].to_array(), [4.0, 5.0, 6.0]);
        }
    }

    /// Stop's rebuilt record (values moved) is the one made by copying each
    /// key across, the way `restore` first did it, for random records,
    /// session writes and editor edits, under both policies.
    #[test]
    fn restored_records_are_those_copied_key_by_key() {
        fn copied(now: &Map, writes: &ObjectWrites, policy: StopPolicy) -> (Map, Option<u8>) {
            let restore_key = |k: &str| -> Option<&KeyWrite> {
                let (_, w) = writes.keys.iter().find(|(n, _)| n == k)?;
                let take = w.internal || policy == StopPolicy::RestoreAuthored;
                (take && now.get(k) == w.last.as_ref()).then_some(w)
            };
            let mut out = Map::new();
            for k in &writes.order {
                let v = match restore_key(k) {
                    Some(w) => w.original.as_ref(),
                    None => now.get(k),
                };
                if let Some(v) = v {
                    out.insert(k.clone(), v.clone());
                }
            }
            for (k, v) in now.iter() {
                if out.contains_key(k) {
                    continue;
                }
                let v = match restore_key(k) {
                    Some(w) => w.original.as_ref(),
                    None => Some(v),
                };
                if let Some(v) = v {
                    out.insert(k.clone(), v.clone());
                }
            }
            let flags = (out != *now).then(|| change_flags(now, &out));
            (out, flags)
        }
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        let pool = [
            "pos", "size", "hidden", "geometry", "id", "a", "b", "c", "d",
        ];
        let o = ObjectRef::Thing(Handle { slot: 0, gen: 0 });
        let mut changed = 0;
        for round in 0..4000 {
            let edit = |m: &mut Map, next: &mut dyn FnMut(u64) -> u64| {
                for _ in 0..next(4) {
                    let k = pool[next(pool.len() as u64) as usize];
                    if next(3) == 0 {
                        m.remove(k);
                    } else {
                        m.insert(k, Value::Int(next(3) as i64));
                    }
                }
            };
            let mut now = Map::new();
            edit(&mut now, &mut next);
            edit(&mut now, &mut next);
            let mut log = WriteLog::default();
            for _ in 0..3 {
                let before = now.clone();
                edit(&mut now, &mut next);
                log.record_against(o, &before, &now, next(2) == 0);
                if next(3) == 0 {
                    edit(&mut now, &mut next); // the editor's, not logged
                }
            }
            let Some(writes) = log.objects.get(&o) else {
                continue;
            };
            for policy in [StopPolicy::RestoreAuthored, StopPolicy::KeepPlayChanges] {
                let want = copied(&now, writes, policy);
                changed += usize::from(want.1.is_some());
                assert_eq!(restored(now.clone(), writes, policy), want, "round {round}");
            }
        }
        assert!(changed > 1000, "{changed}");
    }
}
