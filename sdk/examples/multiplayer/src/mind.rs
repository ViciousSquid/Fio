//! What one bot has in mind. It knows no more than it could: where it last
//! saw or heard somebody, which pickups it has come across and when it thinks
//! they are back, where it has been. And how good it is: as with a player,
//! that comes with playing, quickly at first and then ever more slowly, and
//! an arena it does not know holds it back.

use crate::lessons::{self, count, Items};
use crate::settings::Skill;

pub type P3 = [f64; 3];

/// Ticks for which somebody seen a moment ago is not lost from view.
pub const KEEPS: u32 = 60;
/// After so many it no longer matters where somebody was.
const FADES: u32 = 600;
/// How often it has to have come across a pickup to know its time.
const BY_HEART: u32 = 3;
/// Minutes that are half of all there is to learn, of the game and of an
/// arena; each visit counts for some.
const GAME: f32 = 60.0;
const ARENA: f32 = 15.0;
const VISIT: f32 = 2.0;

/// Somebody was there then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Last {
    pub at: P3,
    pub tick: u32,
}

/// A stretch of a flyer's fight, by one of [`lessons::WAYS`]: what it did to
/// others in it, and they to it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bout {
    pub way: usize,
    /// Against one that flies.
    pub flyer: bool,
    pub since: u32,
    pub dealt: f32,
    pub taken: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mind {
    /// Its part of the book, which it has in its inventory too.
    pub knows: Items,
    /// Of each fighter: where it last saw or heard them.
    pub last: Vec<Option<Last>>,
    /// Of each supply: the tick at which it thinks it is there again, and
    /// the one at which it last saw it.
    pub back: Vec<u32>,
    pub met: Vec<Option<u32>>,
    /// Of each spot: when it was there.
    pub been: Vec<u32>,
    /// The spot it looks round at next, and since when it is off to it.
    pub goes: Option<(usize, u32)>,
    /// Since when it has had an enemy in view.
    pub view: Option<u32>,
    /// Who it wants to pay back above all, and until when.
    pub revenge: Option<(usize, u32)>,
    /// The way a flyer with only its mouth fights now.
    pub bout: Option<Bout>,
    /// Its spit that is on its way: when that has missed, and from which of
    /// [`lessons::RANGES`] it came.
    pub balls: Vec<(u32, usize)>,
    /// What came of the rest since it last thought about it: hits, misses.
    pub spat: [[u32; 2]; 4],
    /// Its last blow was a bite.
    pub bit: bool,
    /// Its luck with the next shot, 0 to 1.
    pub luck: f32,
    /// How each busy place looks to it now, 0 to 1.
    pub chances: Vec<f32>,
}

/// 0 at first, 1 never: half of it after `half`.
fn learned(played: f32, half: f32) -> f32 {
    played / (played + half)
}

impl Mind {
    /// A match begins: of the last one it keeps what it knows.
    pub fn begin(&mut self, fighters: usize, supplies: usize, spots: usize) {
        *self = Mind {
            knows: std::mem::take(&mut self.knows),
            last: vec![None; fighters],
            back: vec![0; supplies],
            met: vec![None; supplies],
            been: vec![0; spots],
            chances: std::mem::take(&mut self.chances),
            ..Mind::default()
        };
    }

    /// How far it is on its way to being as good as it can be, 0 to 1.
    pub fn experience(&self) -> f32 {
        learned(count(&self.knows, lessons::EXPERIENCE, "") as f32, GAME)
    }

    /// How well it knows its way about `arena`, 0 to 1.
    pub fn familiar(&self, arena: &str) -> f32 {
        let of = |what| count(&self.knows, what, arena) as f32;
        learned(of(lessons::KNOWLEDGE) + VISIT * of(lessons::VISITED), ARENA)
    }

    /// The share of its shots that meet: up to what its skill allows.
    pub fn aim(&self, skill: Skill) -> f32 {
        skill.aim() * (0.6 + 0.4 * self.experience())
    }

    /// Ticks from seeing somebody to a shot that meets.
    pub fn reacts(&self, arena: &str) -> u32 {
        (54.0 - 39.0 * self.experience() + 12.0 * (1.0 - self.familiar(arena))) as u32
    }

    /// Times its speed: it hesitates where it does not know its way.
    pub fn pace(&self, arena: &str) -> f64 {
        0.85 + 0.15 * f64::from(self.familiar(arena))
    }

    /// How much it wanders off the navigation's routes, in percent. Everybody
    /// does, mostly: the routes are for who is lost or stuck. Who is new to
    /// an arena, or has only just found a way, does so all the time.
    pub fn strays(&self, arena: &str) -> u32 {
        (60.0 + 40.0 * (1.0 - self.familiar(arena))) as u32
    }

    /// Whether a shot it fires now meets.
    pub fn hits(&self, tick: u32, skill: Skill, arena: &str) -> bool {
        let since = self.view.map_or(0, |v| tick.saturating_sub(v));
        since >= self.reacts(arena) && self.luck < self.aim(skill)
    }

    /// It sees or hears `who`.
    pub fn notice(&mut self, who: usize, at: P3, tick: u32) {
        if self.last.len() <= who {
            self.last.resize(who + 1, None);
        }
        self.last[who] = Some(Last { at, tick });
    }

    /// Where `who` was, if it noticed no longer than `ago` ticks back.
    pub fn where_was(&self, who: usize, tick: u32, ago: u32) -> Option<Last> {
        let last = (*self.last.get(who)?)?;
        (tick.saturating_sub(last.tick) <= ago).then_some(last)
    }

    /// Whether it wants to pay `who` back, 0 to 1.
    pub fn grudge(&self, who: usize, name: &str) -> f32 {
        match self.revenge {
            Some((whom, _)) if whom == who => 1.0,
            _ => (count(&self.knows, lessons::AGGRO, name) as f32 / 6.0).min(0.8),
        }
    }

    /// Of `foes` (their places and names) the one it goes after while it sees
    /// nobody: one whose last place it knows, whom it has it in for, or whom
    /// it noticed last.
    pub fn quarry<'a>(
        &self,
        foes: impl Iterator<Item = (usize, &'a str)>,
        tick: u32,
    ) -> Option<(usize, Last)> {
        let known = foes.filter_map(|(who, name)| {
            let last = self.where_was(who, tick, FADES)?;
            let ago = tick.saturating_sub(last.tick) as f32 / FADES as f32;
            Some((self.grudge(who, name) + 0.5 * (1.0 - ago), who, last))
        });
        let best = known.max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        best.map(|(_, who, last)| (who, last))
    }

    /// It stands where it last knew somebody to be, and sees nobody there.
    pub fn forget_near(&mut self, at: P3, tick: u32, near: impl Fn(P3, P3) -> bool) {
        for last in &mut self.last {
            let gone = |l: &Last| l.tick + KEEPS < tick && near(l.at, at);
            if last.as_ref().is_some_and(gone) {
                *last = None;
            }
        }
    }

    /// It sees supply `which`, called `name`, there or gone; `wait`: ticks
    /// after which such a one is back. Whether it has come across it anew.
    pub fn sees_supply(
        &mut self,
        which: usize,
        name: &str,
        gone: bool,
        wait: u32,
        tick: u32,
    ) -> bool {
        let anew = self.met[which].is_none_or(|met| tick > met + 20 * KEEPS);
        self.met[which] = Some(tick);
        if !gone {
            self.back[which] = 0;
        } else if self.back[which] <= tick {
            // Who knows it by heart knows when it is worth coming back; the
            // others leave it at that for a good while.
            let known = count(&self.knows, lessons::KNOWS, name) >= BY_HEART;
            self.back[which] = tick + if known { wait } else { 2 * wait };
        }
        anew
    }

    /// The supplies it knows of and thinks are there.
    pub fn thinks_there(&self, which: usize, name: &str, tick: u32) -> bool {
        count(&self.knows, lessons::KNOWS, name) > 0 && self.back[which] <= tick
    }

    /// Where it looks round next, when it has nothing to go by: some spot it
    /// was not at lately. `near` says whether it is there now.
    pub fn explore(
        &mut self,
        tick: u32,
        near: impl Fn(usize) -> bool,
        chance: f64,
    ) -> Option<usize> {
        if let Some((spot, since)) = self.goes {
            if !near(spot) && tick < since + 20 * KEEPS {
                return Some(spot);
            }
            self.been[spot] = tick.max(1);
        }
        let mut all: Vec<usize> = (0..self.been.len()).filter(|&s| !near(s)).collect();
        all.sort_by_key(|&s| (self.been[s], s));
        let new = all.iter().filter(|&&s| self.been[s] == 0).count();
        let some = new.max(all.len().div_ceil(3));
        let spot = *all.get((chance * some as f64) as usize)?;
        self.goes = Some((spot, tick));
        Some(spot)
    }
}

// In a saved game: a line for each thing.

impl Mind {
    pub fn kept(&self) -> String {
        let mut text = String::new();
        for (name, n) in &self.knows {
            text += &format!("knows\t{n}\t{name}\n");
        }
        for (who, last) in self.last.iter().enumerate() {
            text += &match last {
                Some(Last {
                    at: [x, y, z],
                    tick,
                }) => format!("last\t{who}\t{x}\t{y}\t{z}\t{tick}\n"),
                None => format!("last\t{who}\n"),
            };
        }
        for (back, met) in self.back.iter().zip(&self.met) {
            text += &format!("back\t{back}\t{}\n", met.map_or(-1, i64::from));
        }
        for been in &self.been {
            text += &format!("been\t{been}\n");
        }
        for chance in &self.chances {
            text += &format!("chance\t{chance}\n");
        }
        if let Some((spot, since)) = self.goes {
            text += &format!("goes\t{spot}\t{since}\n");
        }
        if let Some((whom, until)) = self.revenge {
            text += &format!("revenge\t{whom}\t{until}\n");
        }
        for (due, range) in &self.balls {
            text += &format!("ball\t{due}\t{range}\n");
        }
        for (range, [hit, missed]) in self.spat.iter().enumerate() {
            if hit + missed > 0 {
                text += &format!("spat\t{range}\t{hit}\t{missed}\n");
            }
        }
        if let Some(b) = self.bout {
            text += &format!(
                "bout\t{}\t{}\t{}\t{}\t{}\n",
                b.way,
                u8::from(b.flyer),
                b.since,
                b.dealt,
                b.taken
            );
        }
        if let Some(since) = self.view {
            text += &format!("view\t{since}\n");
        }
        text + &format!("luck\t{}\n", self.luck)
    }

    /// One line of [`Mind::kept`]; `None`: it is none.
    pub fn give_back(&mut self, what: &str, rest: &str) -> Option<()> {
        let words: Vec<&str> = rest.split('\t').collect();
        let word = |i: usize| words.get(i).copied();
        let n = |i| word(i)?.parse::<u32>().ok();
        let f = |i| word(i)?.parse::<f64>().ok();
        match what {
            "knows" => drop(self.knows.insert(word(1)?.into(), n(0)?)),
            "ball" => self.balls.push((n(0)?, (n(1)? as usize).min(3))),
            "spat" => *self.spat.get_mut(n(0)? as usize)? = [n(1)?, n(2)?],
            "bout" => {
                self.bout = Some(Bout {
                    way: (n(0)? as usize).min(lessons::WAYS.len() - 1),
                    flyer: n(1)? != 0,
                    since: n(2)?,
                    dealt: f(3)? as f32,
                    taken: f(4)? as f32,
                })
            }
            "last" if words.len() == 1 => self.last.push(None),
            "last" => self.last.push(Some(Last {
                at: [f(1)?, f(2)?, f(3)?],
                tick: n(4)?,
            })),
            "back" => {
                self.back.push(n(0)?);
                self.met.push(n(1));
            }
            "been" => self.been.push(n(0)?),
            "chance" => self.chances.push(f(0)? as f32),
            "goes" => self.goes = Some((n(0)? as usize, n(1)?)),
            "revenge" => self.revenge = Some((n(0)? as usize, n(1)?)),
            "view" => self.view = n(0),
            "luck" => self.luck = word(0)?.parse().ok()?,
            _ => return None,
        }
        Some(())
    }

    /// Whether it is of a match with so many fighters, supplies and spots,
    /// or of one that has not begun.
    pub fn fits(&self, fighters: usize, supplies: usize, spots: usize) -> bool {
        let new = self.back.is_empty() && self.been.is_empty() && self.goes.is_none();
        let same = self.back.len() == supplies && self.been.len() == spots;
        let known = |who: Option<(usize, u32)>, of| who.is_none_or(|w| w.0 < of);
        (new || same) && known(self.goes, spots) && known(self.revenge, fighters)
    }
}

/// How likely a bot is to want to pay somebody back who took what it was
/// after, or killed it on the way there: by how near it was (0 to 1), how
/// much it needed it, and its nerve.
pub fn takes_it_ill(near: f32, need: f32, nerve: f32) -> f64 {
    f64::from(0.15 + 0.35 * near + 0.25 * need + 0.15 * nerve)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn played(minutes: u32, there: u32, visits: u32) -> Mind {
        let items = [
            ("experience", minutes),
            ("knowledge a", there),
            ("visited a", visits),
        ];
        Mind {
            knows: items.map(|(k, n)| (k.to_string(), n)).into(),
            ..Mind::default()
        }
    }

    #[test]
    fn who_has_played_for_long_is_better_and_knows_the_arena() {
        let all = [(0, 0, 0), (60, 10, 3), (600, 60, 20), (6000, 600, 200)];
        let all = all.map(|(m, t, v)| played(m, t, v));
        for w in all.windows(2) {
            let (new, old) = (&w[0], &w[1]);
            assert!(old.aim(Skill::Normal) > new.aim(Skill::Normal));
            assert!(old.reacts("a") < new.reacts("a"));
            assert!(old.pace("a") > new.pace("a") && old.strays("a") < new.strays("a"));
        }
        // The first hours are worth the most, and nobody passes their skill.
        let [new, hour, .., master] = &all;
        let [a, b, c] = [new, hour, master].map(|m| m.aim(Skill::Hard));
        assert!(b - a > (c - b) * 0.9 && c <= Skill::Hard.aim());
        assert!(master.aim(Skill::Easy) < hour.aim(Skill::Hard));
        // The best is a newcomer again in an arena it has never seen.
        assert!(master.pace("b") == new.pace("b") && master.strays("b") == 100);
        assert!(master.reacts("b") > master.reacts("a"));
    }

    #[test]
    fn its_first_shots_go_wide() {
        let mut m = played(60, 10, 3);
        (m.view, m.luck) = (Some(100), 0.0);
        let after = m.reacts("a");
        assert!(!m.hits(100 + after - 1, Skill::Normal, "a"));
        assert!(m.hits(100 + after, Skill::Normal, "a"));
        m.luck = 0.95;
        assert!(!m.hits(500, Skill::Normal, "a"));
        (m.view, m.luck) = (None, 0.0);
        assert!(!m.hits(500, Skill::Normal, "a"), "nobody seen");
    }

    #[test]
    fn it_goes_by_what_it_last_saw_and_for_whom_it_has_it_in() {
        let mut m = Mind::default();
        m.begin(3, 0, 0);
        let foes = [(1, "Rook"), (2, "Vex")];
        let quarry = |m: &Mind, tick| m.quarry(foes.into_iter(), tick).map(|q| q.0);
        assert_eq!(quarry(&m, 10), None);
        m.notice(1, [100.0, 0.0, 0.0], 100);
        m.notice(2, [900.0, 0.0, 0.0], 160);
        assert_eq!(quarry(&m, 200), Some(2), "the later");
        m.knows.insert("aggro Rook".into(), 2);
        assert_eq!(quarry(&m, 200), Some(1));
        m.revenge = Some((2, 900));
        assert_eq!(quarry(&m, 200), Some(2));
        assert_eq!(quarry(&m, 2000), None, "long ago");
        // There is nobody there any more.
        let near = |a: P3, b: P3| (a[0] - b[0]).abs() < 100.0;
        m.forget_near([880.0, 0.0, 0.0], 300, near);
        assert_eq!(quarry(&m, 300), Some(1));
    }

    #[test]
    fn a_pickup_that_is_gone_is_come_back_for_in_time_by_who_knows_it() {
        for (known, back) in [(0, 2400), (3, 1200)] {
            let mut m = Mind::default();
            m.begin(1, 1, 0);
            assert!(!m.thinks_there(0, "Ammo", 5), "nobody told it");
            assert!(m.sees_supply(0, "Ammo", false, 1200, 5));
            m.knows.insert("knows Ammo".into(), 1 + known);
            assert!(m.thinks_there(0, "Ammo", 6));
            assert!(!m.sees_supply(0, "Ammo", true, 1200, 100));
            assert_eq!(m.back[0], 100 + back);
            // (Seen gone again, it is not put off.)
            m.sees_supply(0, "Ammo", true, 1200, 200);
            assert_eq!(m.back[0], 100 + back);
        }
    }

    #[test]
    fn with_nothing_to_go_by_it_looks_everywhere() {
        let mut m = Mind::default();
        m.begin(1, 0, 5);
        let mut been = [0; 5];
        let mut dice = fio_dice::Random::new(3);
        let mut at = usize::MAX;
        for tick in 1..=20 {
            at = m.explore(tick * 60, |s| s == at, dice.unit()).unwrap();
            been[at] += 1;
        }
        assert!(been.iter().all(|&n| n >= 2), "{been:?}");
        // One it cannot get to is let be.
        m.goes = Some((0, 0));
        assert_ne!(m.explore(5000, |_| false, 0.99), Some(0));
    }

    #[test]
    fn a_save_has_all_of_it() {
        let mut m = played(3, 2, 1);
        m.begin(3, 2, 2);
        m.notice(1, [1.5, -2.0, 3.25], 77);
        (m.back[1], m.met[0], m.been[1]) = (9, Some(4), 5);
        (m.goes, m.revenge, m.view) = (Some((1, 6)), Some((2, 800)), Some(70));
        (m.luck, m.chances) = (0.123_456_7, vec![0.1, 0.9]);
        let mut again = Mind::default();
        for line in m.kept().lines() {
            let (what, rest) = line.split_once('\t').unwrap();
            again.give_back(what, rest).unwrap();
        }
        assert_eq!(again, m);
        assert!(m.fits(3, 2, 2) && !m.fits(3, 1, 2) && !m.fits(2, 2, 2));
        assert!(Mind::default().give_back("nonsense", "1").is_none());
    }

    #[test]
    fn it_takes_it_worse_the_nearer_it_was_and_the_more_it_needed_it() {
        assert!(takes_it_ill(1.0, 1.0, 0.5) > 0.75 && takes_it_ill(0.0, 0.0, 0.2) < 0.25);
    }
}
