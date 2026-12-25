//! The entities' lights as the renderer packs them: the lit ones alone, in
//! thing slot order (`EntityTable.light_slots`), so that whoever goes over
//! the lights goes over nothing else. Written by the scene's sync, a light at
//! a time.

use fio_world::change_log::ChangeLog;

use crate::lightgrid::{reach_of, Reach};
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
    /// Which of them the shader gets, when it cannot take them all
    /// ([`LightTable::choose`]); by place, in order.
    chosen: Option<Vec<u32>>,
    /// What `chosen` was worked out for: where the eyes were and which way
    /// they looked, how many fit and the table's version.
    chosen_for: Option<(Vec<[i32; 3]>, Option<i32>, usize, u64)>,
    /// Where the eyes are to what is seen through portals: they count too.
    pub through: Vec<[f64; 3]>,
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
        // Places moved: chosen again before the next frame is packed.
        if let Some(chosen) = &mut self.chosen {
            let n = self.lights.len() as u32;
            chosen.retain(|&i| i < n);
        }
        true
    }

    /// The choice stands till the player is this much further, in world
    /// units, ...
    const STEP: f64 = 128.0;
    /// ... or has turned by one of so many parts of a full turn.
    const TURNS: f64 = 24.0;

    /// Which lights the shader gets when it takes only `room`: the nearest
    /// to `eyes`, by the way to where they shine. One above or below counts
    /// four times as far, as a floor lies between, more often than not, and
    /// so does one out of sight, when all that is seen is seen along `look`:
    /// so a long corridor is lit to its end. What lights much counts as
    /// nearer than what lights little: the daylight high on a tall front goes
    /// before a lamp behind three walls. Whether the choice is another than
    /// before.
    ///
    /// Two compares while the lights fit; else the lit lights near the
    /// player are gone over when the player has come `STEP` further, turned
    /// or a light changed, as nearness is of the player and cannot be kept.
    pub fn choose(&mut self, eyes: [[f64; 3]; 2], look: Option<[f64; 3]>, room: usize) -> bool {
        if self.lights.len() <= room {
            self.chosen_for = None;
            return self.chosen.take().is_some();
        }
        let cell = |e: &[f64; 3]| e.map(|v| (v / Self::STEP).floor() as i32);
        let cells: Vec<_> = eyes.iter().chain(&self.through).map(cell).collect();
        // Level, in steps; who looks steeply up or down sees all round.
        let turn = look.filter(|l| l[1].abs() < 0.7).map(|l| {
            let turn = l[2].atan2(l[0]) / std::f64::consts::TAU * Self::TURNS;
            turn.round() as i32
        });
        let level = turn.map(|t| (f64::from(t) / Self::TURNS * std::f64::consts::TAU).sin_cos());
        let now = (cells, turn, room, self.changes.version());
        if self.chosen_for.as_ref() == Some(&now) {
            return false;
        }
        self.chosen_for = Some(now);
        fio_prof::tally::rows(self.lights.len());
        let mut by: Vec<(f64, u32)> = (self.lights.iter().zip(0..))
            .map(|(l, i)| (away(&l.row, &eyes, &self.through, level), i))
            .collect();
        if room > 0 {
            by.select_nth_unstable_by(room - 1, |a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        }
        let mut best: Vec<u32> = by[..room].iter().map(|b| b.1).collect();
        best.sort_unstable();
        let news = self.chosen.as_ref() != Some(&best);
        self.chosen = Some(best);
        news
    }

    /// The lights the shader gets, in slot order.
    pub fn packed(&self) -> impl Iterator<Item = &Light> {
        let all = self.chosen.is_none().then_some(&self.lights);
        let some = self.chosen.iter().flatten();
        (all.into_iter().flatten()).chain(some.map(|&i| &self.lights[i as usize]))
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

    /// The lights the shader gets and the Effects' (`effects`: slot and row,
    /// in slot order) in one slot order.
    pub fn with<'a>(&'a self, effects: &'a [(u32, LightRow)]) -> impl Iterator<Item = Light> + 'a {
        let mut own = self.packed().copied().peekable();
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

/// How far it is (squared) from the nearer of `eyes` to where a light shines:
/// upwards and downwards four times as far, and all of it when that is out of
/// the sight of who looks along `level` (the sine and cosine, z and x).
/// `through`: the eyes as they are to what portals show, which look any way.
fn away(
    row: &LightRow,
    eyes: &[[f64; 3]; 2],
    through: &[[f64; 3]],
    level: Option<(f64, f64)>,
) -> f64 {
    let (lo, hi) = match reach_of(row) {
        Reach::Box(lo, hi) | Reach::Turned(lo, hi, _) | Reach::Cone(lo, hi, _) => {
            (lo.map(f64::from), hi.map(f64::from))
        }
        Reach::Everywhere => return 0.0,
        Reach::Nowhere => return f64::INFINITY,
    };
    let of = |eye: &[f64; 3], level: Option<(f64, f64)>| {
        let gap = |k: usize| (lo[k] - eye[k]).max(eye[k] - hi[k]).max(0.0);
        let d = gap(0).powi(2) + (4.0 * gap(1)).powi(2) + gap(2).powi(2);
        // The circle round its floor plan against 65 degrees each way: more
        // than a wide view and half a step of turning.
        let seen = level.is_none_or(|(z, x)| {
            let v = [0, 2].map(|k| (lo[k] + hi[k]) * 0.5 - eye[k]);
            let r = (hi[0] - lo[0]).hypot(hi[2] - lo[2]) * 0.5;
            v[0] * x + v[1] * z + r >= 0.42 * v[0].hypot(v[1])
        });
        // (Squares: the way, against the root of how far across it shines.)
        let across = (0..3).map(|k| (hi[k] - lo[k]).powi(2)).sum::<f64>().sqrt();
        d * if seen { 1.0 } else { 16.0 } / across.max(1.0)
    };
    let own = of(&eyes[0], level).min(of(&eyes[1], level));
    through.iter().fold(own, |d, eye| d.min(of(eye, None)))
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
    /// A lamp at `x`, `y` that shines 100 far.
    fn lamp(x: f32, y: f32) -> LightRow {
        let mut row = [0.0; 16];
        (row[0], row[1], row[7]) = (x, y, 100.0);
        row
    }

    #[test]
    fn the_nearest_lights_are_packed_when_not_all_fit() {
        let mut t = LightTable::default();
        for i in 0..200u32 {
            t.set(i, Some((lamp(i as f32 * 50.0, 0.0), None, true)));
        }
        let slots = |t: &LightTable| t.packed().map(|l| l.slot).collect::<Vec<_>>();
        let all: Vec<u32> = (0..200).collect();
        // They fit: nothing is chosen.
        assert!(!t.choose([[9000.0, 0.0, 0.0]; 2], None, 200));
        assert_eq!(slots(&t), all);
        // They do not: those round the player, wherever they stand in the
        // list, and in its order.
        assert!(t.choose([[9900.0, 0.0, 0.0]; 2], None, 20));
        assert_eq!(slots(&t), (180..200).collect::<Vec<_>>());
        assert_eq!(t.with(&[(3, lamp(0.0, 0.0))]).count(), 21);
        assert_eq!(t.iter().count(), 200, "none is forgotten");
        // A step within the same place, then one out of it.
        assert!(!t.choose([[9901.0, 0.0, 0.0]; 2], None, 20));
        assert!(t.choose([[0.0; 3]; 2], None, 20));
        assert_eq!(slots(&t), (0..20).collect::<Vec<_>>());
        // The second player's count too.
        assert!(t.choose([[0.0; 3], [9900.0, 0.0, 0.0]], None, 20));
        assert!(slots(&t).contains(&0) && slots(&t).contains(&199));
        // A light goes: chosen again, among those there are.
        t.set(199, None);
        assert!(slots(&t).iter().all(|&s| s < 199));
        assert!(t.choose([[0.0; 3], [9900.0, 0.0, 0.0]], None, 20));
        assert_eq!(slots(&t).len(), 20);
        // All fit again.
        assert!(t.choose([[0.0; 3]; 2], None, 200));
        assert_eq!(slots(&t).len(), 199);
    }

    #[test]
    fn the_lights_a_portal_shows_are_among_the_nearest() {
        let mut t = LightTable::default();
        for i in 0..200u32 {
            t.set(i, Some((lamp(i as f32 * 50.0, 0.0), None, true)));
        }
        let slots = |t: &LightTable| t.packed().map(|l| l.slot).collect::<Vec<_>>();
        t.through.push([9900.0, 0.0, 0.0]);
        assert!(t.choose([[0.0; 3]; 2], None, 20));
        assert!(slots(&t).contains(&0) && slots(&t).contains(&199));
        // The portal is out of sight: the player's own alone.
        t.through.clear();
        assert!(t.choose([[0.0; 3]; 2], None, 20));
        assert_eq!(slots(&t), (0..20).collect::<Vec<_>>());
    }

    #[test]
    fn a_light_on_another_floor_gives_way() {
        let mut t = LightTable::default();
        t.set(0, Some((lamp(0.0, -300.0), None, true)));
        t.set(1, Some((lamp(600.0, 0.0), None, true)));
        assert!(t.choose([[0.0; 3]; 2], None, 1));
        assert_eq!(t.packed().map(|l| l.slot).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn what_lights_a_tall_front_goes_before_small_lamps_as_far() {
        let mut t = LightTable::default();
        let mut front = lamp(300.0, 1100.0);
        front[7] = 700.0;
        t.set(0, Some((front, None, true)));
        for i in 1..40u32 {
            t.set(i, Some((lamp(1500.0 + i as f32, 0.0), None, true)));
        }
        // One close by still goes before it.
        t.set(40, Some((lamp(150.0, 0.0), None, true)));
        assert!(t.choose([[0.0; 3]; 2], None, 2));
        assert_eq!(t.packed().map(|l| l.slot).collect::<Vec<_>>(), [0, 40]);
    }

    #[test]
    fn what_the_player_looks_along_is_lit_to_its_end() {
        let mut t = LightTable::default();
        for i in 0..40u32 {
            t.set(i, Some((lamp(i as f32 * 100.0, 0.0), None, true)));
        }
        let slots = |t: &LightTable| t.packed().map(|l| l.slot).collect::<Vec<_>>();
        // Those behind count four times as far: 400 back is as 1,600 ahead.
        let eyes = [[2000.0, 0.0, 0.0]; 2];
        assert!(t.choose(eyes, Some([1.0, 0.0, 0.0]), 20));
        assert_eq!(slots(&t), (16..36).collect::<Vec<_>>());
        // A little to the side, then turned round.
        assert!(!t.choose(eyes, Some([1.0, 0.0, 0.05]), 20));
        assert!(t.choose(eyes, Some([-1.0, 0.0, 0.0]), 20));
        assert_eq!(slots(&t), (5..25).collect::<Vec<_>>());
    }
}
