//! Where a fighter comes back: anywhere their team may, by chance, but
//! seldom where enemies are about and never on top of somebody.

pub type P3 = [f64; 3];

/// Somebody stands on it.
const TAKEN: f64 = 96.0;
/// An enemy this far off is half the threat of one who is there.
const FAR: f64 = 400.0;

pub struct Spot {
    pub at: P3,
    /// Whose it is; `None`: anybody's.
    pub team: Option<usize>,
}

fn distance(a: P3, b: P3) -> f64 {
    let d: f64 = (0..3).map(|k| (a[k] - b[k]).powi(2)).sum();
    d.sqrt()
}

/// The place in `spots` for one of `team` (`None`: there are no teams);
/// `others` are all who live, and whether each is an enemy. `chance` is from
/// 0 up to 1.
pub fn choose(spots: &[Spot], team: Option<usize>, others: &[(P3, bool)], chance: f64) -> usize {
    let mine = |s: &Spot| team.is_none() || s.team == team;
    let free = |s: &Spot| others.iter().all(|o| distance(s.at, o.0) > TAKEN);
    let all = 0..spots.len();
    let first = |keep: &dyn Fn(&Spot) -> bool| -> Vec<usize> {
        all.clone().filter(|&i| keep(&spots[i])).collect()
    };
    let mut from = first(&|s| mine(s) && free(s));
    if from.is_empty() {
        from = first(&|s| s.team.is_none() && free(s));
    }
    if from.is_empty() {
        from = first(&mine);
    }
    if from.is_empty() {
        from = all.clone().collect();
    }
    let weight = |i: usize| {
        let threat = |o: &(P3, bool)| 1.0 / (1.0 + (distance(spots[i].at, o.0) / FAR).powi(2));
        1.0 / (0.05 + others.iter().filter(|o| o.1).map(threat).sum::<f64>())
    };
    let weights: Vec<f64> = from.iter().map(|&i| weight(i)).collect();
    let mut left = chance * weights.iter().sum::<f64>();
    for (&i, w) in from.iter().zip(&weights) {
        left -= w;
        if left < 0.0 {
            return i;
        }
    }
    from.last().copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spots() -> Vec<Spot> {
        let spot = |x, team| Spot {
            at: [x, 0.0, 0.0],
            team,
        };
        vec![
            spot(-1000.0, Some(0)),
            spot(-600.0, Some(0)),
            spot(600.0, Some(1)),
            spot(1000.0, Some(1)),
        ]
    }

    /// How often each comes out, of a hundred chances evenly spread.
    fn often(team: Option<usize>, others: &[(P3, bool)]) -> [usize; 4] {
        let mut n = [0; 4];
        for i in 0..100 {
            n[choose(&spots(), team, others, f64::from(i) / 100.0)] += 1;
        }
        n
    }

    #[test]
    fn it_is_a_place_of_ones_own_away_from_enemies_and_with_nobody_on_it() {
        assert_eq!(often(None, &[]), [25; 4]);
        assert_eq!(often(Some(1), &[]), [0, 0, 50, 50]);
        let near = often(None, &[([1000.0, 0.0, 120.0], true)]);
        assert!(near[0] > 2 * near[2] && near[2] > near[3], "{near:?}");
        assert_eq!(
            often(None, &[([1000.0, 0.0, 120.0], false)]),
            [25; 4],
            "a friend is no threat"
        );
        assert_eq!(
            often(Some(0), &[([-1000.0, 0.0, 20.0], false)]),
            [0, 100, 0, 0]
        );
        // All of them taken: one all the same.
        let all: Vec<(P3, bool)> = spots().iter().map(|s| (s.at, true)).collect();
        assert_eq!(often(Some(0), &all)[2..], [0, 0]);
        assert_eq!(choose(&[], None, &[], 0.5), 0);
    }
}
