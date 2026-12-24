//! A Light whose colour an input changes (`SetColor`) shines from the colour
//! it had into the new one over [`FADE`] ticks (owner, 2026-12-24).
//!
//! Only what is drawn: the Light's `colour` is the new one at once, so maps,
//! saves and recordings know of no fade. A row for each light on its way and
//! none for the others.

use fio_world::Handle;

/// 0.3 seconds.
pub const FADE: u32 = 18;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    thing: Handle,
    /// The colour it had, 0 to 1.
    from: [f32; 3],
    /// Ticks ended since.
    age: u32,
}

#[derive(Debug, Default)]
pub struct ColourFades {
    rows: Vec<Row>,
}

fn mix(from: [f32; 3], to: [f32; 3], part: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * part)
}

impl ColourFades {
    /// `thing`, whose colour was `had`, has another from now on. One still
    /// on its way goes on from where it has come.
    pub fn begin(&mut self, thing: Handle, had: [f32; 3]) {
        match self.rows.iter_mut().find(|r| r.thing == thing) {
            Some(r) => {
                r.from = mix(r.from, had, r.age as f32 / FADE as f32);
                r.age = 0;
            }
            None => self.rows.push(Row {
                thing,
                from: had,
                age: 0,
            }),
        }
    }

    /// A tick has ended.
    pub fn step(&mut self) {
        self.rows.retain_mut(|r| {
            r.age += 1;
            r.age < FADE
        });
    }

    /// The lights on their way, `part` of a tick after the last: the colour
    /// each had, and how far it is from there to its own.
    pub fn drawn(&self, part: f32) -> impl Iterator<Item = (Handle, [f32; 3], f32)> + '_ {
        self.rows
            .iter()
            .map(move |r| (r.thing, r.from, (r.age as f32 + part) / FADE as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_there_after_eighteen_ticks_and_the_row_gone() {
        let light = Handle { slot: 3, gen: 1 };
        let mut f = ColourFades::default();
        f.begin(light, [1.0, 0.0, 0.0]);
        assert_eq!(f.drawn(0.0).next(), Some((light, [1.0, 0.0, 0.0], 0.0)));
        (0..9).for_each(|_| f.step());
        assert_eq!(f.drawn(0.0).next().unwrap().2, 0.5);
        // On to a third colour from half way between red and blue.
        f.begin(light, [0.0, 0.0, 1.0]);
        let half = [0.5, 0.0, 0.5];
        assert_eq!(f.drawn(0.0).collect::<Vec<_>>(), [(light, half, 0.0)]);
        (0..FADE - 1).for_each(|_| f.step());
        assert_eq!(f.drawn(0.5).next().unwrap().2, 17.5 / 18.0);
        f.step();
        assert_eq!(f.drawn(0.0).count(), 0);
    }
}
