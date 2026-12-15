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
use fio_world::journal::{MOVED, SHAPE, STATE, VISIBILITY};
use fio_world::fasthash::FastMap;
use fio_world::{Handle, ObjectRef, World};

/// One key's history in this session.
#[derive(Clone, Debug)]
struct KeyWrite {
    /// The authored value (`None`: the key was absent).
    original: Option<Value>,
    /// What the session last wrote (`None`: it removed the key).
    last: Option<Value>,
    /// A session-internal write (group followers, carried entities): put
    /// back under every [`StopPolicy`].
    internal: bool,
}

#[derive(Clone, Debug)]
struct ObjectWrites {
    /// The record's keys, in order, before the session's first write (what
    /// Stop restores the order from; the values are in `keys`).
    order: Vec<fio_json::Key>,
    keys: Vec<(fio_json::Key, KeyWrite)>,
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

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Record every pending mutation and commit it to the world (columns,
    /// id index, journal). Returns the objects that actually changed.
    pub fn flush(&mut self, world: &mut World) -> Vec<ObjectRef> {
        let pending = std::mem::take(&mut self.pending);
        let mut changed = Vec::new();
        for (o, before, internal) in pending {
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

    /// Flush only `o` (the host's `touch`).
    pub fn flush_one(&mut self, world: &mut World, o: ObjectRef) -> bool {
        let Some(i) = self.pending.iter().position(|(p, _, _)| *p == o) else {
            return false;
        };
        let (o, before, internal) = self.pending.remove(i);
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
        let order = (!self.objects.contains_key(&o)).then(|| rec.keys().cloned().collect::<Vec<_>>());
        #[cfg(debug_assertions)]
        let whole = rec.clone();
        let rec = match o {
            ObjectRef::Brush(h) => world.brush_record_mut(h),
            ObjectRef::Thing(h) => world.thing_props_mut(h),
        };
        let Some(rec) = rec else { return false };
        f(rec);
        let rec = &*rec;
        #[cfg(debug_assertions)]
        for (k, v) in whole.iter().chain(rec.iter()) {
            debug_assert!(
                keys.contains(&k.as_str()) || whole.get(k) == rec.get(k),
                "write_keys: {k} changed but was not named ({v:?})"
            );
        }
        let mut flags = STATE;
        let mut changed = false;
        for (k, b) in keys.iter().zip(before) {
            let a = rec.get(*k);
            if a == b.as_ref() {
                continue;
            }
            changed = true;
            match *k {
                "pos" => flags |= MOVED,
                "size" | "geometry" | "patch" => flags |= SHAPE,
                "hidden" => flags |= VISIBILITY,
                _ => {}
            }
            let a = a.cloned();
            if let Some(order) = &order {
                if !self.objects.contains_key(&o) {
                    self.order.push(o);
                    self.objects.insert(o, ObjectWrites { order: order.clone(), keys: Vec::new() });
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
                ObjectRef::Brush(h) => world.commit_brush(h, flags),
                ObjectRef::Thing(h) => world.commit_thing(h, flags),
            };
        }
        changed
    }

    /// The session moves a thing (a carried entity): journalled, logged.
    pub fn set_thing_pos(&mut self, world: &mut World, h: Handle, pos: DVec3, internal: bool) {
        let Some(r) = world.things.row(h) else { return };
        let old = world.things.pos[r];
        if old == pos {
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

    /// Put back what the session wrote (see the module docs). Writes go
    /// through the world's write paths, so every consumer is told.
    pub fn restore(&mut self, world: &mut World, policy: StopPolicy) {
        self.pending.clear();
        for o in std::mem::take(&mut self.order) {
            let Some(writes) = self.objects.remove(&o) else {
                continue;
            };
            let Some(now) = props_of(world, o).cloned() else {
                continue;
            };
            let restore_key = |k: &str| -> Option<&KeyWrite> {
                let (_, w) = writes.keys.iter().find(|(n, _)| n == k)?;
                let take = w.internal || policy == StopPolicy::RestoreAuthored;
                // The editor changed it after the session's last write: keep.
                (take && now.get(k) == w.last.as_ref()).then_some(w)
            };
            let mut out = Map::with_capacity(now.len());
            for k in writes.order.iter() {
                match restore_key(k) {
                    Some(w) => {
                        if let Some(v) = &w.original {
                            out.insert(k.clone(), v.clone());
                        }
                    }
                    None => {
                        if let Some(v) = now.get(k) {
                            out.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
            for (k, v) in now.iter() {
                // In `order` (and so already placed): every such key that
                // is still there was put in `out` by the loop above.
                if out.contains_key(k) {
                    continue;
                }
                match restore_key(k) {
                    Some(w) => {
                        if let Some(orig) = &w.original {
                            out.insert(k.clone(), orig.clone());
                        }
                    }
                    None => {
                        out.insert(k.clone(), v.clone());
                    }
                }
            }
            if out == now {
                continue;
            }
            let flags = change_flags(&now, &out);
            match o {
                ObjectRef::Brush(h) => {
                    if let Some(rec) = world.brush_record_mut(h) {
                        *rec = out;
                        world.commit_brush(h, flags);
                    }
                }
                ObjectRef::Thing(h) => {
                    if let Some(p) = world.thing_props_mut(h) {
                        *p = out;
                        world.commit_thing(h, flags);
                    }
                }
            }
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

/// Note in `keys` every key whose value differs between `before` and
/// `after`: its first original and its latest value.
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
