//! The entities' lights as the renderer packs them: the lit ones alone, in
//! thing slot order (`EntityTable.light_slots`), so that whoever goes over
//! the lights goes over nothing else. Written by the scene's sync, a light at
//! a time.

use fio_world::change_log::ChangeLog;

use crate::scene::LightRow;

/// One lit light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Its thing slot.
    pub slot: u32,
    pub row: LightRow,
    /// Its shadow (`shadow_maps::light_shadow`), if it casts any.
    pub shadow: Option<[f32; 3]>,
    /// It is a Light's or a LightVolume's, not another thing's that shines
    /// (an emissive decal, an Effect).
    pub lamp: bool,
}

#[derive(Clone, Debug, Default)]
pub struct LightTable {
    lights: Vec<Light>,
    /// The slots whose light changed.
    pub changes: ChangeLog<u32>,
}

impl LightTable {
    /// The light of `slot` is `now` (None: it is none, or not lit). Whether
    /// that is news.
    pub fn set(&mut self, slot: u32, now: Option<(LightRow, Option<[f32; 3]>, bool)>) -> bool {
        let at = self.lights.binary_search_by_key(&slot, |l| l.slot);
        let now = now.map(|(row, shadow, lamp)| Light {
            slot,
            row,
            shadow,
            lamp,
        });
        match (at, now) {
            (Ok(i), Some(l)) if self.lights[i] == l => return false,
            (Ok(i), Some(l)) => self.lights[i] = l,
            (Ok(i), None) => {
                self.lights.remove(i);
            }
            (Err(i), Some(l)) => self.lights.insert(i, l),
            (Err(_), None) => return false,
        }
        self.changes.note(slot);
        true
    }

    /// The light of `slot`, if it is lit.
    pub fn get(&self, slot: u32) -> Option<&Light> {
        let at = self.lights.binary_search_by_key(&slot, |l| l.slot);
        at.ok().map(|i| &self.lights[i])
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Light> {
        self.lights.iter()
    }

    pub fn len(&self) -> usize {
        self.lights.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lights.is_empty()
    }

    /// The lights and the Effects' (`effects`: slot and row, in slot order)
    /// in one slot order.
    pub fn with<'a>(&'a self, effects: &'a [(u32, LightRow)]) -> impl Iterator<Item = Light> + 'a {
        let mut own = self.lights.iter().copied().peekable();
        let mut fx = effects.iter().peekable();
        std::iter::from_fn(move || {
            let next = own.peek().map(|l| l.slot);
            if let Some((slot, row)) = fx.next_if(|f| next.is_none_or(|s| f.0 < s)) {
                return Some(Light {
                    slot: *slot,
                    row: *row,
                    shadow: None,
                    lamp: false,
                });
            }
            own.next()
        })
    }
}

/// When a debug build compares a table kept by its changes with one made
/// afresh: every so many times, as that looks at everything.
#[cfg(debug_assertions)]
#[derive(Clone, Debug, Default)]
pub struct Checks(u32);

#[cfg(debug_assertions)]
impl Checks {
    pub fn due(&mut self) -> bool {
        self.0 = self.0.wrapping_add(1);
        self.0 % 32 == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lit_lights_stand_in_slot_order() {
        let row = |v: f32| [v; 16];
        let mut t = LightTable::default();
        assert!(t.set(9, Some((row(9.0), None, true))));
        assert!(t.set(2, Some((row(2.0), Some([0.0; 3]), true))));
        assert!(!t.set(2, Some((row(2.0), Some([0.0; 3]), true))));
        assert!(!t.set(5, None));
        assert!(t.set(5, Some((row(5.0), None, true))));
        let slots = |t: &LightTable| t.iter().map(|l| l.slot).collect::<Vec<_>>();
        assert_eq!(slots(&t), [2, 5, 9]);
        let fx = [(1, row(1.0)), (6, row(6.0)), (12, row(12.0))];
        let all: Vec<_> = t.with(&fx).map(|l| (l.slot, l.row[0])).collect();
        assert_eq!(
            all,
            [(1, 1.0), (2, 2.0), (5, 5.0), (6, 6.0), (9, 9.0), (12, 12.0)]
        );
        assert!(t.set(5, None));
        assert_eq!(slots(&t), [2, 9]);
    }
}
