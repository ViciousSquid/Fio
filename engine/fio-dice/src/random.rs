//! Random numbers from a seed: the same after the same seed on every machine.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;

/// The seed of the recordings Fio was compared with Python Fio by, and of a
/// session that nobody chose one for.
pub const DEFAULT_SEED: u64 = 1234;
/// Seeds that Fio chooses are below this: short enough to be typed again.
const CHOSEN_BELOW: u64 = 1_000_000_000;

/// Whatever numbers come from. A game's own code gives its host's.
pub trait Source {
    /// A whole number from `low` to `high`, both among them.
    fn whole(&mut self, low: i64, high: i64) -> i64;
}

/// SplitMix64: one word of state, which a save can keep.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Random(u64);

impl Default for Random {
    fn default() -> Self {
        Random(DEFAULT_SEED)
    }
}

impl Random {
    pub fn new(seed: u64) -> Self {
        Random(seed)
    }

    /// The stream `name` of `seed`: what is drawn from one changes nothing in
    /// another.
    pub fn stream(seed: u64, name: &str) -> Self {
        Random(Random(seed).word() ^ hash(name))
    }

    /// What [`Random::new`] goes on from.
    pub fn state(&self) -> u64 {
        self.0
    }

    pub fn word(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// From 0 up to 1, 1 not among them.
    pub fn unit(&mut self) -> f64 {
        (self.word() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// True `chance` times in one: never at 0, always at 1.
    pub fn chance(&mut self, chance: f64) -> bool {
        self.unit() < chance
    }

    /// From `low` up to `high`, which is not among them.
    pub fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.unit()
    }

    /// Mostly near `mean`, seldom far: about two in three are within `spread`
    /// of it, and none is more than six times that away.
    pub fn bell(&mut self, mean: f64, spread: f64) -> f64 {
        // (Twelve added up: a logarithm is not the same on every machine.)
        let sum: f64 = (0..12).map(|_| self.unit()).sum();
        mean + (sum - 6.0) * spread
    }

    /// Which of `weights`, one of twice the weight twice as often; none where
    /// nothing weighs anything.
    pub fn weighted(&mut self, weights: &[f64]) -> Option<usize> {
        let weight = |w: &f64| if w.is_finite() { w.max(0.0) } else { 0.0 };
        let mut left = self.unit() * weights.iter().map(weight).sum::<f64>();
        let mut last = None;
        for (i, w) in weights
            .iter()
            .map(weight)
            .enumerate()
            .filter(|(_, w)| *w > 0.0)
        {
            last = Some(i);
            if left < w {
                break;
            }
            left -= w;
        }
        last
    }

    /// One of `among`; none of nothing.
    pub fn pick<'a, T>(&mut self, among: &'a [T]) -> Option<&'a T> {
        let last = among.len().checked_sub(1)?;
        among.get(self.whole(0, last as i64) as usize)
    }

    /// Every order is as likely as any other.
    pub fn shuffle<T>(&mut self, list: &mut [T]) {
        for i in (1..list.len()).rev() {
            list.swap(i, self.whole(0, i as i64) as usize);
        }
    }
}

impl Source for Random {
    fn whole(&mut self, low: i64, high: i64) -> i64 {
        let (low, high) = (low.min(high), low.max(high));
        let how_many = high.abs_diff(low) as u128 + 1;
        low.wrapping_add(((self.word() as u128 * how_many) >> 64) as i64)
    }
}

/// FNV-1a.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
    })
}

/// A seed as it is typed: a whole number is itself, any other text stands for
/// one. None for no text.
pub fn seed_of(text: &str) -> Option<u64> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.parse().unwrap_or_else(|_| hash(text)))
}

/// A seed nobody can foretell, from the system's own randomness.
pub fn fresh_seed() -> u64 {
    RandomState::new().hash_one(DEFAULT_SEED) % CHOSEN_BELOW
}

/// Where the random numbers of the next Play begin, unless its map has a seed
/// of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seeding {
    /// At [`DEFAULT_SEED`]: each Play is as the last.
    #[default]
    Same,
    /// At a new seed each time.
    Fresh,
    /// At this one, whatever the map says.
    Fixed(u64),
}

impl Seeding {
    pub fn seed(self, of_map: Option<u64>) -> u64 {
        match (self, of_map) {
            (Seeding::Fixed(seed), _) | (_, Some(seed)) => seed,
            (Seeding::Same, None) => DEFAULT_SEED,
            (Seeding::Fresh, None) => fresh_seed(),
        }
    }
}
