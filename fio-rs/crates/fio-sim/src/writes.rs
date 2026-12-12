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

use std::collections::HashMap;

use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::journal::{MOVED, SHAPE, STATE, VISIBILITY};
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
    /// The record as it was before the session's first write (its key order).
    before: Map,
    keys: Vec<(String, KeyWrite)>,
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
    objects: HashMap<ObjectRef, ObjectWrites>,
    order: Vec<ObjectRef>,
    positions: HashMap<Handle, PosWrite>,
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

    /// Begin an internal replacement whose listed keys are runtime-only,
    /// even when they arrived from a serialized Play save. On Stop those
    /// fields are removed, matching Python logic_groups.detach for a saved
    /// `group_follower`.
    pub fn begin_without_original_fields(
        &mut self,
        world: &World,
        o: ObjectRef,
        internal: bool,
        fields: &[&str],
    ) {
        if self.pending.iter().any(|(p, _, _)| *p == o) {
            return;
        }
        if let Some(record) = props_of(world, o) {
            let mut before = record.clone();
            for field in fields {
                before.remove(*field);
            }
            self.pending.push((o, before, internal));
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
            let after = after.clone();
            self.record_change(o, &before, &after, internal);
            let flags = change_flags(&before, &after);
            match o {
                ObjectRef::Brush(h) => world.commit_brush(h, flags),
                ObjectRef::Thing(h) => world.commit_thing(h, flags),
            };
            changed.push(o);
        }
        changed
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
        let after = after.clone();
        self.record_change(o, &before, &after, internal);
        let flags = change_flags(&before, &after);
        match o {
            ObjectRef::Brush(h) => world.commit_brush(h, flags),
            ObjectRef::Thing(h) => world.commit_thing(h, flags),
        };
        true
    }

    fn record_change(&mut self, o: ObjectRef, before: &Map, after: &Map, internal: bool) {
        let entry = self.objects.entry(o).or_insert_with(|| ObjectWrites {
            before: before.clone(),
            keys: Vec::new(),
        });
        if !self.order.contains(&o) {
            self.order.push(o);
        }
        let mut keys: Vec<&String> = before.keys().collect();
        for k in after.keys() {
            if !before.contains_key(k) {
                keys.push(k);
            }
        }
        for k in keys {
            let (b, a) = (before.get(k), after.get(k));
            if b == a {
                continue;
            }
            match entry.keys.iter_mut().find(|(n, _)| n == k) {
                Some((_, w)) => {
                    w.last = a.cloned();
                    w.internal &= internal;
                }
                None => entry.keys.push((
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
            for (k, _) in writes.before.iter() {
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
                if writes.before.contains_key(k) {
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
