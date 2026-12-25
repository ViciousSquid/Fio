//! Random numbers and dice, for the engine, for maps and for games.
//!
//! [`random`] is where every number comes from: one seed for each Play, and
//! streams of it that do not disturb one another. The dice are those of
//! Miniwind's diceroll API (`game/diceroll.py`): an expression such as
//! `2d6+3` ([`Dice`]), rolled against a target or not ([`Dice::roll`]), twice
//! for advantage or disadvantage ([`Dice::roll_twice`]), a chance made into a
//! d20 check ([`check_target`]), and the exact odds ([`Dice::odds`]).
//! [`probability`] is the arithmetic of chances.
//!
//! Nothing here knows of a world, a file or a screen: a game compiled for the
//! sandbox can use all of it, with its host as the [`Source`].

pub mod order;
pub mod probability;
pub mod random;

pub use order::{Order, Where};
pub use probability::Odds;
pub use random::{fresh_seed, seed_of, Random, Seeding, Source, DEFAULT_SEED};

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

/// Most dice in one term, most sides of a die, and the largest number added.
pub const MAX_DICE: u32 = 1000;
pub const MAX_SIDES: u32 = 10_000;
pub const MAX_ADDED: i64 = 1_000_000_000;
/// Most terms of an expression.
const MAX_TERMS: usize = 64;
/// Most work [`Dice::odds`] does.
const MAX_ODDS: u64 = 100_000;
/// How many rolls a [`History`] keeps.
pub const KEPT: usize = 50;
/// The dice there are on a table.
pub const SOLIDS: [u32; 6] = [4, 6, 8, 10, 12, 20];
/// The die a chance is checked on.
pub const CHECK_DIE: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Term {
    Dice { less: bool, count: u32, sides: u32 },
    Number(i64),
}

/// An expression that can be rolled: `d20`, `1d20+2d6+3`, `2d8 - 1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dice {
    terms: Vec<Term>,
    text: String,
}

/// What is wrong with an expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotDice(String);

impl fmt::Display for NotDice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NotDice {}

/// A roll: every die, what they come to, and whether that is enough.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Roll {
    /// The expression, as it was written.
    pub dice: String,
    pub total: i64,
    /// Each die in the order of the expression, one that is taken away too,
    /// and how many sides it has.
    pub faces: Vec<u32>,
    pub sides: Vec<u32>,
    /// What the numbers of the expression add.
    pub added: i64,
    pub target: Option<i64>,
}

/// What the console says first of each roll and random number: none happens
/// without a line of it, though the result may be kept quiet.
pub const SAYS: &str = "Diceroll:";

/// `Random number, 1 to 100`: that one is drawn.
pub fn drawing(low: &str, high: &str) -> String {
    format!("Random number, {low} to {high}")
}

impl Roll {
    /// `2d6+3: 4, 6`: the dice and how each fell.
    pub fn sum(&self) -> String {
        let few = |text: &str, most: usize| match text.char_indices().nth(most) {
            Some((end, _)) => format!("{}…", &text[..end]),
            None => text.to_string(),
        };
        let faces: Vec<String> = self.faces.iter().take(12).map(u32::to_string).collect();
        let more = self.faces.len().saturating_sub(12);
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        format!("{}: {}{more}", few(&self.dice, 40), faces.join(", "))
    }

    /// `Result 13 (2d6+3: 4, 6)`.
    pub fn result(&self) -> String {
        format!("Result {self} ({})", self.sum())
    }

    /// Whether the target was reached; None without one.
    pub fn success(&self) -> Option<bool> {
        self.target.map(|t| self.total >= t)
    }
}

/// `7 (need 14+): FAILED`, or the total alone.
impl fmt::Display for Roll {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.total)?;
        match (self.target, self.success()) {
            (Some(target), Some(true)) => write!(f, " (need {target}+): SUCCESS"),
            (Some(target), _) => write!(f, " (need {target}+): FAILED"),
            _ => Ok(()),
        }
    }
}

/// Which of two rolls counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Best {
    /// The higher.
    Advantage,
    /// The lower.
    Disadvantage,
}

/// The digits at `at`, and where they end. None if there are none, or more
/// than any limit here allows.
fn digits(text: &[u8], at: &mut usize) -> Option<i64> {
    let start = *at;
    while text.get(*at).is_some_and(u8::is_ascii_digit) {
        *at += 1;
    }
    let found = std::str::from_utf8(&text[start..*at]).ok()?;
    (!found.is_empty()).then(|| found.parse().unwrap_or(i64::MAX))
}

fn spaces(text: &[u8], at: &mut usize) {
    while text.get(*at).is_some_and(u8::is_ascii_whitespace) {
        *at += 1;
    }
}

impl std::str::FromStr for Dice {
    type Err = NotDice;

    fn from_str(text: &str) -> Result<Dice, NotDice> {
        let text = text.trim();
        let no = |why: String| Err(NotDice(why));
        if text.is_empty() {
            return no("there are no dice to roll".into());
        }
        let bytes = text.as_bytes();
        let near = |at: usize| String::from_utf8_lossy(&bytes[at..]).into_owned();
        let (mut at, mut terms) = (0, Vec::new());
        while at < bytes.len() {
            let sign = bytes[at];
            let less = sign == b'-';
            if matches!(sign, b'+' | b'-') {
                at += 1;
                spaces(bytes, &mut at);
            } else if !terms.is_empty() {
                return no(format!("expected + or - near '{}'", near(at)));
            }
            let start = at;
            let number = digits(bytes, &mut at);
            spaces(bytes, &mut at);
            if matches!(bytes.get(at), Some(b'd' | b'D')) {
                at += 1;
                spaces(bytes, &mut at);
                let Some(sides) = digits(bytes, &mut at) else {
                    return no("a die needs a number of sides".into());
                };
                let count = number.unwrap_or(1);
                if !(1..=i64::from(MAX_DICE)).contains(&count) {
                    return no(format!("from 1 to {MAX_DICE} dice can be rolled"));
                }
                if !(2..=i64::from(MAX_SIDES)).contains(&sides) {
                    return no(format!("a die has from 2 to {MAX_SIDES} sides"));
                }
                terms.push(Term::Dice {
                    less,
                    count: count as u32,
                    sides: sides as u32,
                });
            } else if let Some(n) = number {
                if n > MAX_ADDED {
                    return no(format!("{} is too large a number", near(start)));
                }
                terms.push(Term::Number(if less { -n } else { n }));
            } else {
                return no(format!("not dice: '{}'", near(start)));
            }
            if terms.len() > MAX_TERMS {
                return no(format!("more than {MAX_TERMS} terms"));
            }
            spaces(bytes, &mut at);
        }
        if !terms.iter().any(|t| matches!(t, Term::Dice { .. })) {
            return no(format!("'{text}' has no die in it"));
        }
        Ok(Dice {
            terms,
            text: text.to_string(),
        })
    }
}

impl Dice {
    /// The fewest dice of one of the [`SOLIDS`] that can come to `most`, the
    /// larger die where two do: how a flat maximum becomes a roll.
    pub fn reaching(most: u32) -> Dice {
        let most = most.max(1);
        let of = |sides: u32| (most.div_ceil(sides) * sides, most.div_ceil(sides));
        let best = SOLIDS.into_iter().min_by_key(|&s| (of(s), u32::MAX - s));
        let sides = best.unwrap_or(CHECK_DIE);
        let count = of(sides).1;
        Dice {
            terms: vec![Term::Dice {
                less: false,
                count,
                sides,
            }],
            text: format!("{count}d{sides}"),
        }
    }

    /// Roll them all once.
    pub fn roll(&self, from: &mut impl Source, target: Option<i64>) -> Roll {
        let (mut total, mut added) = (0, 0);
        let (mut faces, mut all) = (Vec::new(), Vec::new());
        for term in &self.terms {
            match *term {
                Term::Number(n) => added += n,
                Term::Dice { less, count, sides } => {
                    for _ in 0..count {
                        let face = from.whole(1, i64::from(sides));
                        faces.push(face as u32);
                        all.push(sides);
                        total += if less { -face } else { face };
                    }
                }
            }
        }
        Roll {
            dice: self.text.clone(),
            total: total + added,
            faces,
            sides: all,
            added,
            target,
        }
    }

    /// Roll twice, and keep the better or the worse.
    pub fn roll_twice(&self, from: &mut impl Source, target: Option<i64>, best: Best) -> Roll {
        let (a, b) = (self.roll(from, target), self.roll(from, target));
        let first = match best {
            Best::Advantage => a.total >= b.total,
            Best::Disadvantage => a.total <= b.total,
        };
        if first {
            a
        } else {
            b
        }
    }

    /// The least and the most it can come to.
    pub fn range(&self) -> (i64, i64) {
        self.terms.iter().fold((0, 0), |(low, high), t| match *t {
            Term::Number(n) => (low + n, high + n),
            Term::Dice { less, count, sides } => {
                let (few, many) = (i64::from(count), i64::from(count) * i64::from(sides));
                match less {
                    true => (low - many, high - few),
                    false => (low + few, high + many),
                }
            }
        })
    }

    /// How likely each total is. None if there are too many to work out.
    pub fn odds(&self) -> Option<Odds> {
        // In how many ways each total comes, from the least up.
        let mut ways = vec![1.0f64];
        let (mut work, mut all) = (0u64, 1.0);
        for term in &self.terms {
            let Term::Dice { count, sides, .. } = *term else {
                continue;
            };
            for _ in 0..count {
                work += ways.len() as u64 + u64::from(sides);
                if work > MAX_ODDS {
                    return None;
                }
                // A window as wide as the die, moved along.
                let mut next = vec![0.0; ways.len() + sides as usize - 1];
                let mut sum = 0.0f64;
                for (i, n) in next.iter_mut().enumerate() {
                    sum += ways.get(i).copied().unwrap_or(0.0);
                    if let Some(gone) = i.checked_sub(sides as usize) {
                        sum -= ways.get(gone).copied().unwrap_or(0.0);
                    }
                    *n = sum.max(0.0);
                }
                ways = next;
                all *= f64::from(sides);
            }
        }
        // Taking a die away is as likely to give k above the least as adding
        // it is: a die's faces are as many each way.
        let least = self.range().0;
        let odds = (least..).zip(ways.into_iter().map(|w| w / all));
        Some(Odds(odds.collect()))
    }

    /// How likely `target` is to be reached.
    pub fn odds_of(&self, target: i64) -> Option<f64> {
        Some(self.odds()?.at_least(target))
    }
}

/// The expression, as it was written.
impl fmt::Display for Dice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// Dice with what they are rolled for, as one types it: `2d6+3`, `1d20 14`,
/// `1d20 14 advantage`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub dice: Dice,
    pub target: Option<i64>,
    pub twice: Option<Best>,
}

impl Ask {
    /// `Rolled a D9`, `Rolled 2D6+3 with advantage for the lock`: that they
    /// are, not what they come to.
    pub fn announced(&self, label: &str) -> String {
        let dice = self.dice.to_string().to_uppercase();
        let one = dice.strip_prefix('1').unwrap_or(&dice);
        let one = one
            .strip_prefix('D')
            .filter(|sides| sides.parse::<u32>().is_ok());
        let dice = one.map_or(dice.clone(), |sides| format!("a D{sides}"));
        let twice = match self.twice {
            Some(Best::Advantage) => " with advantage",
            Some(Best::Disadvantage) => " with disadvantage",
            None => "",
        };
        let whose = if label.is_empty() {
            String::new()
        } else {
            format!(" for {label}")
        };
        format!("Rolled {dice}{twice}{whose}")
    }
}

impl std::str::FromStr for Ask {
    type Err = NotDice;

    fn from_str(text: &str) -> Result<Ask, NotDice> {
        let mut text = text.trim();
        let mut twice = None;
        if let Some((rest, word)) = text.rsplit_once(char::is_whitespace) {
            twice = match word.to_lowercase().as_str() {
                "advantage" => Some(Best::Advantage),
                "disadvantage" => Some(Best::Disadvantage),
                _ => None,
            };
            if twice.is_some() {
                text = rest.trim_end();
            }
        }
        let whole = text.parse::<Dice>();
        let (dice, target) = match whole {
            Ok(dice) => (dice, None),
            Err(why) => {
                let last = text.rsplit_once(char::is_whitespace);
                let split = last.and_then(|(d, t)| Some((d.parse().ok()?, t.parse().ok()?)));
                let (dice, target) = split.ok_or(why)?;
                (dice, Some(target))
            }
        };
        Ok(Ask {
            dice,
            target,
            twice,
        })
    }
}

impl Ask {
    pub fn roll(&self, from: &mut impl Source) -> Roll {
        match self.twice {
            Some(best) => self.dice.roll_twice(from, self.target, best),
            None => self.dice.roll(from, self.target),
        }
    }
}

/// How many faces of a die of `sides` win a check of `chance`, 0 to 1. Short
/// of certain one face loses, and better than impossible one wins.
pub fn check_faces(chance: f64, sides: u32) -> u32 {
    if chance >= 1.0 {
        return sides;
    }
    if chance.is_nan() || chance <= 0.0 {
        return 0;
    }
    let faces = (chance * f64::from(sides)).round_ties_even() as u32;
    faces.clamp(1, sides.saturating_sub(1).max(1))
}

/// The lowest roll of a die of `sides` that wins a check of `chance`: above
/// `sides` if none does.
pub fn check_target(chance: f64, sides: u32) -> i64 {
    i64::from(sides) - i64::from(check_faces(chance, sides)) + 1
}

/// How large a roll is to be shown where nothing else says so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Look {
    /// Of its usual size, in percent.
    pub percent: Option<u32>,
    /// The box: across and down.
    pub size: Option<(u32, u32)>,
    /// How fast they fall, in percent.
    pub speed: Option<u32>,
    /// How long the box stays, in milliseconds.
    pub hold: Option<u32>,
}

impl Look {
    /// `1.5` or `150%`.
    pub fn percent_of(text: &str) -> Option<u32> {
        let text = text.trim();
        let percent = match text.strip_suffix('%') {
            Some(p) => p.trim().parse::<f64>().ok()?,
            None => text.parse::<f64>().ok()? * 100.0,
        };
        (10.0..=1000.0)
            .contains(&percent)
            .then_some(percent.round() as u32)
    }

    /// `2.5`: in milliseconds.
    pub fn seconds_of(text: &str) -> Option<u32> {
        let seconds = text.trim().parse::<f64>().ok()?;
        (0.0..=3600.0)
            .contains(&seconds)
            .then_some((seconds * 1000.0) as u32)
    }

    /// `400x200`.
    pub fn size_of(text: &str) -> Option<(u32, u32)> {
        let (w, h) = text.trim().split_once(['x', 'X', ','])?;
        let side = |t: &str| t.trim().parse().ok().filter(|n| (24..=8192).contains(n));
        Some((side(w)?, side(h)?))
    }
}

/// A roll that was made, for whoever shows it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Rolled {
    /// Which it was: 1 for the first of all.
    pub number: u64,
    /// Whose dice they were (a name), and what the roll was for.
    pub by: String,
    pub label: String,
    /// Where it is to be seen. (A `Gui` is told by whose rolls it shows.)
    pub to: Where,
    pub look: Look,
    pub roll: Roll,
}

impl From<Roll> for Rolled {
    fn from(roll: Roll) -> Rolled {
        Rolled {
            number: 0,
            by: String::new(),
            label: String::new(),
            to: Where::View,
            look: Look::default(),
            roll,
        }
    }
}

/// The last [`KEPT`] rolls, the oldest first.
#[derive(Clone, Debug, Default)]
pub struct History {
    rolls: VecDeque<Arc<Rolled>>,
    made: u64,
}

impl History {
    /// Keep `rolled`, with the next number.
    pub fn keep(&mut self, mut rolled: Rolled) -> &Arc<Rolled> {
        if self.rolls.len() == KEPT {
            self.rolls.pop_front();
        }
        self.made += 1;
        rolled.number = self.made;
        self.rolls.push_back(Arc::new(rolled));
        &self.rolls[self.rolls.len() - 1]
    }

    /// Forget them; the numbers go on.
    pub fn clear(&mut self) {
        self.rolls.clear();
    }

    pub fn rolls(&self) -> impl DoubleEndedIterator<Item = &Arc<Rolled>> + ExactSizeIterator {
        self.rolls.iter()
    }

    pub fn last(&self) -> Option<&Arc<Rolled>> {
        self.rolls.back()
    }

    /// The last roll of the dice called `by`, or sent to its GUIs; of
    /// nobody's, the last that is to be seen falling.
    pub fn last_of(&self, by: &str) -> Option<&Arc<Rolled>> {
        let theirs = |r: &&Arc<Rolled>| match &r.to {
            Where::Gui(name) if name == by => true,
            Where::Silent | Where::Text if by.is_empty() => false,
            _ => by.is_empty() || r.by == by,
        };
        self.rolls.iter().rev().find(theirs)
    }

    /// How many rolls there have been.
    pub fn made(&self) -> u64 {
        self.made
    }
}
