//! Storms over a sea: pictures laid on it (decals) that turn, drift with
//! whatever carries them, fade before the land and form again where there is
//! open sea. A decal is one when it has the property `sea`: a `1` for each
//! part of a turn round the map's middle where it is over open sea, a `0`
//! where land is near, told from the thing with `sea_mark` (the way it lies
//! in when the map starts, in degrees), which goes round with the sea.

use fio_game_sdk::{Fio, Object};

/// How many there are at most at a time.
const ALIVE: usize = 3;
/// Ticks between two looks: ten a second.
const EVERY: u32 = 6;
const LOOK: f32 = 0.1;
/// Seconds to form, and to fade away.
const FADE: f32 = 7.0;
/// Seconds one lasts, at least, and how much longer at most.
const LASTS: (f32, f32) = (28.0, 30.0);
/// Seconds to the next one, likewise.
const NEXT: (f32, f32) = (3.0, 9.0);
/// Degrees it turns in a second.
const TURNS: f32 = 7.0;
/// Of a turn: so far ahead there has to be sea to form.
const AHEAD: f32 = 7.0;

struct Storm {
    who: Object,
    sea: Vec<bool>,
    seen: f32,
    roll: f32,
    /// The seconds it has left before it fades.
    left: f32,
}

#[derive(Default)]
pub struct Storms {
    all: Vec<Storm>,
    mark: Option<(Object, f32)>,
    wait: f32,
    dice: u32,
}

fn degrees(at: [f64; 3]) -> f32 {
    at[2].atan2(at[0]).to_degrees() as f32
}

/// Whether there is open sea `at` so many degrees round.
fn open(sea: &[bool], at: f32) -> bool {
    let part = at.rem_euclid(360.0) / 360.0 * sea.len() as f32;
    sea.get(part as usize % sea.len().max(1)).is_some_and(|s| *s)
}

impl Storms {
    pub fn new(fio: &Fio) -> Storms {
        let number = |o: Object, key: &str| fio.property(o, key)?.trim().parse::<f32>().ok();
        let of = |who: Object| {
            let sea = fio.property(who, "sea").filter(|s| !s.is_empty())?;
            fio.set_property(who, "opacity", "0");
            let sea = sea.bytes().map(|b| b == b'1').collect();
            let roll = number(who, "roll").unwrap_or(0.0);
            Some(Storm { who, sea, seen: 0.0, roll, left: 0.0 })
        };
        let all: Vec<Storm> = fio.find("decal").into_iter().filter_map(of).collect();
        let mark = (!all.is_empty())
            .then(|| fio.find("light").into_iter().find_map(|l| Some((l, number(l, "sea_mark")?))));
        Storms { all, mark: mark.flatten(), wait: 0.0, dice: 77 }
    }

    /// (Of its own, so that the match's dice fall as they would without.)
    fn draw(&mut self, (least, more): (f32, f32)) -> f32 {
        self.dice = self.dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        least + more * (self.dice >> 8) as f32 / (1u32 << 24) as f32
    }

    pub fn tick(&mut self, fio: &Fio, ticks: u32) {
        let Some((mark, lay)) = self.mark.filter(|_| ticks % EVERY == 0) else {
            return;
        };
        let Some(turned) = fio.position(mark).map(|at| degrees(at) - lay) else {
            return;
        };
        let over: Vec<f32> = (self.all.iter())
            .map(|s| fio.position(s.who).map_or(0.0, |at| degrees(at) - turned))
            .collect();
        for i in self.step(&over) {
            let s = &self.all[i];
            // (It fades in gently at both ends.)
            let seen = s.seen * s.seen * (3.0 - 2.0 * s.seen);
            fio.set_property(s.who, "roll", &format!("{:.2}", s.roll));
            fio.set_property(s.who, "opacity", &format!("{seen:.3}"));
        }
    }

    /// Go on by one look, each storm so many degrees round the sea: those to
    /// be drawn anew.
    fn step(&mut self, over: &[f32]) -> Vec<usize> {
        let mut changed = Vec::new();
        for (i, s) in self.all.iter_mut().enumerate() {
            if s.left <= 0.0 && s.seen <= 0.0 {
                continue;
            }
            // Land comes near, on either side: its time is over.
            let sea = [-AHEAD, 0.0, AHEAD].iter().all(|d| open(&s.sea, over[i] + d / 2.0));
            s.left = if sea { s.left - LOOK } else { 0.0 };
            let way = if s.left > 0.0 { LOOK } else { -LOOK };
            s.seen = (s.seen + way / FADE).clamp(0.0, 1.0);
            // (Against the clock, as north of an equator.)
            s.roll = (s.roll - TURNS * LOOK).rem_euclid(360.0);
            changed.push(i);
        }
        self.wait -= LOOK;
        if changed.len() < ALIVE && self.wait <= 0.0 {
            let free: Vec<usize> = (0..self.all.len())
                .filter(|&i| {
                    let s = &self.all[i];
                    let sea = [-AHEAD, 0.0, AHEAD].iter().all(|d| open(&s.sea, over[i] + d));
                    s.left <= 0.0 && s.seen <= 0.0 && sea
                })
                .collect();
            if !free.is_empty() {
                let which = self.draw((0.0, free.len() as f32)) as usize;
                self.all[free[which.min(free.len() - 1)]].left = self.draw(LASTS);
            }
            self.wait = self.draw(NEXT);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// They are over the sea alone, a few at a time, none for ever, and come
    /// back elsewhere.
    #[test]
    fn storms_come_and_go_over_the_sea_only() {
        // Land from 90 to 200 degrees; six places, which drift.
        let sea: Vec<bool> = (0..120).map(|k| !(30..67).contains(&k)).collect();
        let all = (0..6).map(|k| Storm {
            who: Object::default(),
            sea: sea.clone(),
            seen: 0.0,
            roll: k as f32,
            left: 0.0,
        });
        let mut s = Storms { all: all.collect(), wait: 0.0, dice: 77, mark: None };
        let mut been = [0u32; 6];
        let mut since = [0u32; 6];
        for look in 0..36_000u32 {
            let over: Vec<f32> = (0..6).map(|k| k as f32 * 60.0 + look as f32 * 0.01).collect();
            s.step(&over);
            assert!(s.all.iter().filter(|s| s.seen > 0.0).count() <= ALIVE);
            for (i, s) in s.all.iter().enumerate() {
                assert!(s.seen < 0.02 || open(&s.sea, over[i]), "{i} over land: {}", over[i]);
                since[i] = if s.seen > 0.0 { since[i] + 1 } else { 0 };
                been[i] += u32::from(since[i] == 1);
                assert!(since[i] < 750, "for ever");
            }
        }
        assert!(been.iter().all(|n| *n > 5), "{been:?}");
    }
}
