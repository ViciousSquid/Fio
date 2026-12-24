//! The lights the lit pick-ups are lit by (`light_slots`: the entities'
//! lights, less the hidden ones in Play, the Effects', the armed projectiles'
//! and the emissive brushes' and screens'), filed by where they reach. Each
//! is written when it changes, and what changed is handed on, so that a fire
//! that flickers has the pick-ups about it lit again and no other.

use std::collections::BTreeMap;

use fio_world::change_log::ChangeLog;

use crate::cells::Cells;
use crate::scene::LightRow;
use crate::sprites::PickupLight;

/// A light's id: which of the lists below it is of, then its place there (a
/// thing or brush slot, or an index). Pick-ups add their light up in this order.
pub type LightId = u64;

const THINGS: u64 = 0;
const ROCKETS: u64 = 1 << 32;
const AUX: u64 = 2 << 32;

#[derive(Clone, Debug, Default)]
pub struct PickupLights {
    lights: BTreeMap<LightId, PickupLight>,
    cells: Cells<LightId>,
    /// The Effects', projectiles' and brushes' as last taken, in order.
    effects: Vec<u32>,
    rockets: Vec<u32>,
    aux: Vec<u32>,
    /// The places the lights that changed reached and reach now.
    changes: ChangeLog<[u64; 4]>,
}

impl PickupLights {
    /// Moves with every light that changes.
    pub fn version(&self) -> u64 {
        self.changes.version()
    }

    /// The balls (centre, radius) the lights that changed since `version`
    /// reached and reach. None: anything may have.
    pub fn since(&self, version: u64) -> Option<impl Iterator<Item = ([f64; 3], f64)> + '_> {
        let ball = |b: &[u64; 4]| {
            let [x, y, z, r] = b.map(f64::from_bits);
            ([x, y, z], r)
        };
        Some(self.changes.since(version)?.iter().map(ball))
    }

    /// `id`'s light is `now` (None: there is none).
    pub fn set(&mut self, id: LightId, now: Option<PickupLight>) {
        let was = match now {
            Some(l) => self.lights.insert(id, l),
            None => self.lights.remove(&id),
        };
        if was == now {
            return;
        }
        let place = |l: PickupLight| (l.pos, l.radius);
        if was.map(place) != now.map(place) {
            if let Some(l) = was {
                self.cells.remove(l.pos, l.radius, id);
            }
            if let Some(l) = now {
                self.cells.insert(l.pos, l.radius, id);
            }
        }
        // (One that only flickers reaches what it did: noted once.)
        for l in was.into_iter().chain(now) {
            let [x, y, z] = l.pos;
            self.changes.note([x, y, z, l.radius].map(f64::to_bits));
        }
    }

    /// A thing's own light. (A slot has one: where it has none and an Effect
    /// does, it is the Effect's that is there.)
    pub fn set_thing(&mut self, slot: u32, now: Option<PickupLight>) {
        if now.is_some() || self.effects.binary_search(&slot).is_err() {
            self.set(THINGS | u64::from(slot), now);
        }
    }

    /// The Effects' lights are `now`, in slot order. Where one went, a light
    /// may have come: `own` is the slot's own, if it has any.
    pub fn set_effects(
        &mut self,
        now: &[(u32, LightRow)],
        own: impl Fn(u32) -> Option<PickupLight>,
    ) {
        let was = std::mem::take(&mut self.effects);
        let gone: Vec<u32> = (was.iter().copied())
            .filter(|id| now.binary_search_by_key(id, |l| l.0).is_err())
            .collect();
        self.effects = self.set_list(THINGS, Vec::new(), now.iter().map(|l| (l.0, &l.1)));
        for id in gone {
            self.set(THINGS | u64::from(id), own(id));
        }
    }

    /// The armed projectiles' lights.
    pub fn set_rockets(&mut self, now: &[LightRow]) {
        let was = std::mem::take(&mut self.rockets);
        self.rockets = self.set_list(ROCKETS, was, (0..).zip(now));
    }

    /// The emissive brushes' and screens' lights, and what each is of, rising
    /// (one that goes is no news of those after it).
    pub fn set_aux(&mut self, ids: &[u32], now: &[LightRow]) {
        let was = std::mem::take(&mut self.aux);
        self.aux = self.set_list(AUX, was, ids.iter().copied().zip(now));
    }

    /// One of those, which was there before.
    pub fn set_aux_row(&mut self, id: u32, now: &LightRow) {
        let light = PickupLight::of_row(now, false);
        self.set(AUX | u64::from(id), Some(light));
    }

    fn set_list<'a>(
        &mut self,
        list: LightId,
        was: Vec<u32>,
        now: impl Iterator<Item = (u32, &'a LightRow)>,
    ) -> Vec<u32> {
        let mut ids = Vec::with_capacity(was.len());
        for (id, row) in now {
            ids.push(id);
            self.set(list | u64::from(id), Some(PickupLight::of_row(row, false)));
        }
        for id in was {
            if ids.binary_search(&id).is_err() {
                self.set(list | u64::from(id), None);
            }
        }
        self.changes.trim(0);
        ids
    }

    /// Drop every light.
    pub fn clear(&mut self) {
        self.lights.clear();
        self.cells.clear();
        self.effects.clear();
        self.rockets.clear();
        self.aux.clear();
        self.changes.all();
    }

    /// The lights that may reach `at`, in order, onto `out`.
    pub fn reaching(&self, at: [f64; 3], ids: &mut Vec<LightId>, out: &mut Vec<PickupLight>) {
        ids.clear();
        out.clear();
        self.cells.near(at, 0.0, |keys| ids.extend_from_slice(keys));
        ids.sort_unstable();
        out.extend(ids.iter().map(|id| self.lights[id]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(x: f64, radius: f64, bright: f64) -> PickupLight {
        PickupLight {
            pos: [x, 0.0, 0.0],
            rgb: [bright; 3],
            radius,
            shadows: false,
        }
    }

    #[test]
    fn a_light_that_changes_says_where_and_the_rest_are_not_looked_at() {
        let mut l = PickupLights::default();
        for i in 0..100 {
            l.set_thing(i, Some(light(f64::from(i) * 1000.0, 300.0, 1.0)));
        }
        let v = l.version();
        l.set_thing(7, Some(light(7000.0, 300.0, 1.0)));
        assert_eq!(l.version(), v, "as it was");
        // A flicker: one ball. A move: where it was and is.
        l.set_thing(7, Some(light(7000.0, 300.0, 2.0)));
        let balls: Vec<_> = l.since(v).unwrap().collect();
        assert_eq!(balls, [([7000.0, 0.0, 0.0], 300.0)]);
        let v = l.version();
        l.set_thing(7, Some(light(7500.0, 300.0, 2.0)));
        assert_eq!(l.since(v).unwrap().count(), 2);
        let (mut ids, mut near) = (Vec::new(), Vec::new());
        l.reaching([7400.0, 0.0, 0.0], &mut ids, &mut near);
        assert!(ids.contains(&7) && ids.len() < 6, "{ids:?}");
        // The lists that go by their place get shorter.
        let mut row = [0.0; 16];
        row[7] = 100.0;
        let lit = |l: &PickupLights, id: u64| l.lights.contains_key(&id);
        // A fire goes and a lamp has its slot, the fire's list a frame late;
        // and the other way about.
        l.set_effects(&[(200, row)], |_| None);
        let lamp = light(0.0, 300.0, 1.0);
        l.set_thing(200, Some(lamp));
        l.set_effects(&[], |slot| (slot == 200).then_some(lamp));
        assert!(lit(&l, 200), "the lamp's own");
        l.set_effects(&[(200, row)], |_| None);
        l.set_thing(200, None);
        assert!(lit(&l, 200), "the fire's");
        l.set_effects(&[], |_| None);
        assert!(!lit(&l, 200), "neither");
        l.set_aux(&[4, 7, 9], &[row; 3]);
        l.set_rockets(&[row]);
        let v = l.version();
        l.set_aux(&[7], &[row]);
        assert_eq!(l.since(v).unwrap().count(), 1, "two went from one place");
        // (The next cell's lamp may reach, for all the cells know.)
        let mut here = |l: &PickupLights| {
            l.reaching([0.0; 3], &mut ids, &mut near);
            assert_eq!(ids.len(), near.len());
            ids.retain(|id| *id != 1);
            ids.clone()
        };
        assert_eq!(here(&l), [0, ROCKETS, AUX | 7]);
        l.set_effects(&[(500, row), (600, row)], |_| None);
        l.set_effects(&[(600, row)], |_| None);
        assert_eq!(here(&l), [0, 600, ROCKETS, AUX | 7]);
    }
}
