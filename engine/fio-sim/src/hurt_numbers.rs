//! What a hit took, over the head of whoever it hit (`damage_numbers`, off
//! unless a game asks for it): the newest on top, the ones before it moved
//! down, three at most, each for two seconds.


use fio_world::{Handle, World};
use std::collections::HashMap;

/// How long one is seen, in seconds, and so much of it going.
const LASTS: f64 = 2.0;
const FADES: f64 = 0.6;
/// How long the ones before it take to move down a line.
const SLIDES: f64 = 0.12;
/// How strong the lines are, from the top.
const LINES: [f64; 3] = [1.0, 0.6, 0.35];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Whose {
    Monster(Handle),
    Player(usize),
}

#[derive(Clone, Copy, Debug)]
struct Line {
    took: i64,
    age: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub took: i64,
    /// So many lines below the top one.
    pub down: f64,
    pub alpha: f64,
}

#[derive(Debug, Default)]
pub struct HurtNumbers {
    pub on: bool,
    had: HashMap<Whose, i64>,
    lines: Vec<(Whose, Vec<Line>)>,
}

impl HurtNumbers {
    /// After a step of `dt`: whoever has less health than before was hit.
    /// (All that one step did to them is one number: a shotgun's pellets.)
    pub(crate) fn tick(&mut self, world: &World, monsters: &[Handle], players: impl Iterator<Item = f64>, dt: f64) {
        if !self.on {
            return;
        }
        for (_, lines) in &mut self.lines {
            lines.iter_mut().for_each(|l| l.age += dt);
            lines.retain(|l| l.age < LASTS);
        }
        let health = |h: &Handle| {
            let row = world.things.row(*h)?;
            let left = world.things.props[row].get("health").map_or(Some(100), |v| v.as_i64());
            Some((Whose::Monster(*h), left?))
        };
        let monsters = monsters.iter().filter_map(health);
        let players = players.enumerate();
        let players = players.map(|(n, health)| (Whose::Player(n), health.ceil() as i64));
        for (who, left) in monsters.chain(players) {
            let had = self.had.insert(who, left).unwrap_or(left);
            if left < had {
                self.add(who, had - left);
            }
        }
        self.lines.retain(|(_, l)| !l.is_empty());
    }

    /// `n` of `who`'s health went by itself: that is no hit.
    pub(crate) fn no_hit(&mut self, who: Whose, n: i64) {
        if let Some(had) = self.had.get_mut(&who) {
            *had -= n;
        }
    }

    fn add(&mut self, who: Whose, took: i64) {
        let at = self.lines.iter().position(|l| l.0 == who);
        let at = at.unwrap_or_else(|| {
            self.lines.push((who, Vec::new()));
            self.lines.len() - 1
        });
        let lines = &mut self.lines[at].1;
        lines.insert(0, Line { took, age: 0.0 });
        lines.truncate(LINES.len());
    }

    /// Whose numbers are to be seen now.
    pub fn shown(&self) -> impl Iterator<Item = (Whose, Vec<Shown>)> + '_ {
        self.lines.iter().map(|(who, lines)| {
            // They are still on their way down while the newest is new.
            let slid = lines.first().map_or(1.0, |l| (l.age / SLIDES).min(1.0));
            let line = |(n, l): (usize, &Line)| {
                let down = if n == 0 { 0.0 } else { n as f64 - 1.0 + slid };
                let strong = LINES[n.saturating_sub(1)] + (LINES[n] - LINES[n.saturating_sub(1)]) * slid;
                Shown {
                    took: l.took,
                    down,
                    alpha: strong * ((LASTS - l.age) / FADES).clamp(0.0, 1.0),
                }
            };
            (*who, lines.iter().enumerate().map(line).collect())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_is_on_top_three_at_most_and_gone_in_two_seconds() {
        let mut h = HurtNumbers::default();
        let who = Whose::Player(0);
        for took in [5, 14, 30, 7] {
            h.add(who, took);
            h.lines[0].1.iter_mut().for_each(|l| l.age += 0.3);
        }
        let seen: Vec<_> = h.shown().collect();
        let took: Vec<_> = seen[0].1.iter().map(|s| (s.took, s.down)).collect();
        assert_eq!(took, [(7, 0.0), (30, 1.0), (14, 2.0)]);
        assert!(seen[0].1.windows(2).all(|w| w[0].alpha > w[1].alpha));
        h.on = true;
        let world = World::default();
        for _ in 0..240 {
            h.tick(&world, &[], std::iter::empty(), 1.0 / 120.0);
        }
        assert_eq!(h.shown().count(), 0);
    }
}
