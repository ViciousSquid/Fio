//! Probability: chances put together, and what is known of dice before they
//! are rolled. A chance is a number from 0 (never) to 1 (always).

use std::collections::BTreeMap;

fn sure(chance: f64) -> f64 {
    if chance.is_nan() {
        return 0.0;
    }
    chance.clamp(0.0, 1.0)
}

/// That all of them happen, each on its own.
pub fn all_of(chances: &[f64]) -> f64 {
    chances.iter().map(|c| sure(*c)).product()
}

/// That one of them happens at least, each on its own.
pub fn any_of(chances: &[f64]) -> f64 {
    1.0 - chances.iter().map(|c| 1.0 - sure(*c)).product::<f64>()
}

/// That what has this chance happens `wanted` times or more in `tries`.
pub fn at_least(wanted: u32, tries: u32, chance: f64) -> f64 {
    let (chance, wanted) = (sure(chance), wanted as usize);
    if wanted == 0 {
        return 1.0;
    }
    if wanted > tries as usize {
        return 0.0;
    }
    // The chance of each count below `wanted` so far, one try after another.
    let mut fewer = vec![0.0; wanted];
    fewer[0] = 1.0;
    for _ in 0..tries {
        for k in (0..wanted).rev() {
            let won = k.checked_sub(1).map_or(0.0, |one| fewer[one] * chance);
            fewer[k] = fewer[k] * (1.0 - chance) + won;
        }
    }
    sure(1.0 - fewer.iter().sum::<f64>())
}

/// How many tries it takes on average; None for what never happens.
pub fn tries_for(chance: f64) -> Option<f64> {
    let chance = sure(chance);
    (chance > 0.0).then(|| 1.0 / chance)
}

/// How likely each total of some dice is.
#[derive(Clone, Debug, PartialEq)]
pub struct Odds(pub(crate) BTreeMap<i64, f64>);

impl Odds {
    /// Each total and its chance, the least first.
    pub fn totals(&self) -> impl ExactSizeIterator<Item = (i64, f64)> + '_ {
        self.0.iter().map(|(total, chance)| (*total, *chance))
    }

    pub fn exactly(&self, total: i64) -> f64 {
        self.0.get(&total).copied().unwrap_or(0.0)
    }

    /// Of `low` to `high`, both among them.
    pub fn between(&self, low: i64, high: i64) -> f64 {
        if low > high {
            return 0.0;
        }
        sure(self.0.range(low..=high).map(|(_, chance)| chance).sum())
    }

    /// Of reaching `target`.
    pub fn at_least(&self, target: i64) -> f64 {
        self.between(target, i64::MAX)
    }

    pub fn at_most(&self, total: i64) -> f64 {
        self.between(i64::MIN, total)
    }

    /// What it comes to on average.
    pub fn mean(&self) -> f64 {
        self.totals()
            .map(|(total, chance)| total as f64 * chance)
            .sum()
    }

    /// How far from the average it usually is (the standard deviation).
    pub fn spread(&self) -> f64 {
        let mean = self.mean();
        let off = |(total, chance): (i64, f64)| (total as f64 - mean).powi(2) * chance;
        self.totals().map(off).sum::<f64>().sqrt()
    }

    /// The target that is reached about this often: the one whose chance is
    /// nearest, the lower of two.
    pub fn target_for(&self, chance: f64) -> i64 {
        let chance = sure(chance);
        let (mut left, mut best) = (1.0f64, (f64::INFINITY, 0));
        for (total, here) in self.totals() {
            let off = (left - chance).abs();
            if off < best.0 - 1e-12 {
                best = (off, total);
            }
            left -= here;
        }
        best.1
    }
}
