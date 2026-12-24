//! Who of the World's things the tick's stages keep a row for, and which of
//! those have been written since the stage last asked.
//!
//! A stage's table (the timers that run, the models that turn, the Effects)
//! is made at Play start and changes when a thing it was made from does. The
//! thing journal says what changed; [`Watch`] reads it once for all of them
//! and leaves each stage the things that are its own. A stage whose list is
//! empty has nothing to look at, whatever the size of the map.

use fio_logic::EntityRef;
use fio_world::journal::{Cursor, MOVED, STATE};
use fio_world::{Handle, ObjectRef, World};

use crate::index::EntityIndex;
use crate::writes::WriteLog;

/// A stage's things, one bit each.
pub type Role = u16;

/// Logic timers (`fio_logic::timing`).
pub const TIMER: Role = 1;
/// PathNodes, as movers and lights travel by them ([`Watch::nodes`]).
pub const NODE: Role = 1 << 1;
/// Lights and decals on a mover (`crate::parenting`).
pub const LIGHT_ON: Role = 1 << 2;
pub const DECAL_ON: Role = 1 << 3;
/// Solid models that are carried or turn (`crate::groups::CarriedModels`).
pub const CARRIED: Role = 1 << 4;
/// Models with a Rotate animation (`crate::model_rotate`).
pub const TURNS: Role = 1 << 5;
/// Lights that travel (`crate::light_paths`).
pub const TRAVELS: Role = 1 << 6;
/// Effects (`crate::explosions::effects`).
pub const EFFECT: Role = 1 << 7;
/// Props, which may be explosive (`crate::explosions`).
pub const PROP: Role = 1 << 8;

const ROLES: usize = 9;

/// What each role is told of (coming and going besides).
const HEARS: [u8; ROLES] = [
    STATE,
    STATE | MOVED,
    MOVED,
    MOVED,
    MOVED,
    STATE,
    STATE,
    STATE | MOVED,
    STATE,
];

/// The roles every thing of a kind has. (The others are given by the stage
/// that made a row for the thing: [`Watch::add`].)
fn of_kind(kind: &str) -> Role {
    match kind {
        "logictimer" => TIMER,
        "pathnode" => NODE,
        crate::explosions::effects::EFFECT_KIND => EFFECT,
        "prop" | "propphysics" => PROP,
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    /// Whose slot it was when last looked at.
    who: Option<Handle>,
    roles: Role,
    /// The roles whose list it is in already.
    told: Role,
}

/// See the module docs. The one writer is the session, by [`Watch::sync`].
#[derive(Debug, Default)]
pub struct Watch {
    cursor: Option<Cursor>,
    slots: Vec<Slot>,
    lists: [Vec<Handle>; ROLES],
    /// The roles whose stage must read all it has again: the journal ran on
    /// too far.
    lost: Role,
    /// The roles a thing of which has come or gone, until who keeps a list of
    /// them has it as it is now.
    pub moved: Role,
    /// Moves on when a PathNode comes, goes, moves or is written: what was
    /// worked out from them is right while it stands.
    pub nodes: u64,
    /// How many records of the journal and rows of the stages' tables have
    /// been looked at (`crate::watch::tests`).
    pub looked: u64,
}

impl Watch {
    /// Play starts: every thing's roles by its kind.
    pub fn start(world: &mut World) -> Watch {
        let mut out = Watch {
            cursor: Some(world.subscribe_things(STATE | MOVED)),
            ..Watch::default()
        };
        let t = &world.things;
        for r in 0..t.len() {
            let h = t.handle(r);
            let roles = of_kind(&t.kind[r]);
            *out.slot(h.slot) = Slot {
                who: Some(h),
                roles,
                told: 0,
            };
        }
        out
    }

    pub fn stop(&mut self, world: &mut World) {
        if let Some(c) = self.cursor.take() {
            world.unsubscribe_things(c);
        }
    }

    fn slot(&mut self, slot: u32) -> &mut Slot {
        let i = slot as usize;
        if self.slots.len() <= i {
            self.slots.resize(i + 1, Slot::default());
        }
        &mut self.slots[i]
    }

    /// A stage has a row for `h` from now on.
    pub fn add(&mut self, role: Role, h: Handle) {
        let s = self.slot(h.slot);
        if s.who != Some(h) {
            *s = Slot {
                who: Some(h),
                ..Slot::default()
            };
        }
        s.roles |= role;
    }

    pub fn has(&self, role: Role, h: Handle) -> bool {
        let s = self.slots.get(h.slot as usize);
        s.is_some_and(|s| s.who == Some(h) && s.roles & role != 0)
    }

    fn tell(lists: &mut [Vec<Handle>; ROLES], s: &mut Slot, roles: Role) {
        let Some(who) = s.who else { return };
        let mut left = roles & !s.told;
        s.told |= left;
        while left != 0 {
            lists[left.trailing_zeros() as usize].push(who);
            left &= left - 1;
        }
    }

    /// Read what the World has been told of since the last call.
    pub fn sync(&mut self, world: &mut World) {
        let Some(cursor) = self.cursor else { return };
        let Watch {
            slots,
            lists,
            nodes,
            looked,
            moved,
            ..
        } = self;
        let told = world.visit_things(cursor, |things, slot, flags| {
            *looked += 1;
            let i = slot as usize;
            if slots.len() <= i {
                slots.resize(i + 1, Slot::default());
            }
            let s = &mut slots[i];
            let row = things.slot_row(slot);
            let who = row.map(|r| things.handle(r));
            if s.who != who {
                // Whoever had the slot has gone; whoever has it has come.
                *nodes += u64::from(s.roles & NODE != 0);
                Self::tell(lists, s, s.roles);
                *moved |= s.roles;
                *s = Slot {
                    who,
                    roles: row.map_or(0, |r| of_kind(&things.kind[r])),
                    told: 0,
                };
                *nodes += u64::from(s.roles & NODE != 0);
                *moved |= s.roles;
                Self::tell(lists, s, s.roles);
                return;
            }
            let mut left = s.roles;
            while left != 0 {
                let k = left.trailing_zeros() as usize;
                left &= left - 1;
                if HEARS[k] & flags != 0 {
                    *nodes += u64::from(1 << k == NODE);
                    Self::tell(lists, s, 1 << k);
                }
            }
        });
        if !told {
            self.start_again(world);
        }
    }

    /// The journal ran on too far: every stage reads all it has again. The
    /// things that have come since have their roles by their kind.
    fn start_again(&mut self, world: &World) {
        let t = &world.things;
        let was = std::mem::take(&mut self.slots);
        for r in 0..t.len() {
            let h = t.handle(r);
            let had = was.get(h.slot as usize).filter(|s| s.who == Some(h));
            let roles = had.map_or_else(|| of_kind(&t.kind[r]), |s| s.roles);
            *self.slot(h.slot) = Slot {
                who: Some(h),
                roles,
                told: 0,
            };
        }
        self.lists.iter_mut().for_each(Vec::clear);
        (self.lost, self.moved) = (!0, !0);
        self.nodes += 1;
    }

    /// The things of `role` written, come or gone since the last call, into
    /// `out`, each once. False: they are not known, and all of the role are
    /// to be read again.
    pub fn take(&mut self, role: Role, out: &mut Vec<Handle>) -> bool {
        out.clear();
        let list = &mut self.lists[role.trailing_zeros() as usize];
        out.append(list);
        for h in &*out {
            let s = &mut self.slots[h.slot as usize];
            if s.who == Some(*h) {
                s.told &= !role;
            }
        }
        let lost = self.lost & role != 0;
        self.lost &= !role;
        !lost
    }

    /// Whether a thing of `role` has been written that no stage knows of
    /// yet. (Between ticks, when the World is not ours to read on in.)
    pub fn waits(&self, world: &World, role: Role) -> bool {
        let Some(cursor) = self.cursor else {
            return true;
        };
        let k = role.trailing_zeros() as usize;
        let mut any = !self.lists[k].is_empty() || self.lost & role != 0;
        let told = world.peek_things(cursor, |slot, flags| {
            let s = self.slots.get(slot as usize);
            any |= s.is_none_or(|s| s.roles & role != 0 && HEARS[k] & flags != 0);
        });
        any || !told
    }

    /// The timers written since the last call, those a chain in progress has
    /// written and not told the World of yet too.
    pub(crate) fn timers(
        &mut self,
        world: &mut World,
        index: &EntityIndex,
        writes: &WriteLog,
        out: &mut Vec<EntityRef>,
    ) -> bool {
        self.sync(world);
        let mut things = Vec::new();
        let told = self.take(TIMER, &mut things);
        for o in writes.pending() {
            if let ObjectRef::Thing(h) = o {
                if self.has(TIMER, h) {
                    things.push(h);
                }
            }
        }
        let refs = things.iter().map(|&h| index.lookup(ObjectRef::Thing(h)));
        let before = out.len();
        out.extend(refs.flatten());
        // (One the index does not know: it is not to be passed over.)
        told && out.len() - before == things.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(n: usize) -> World {
        let t: Vec<String> = (0..n)
            .map(|i| {
                let kind = ["logic_timer", "path_node", "light", "effect"][i % 4];
                format!(r#"{{"type":"{kind}","pos":[{i},0,0],"properties":{{"id":"t{i}"}}}}"#)
            })
            .collect();
        let text = format!(r#"{{"brushes":[],"things":[{}]}}"#, t.join(","));
        World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
    }

    #[test]
    fn each_stage_is_told_of_its_own_things_once() {
        let mut w = world(8);
        let of = |w: &World, r: usize| w.things.handle(r);
        let mut watch = Watch::start(&mut w);
        let light = of(&w, 2);
        watch.add(LIGHT_ON, light);
        let mut out = Vec::new();
        let on = fio_json::Value::Bool(true);
        for _ in 0..3 {
            for r in 0..8 {
                let h = of(&w, r);
                w.set_thing_property(h, "x", on.clone());
            }
        }
        assert!(watch.waits(&w, TIMER) && !watch.waits(&w, LIGHT_ON));
        watch.sync(&mut w);
        assert!(watch.take(TIMER, &mut out));
        assert_eq!(out, [of(&w, 0), of(&w, 4)]);
        assert!(watch.take(LIGHT_ON, &mut out));
        assert!(out.is_empty(), "written, not moved");
        assert_eq!(watch.nodes, 6);
        assert!(watch.take(TIMER, &mut out) && out.is_empty());
        w.set_thing_pos(light, fio_math::DVec3::new(9.0, 0.0, 0.0));
        watch.sync(&mut w);
        assert!(watch.take(LIGHT_ON, &mut out));
        assert_eq!(out, [light]);
        // One goes and another has its slot: both are told of.
        let gone = of(&w, 3);
        w.remove_thing(gone);
        let rec = r#"{"type":"effect","pos":[0,0,0],"properties":{"id":"new"}}"#;
        let rec = fio_json::parse(rec).unwrap();
        let new = w.add_thing_record(rec.as_object().unwrap());
        assert_eq!(new.slot, gone.slot);
        watch.sync(&mut w);
        out.clear();
        assert!(watch.take(EFFECT, &mut out));
        assert!(out.contains(&gone) && out.contains(&new), "{out:?}");
        assert!(watch.has(EFFECT, new) && !watch.has(EFFECT, gone));
        // Nothing written, nothing looked at.
        let looked = watch.looked;
        watch.sync(&mut w);
        assert_eq!(watch.looked, looked);
    }

    #[test]
    fn a_journal_that_ran_on_has_every_stage_read_again() {
        let mut w = world(8);
        let mut watch = Watch::start(&mut w);
        let light = w.things.handle(2);
        watch.add(LIGHT_ON, light);
        for i in 0..=fio_world::journal::PENDING_LIMIT {
            w.set_thing_pos(light, fio_math::DVec3::new(i as f64 % 9.0, 0.0, 0.0));
        }
        watch.sync(&mut w);
        let mut out = Vec::new();
        assert!(!watch.take(LIGHT_ON, &mut out));
        assert!(!watch.take(TIMER, &mut out));
        assert!(watch.take(TIMER, &mut out), "told once");
        assert!(watch.has(LIGHT_ON, light));
    }
}
