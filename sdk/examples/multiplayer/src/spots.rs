//! Where a fighter comes back: anywhere their team may, by chance, but
//! seldom where enemies are about and never on top of somebody.

use std::collections::BTreeSet;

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

/// How far it is from one place to the next that is looked at, how high a
/// step between them may be, and how high over the floor one looks: over
/// what lies about and what is walked up.
const STRIDE: f64 = 48.0;
const STEP: f64 = 40.0;
const EYES: f64 = 48.0;
/// The room a body needs: to each side, and over its head.
const ROOM: f64 = 44.0;
const TALL: f64 = 112.0;
/// The floor is no farther below somebody than this.
const DROP: f64 = 1024.0;
/// So many places are looked at.
const MOST_SEEN: usize = 3000;
/// Two to come back at are at least this far apart: as wide as a bot looks.
const APART: f64 = 128.0;

/// The floor under `at`. `ray`: what a line from one place to another meets.
pub fn floor(at: P3, ray: &dyn Fn(P3, P3) -> Option<P3>) -> Option<P3> {
    ray(at, [at[0], at[1] - DROP, at[2]])
}

/// More places on the floor to come back at, for a map with few: up to
/// `most`, each as far from all others as can be. Only where one can walk to
/// from `starts`, stride by stride with no wall between, and back: never in a
/// wall or outside the map. Where that leads nowhere (from the top of a
/// pillar) one may also drop.
pub fn more(starts: &[P3], most: usize, ray: &dyn Fn(P3, P3) -> Option<P3>) -> Vec<P3> {
    let found = reached(starts, most, STEP, ray);
    match found.is_empty() {
        true => reached(starts, most, DROP, ray),
        false => found,
    }
}

/// The same, with no drop between two strides deeper than `drop`.
fn reached(starts: &[P3], most: usize, drop: f64, ray: &dyn Fn(P3, P3) -> Option<P3>) -> Vec<P3> {
    let up = |p: P3, by: f64| [p[0], p[1] + by, p[2]];
    let mut taken: Vec<P3> = starts.iter().filter_map(|s| floor(*s, ray)).collect();
    let mut seen = taken.clone();
    let cell = |p: P3| {
        [(p[0] / STRIDE), (p[1] / TALL), (p[2] / STRIDE)].map(|v| v.round() as i64)
    };
    let mut known: BTreeSet<[i64; 3]> = seen.iter().map(|p| cell(*p)).collect();
    let mut next = 0;
    while next < seen.len() && seen.len() < MOST_SEEN {
        let here = seen[next];
        next += 1;
        for [x, z] in [[STRIDE, 0.0], [-STRIDE, 0.0], [0.0, STRIDE], [0.0, -STRIDE]] {
            let there = [here[0] + x, here[1] + EYES, here[2] + z];
            if known.contains(&cell(up(there, -EYES))) || ray(up(here, EYES), there).is_some() {
                continue;
            }
            let near = |f: &P3| (-drop..=STEP).contains(&(f[1] - here[1]));
            let on = floor(there, ray).filter(near);
            if let Some(on) = on.filter(|f| known.insert(cell(*f))) {
                seen.push(on);
            }
        }
    }
    let fits = |p: P3| {
        let from = up(p, EYES);
        let sides = [[ROOM, 0.0], [-ROOM, 0.0], [0.0, ROOM], [0.0, -ROOM]];
        let free = |[x, z]: [f64; 2]| ray(from, [from[0] + x, from[1], from[2] + z]).is_none();
        ray(from, up(p, TALL)).is_none() && sides.into_iter().all(free)
    };
    let mut found = Vec::new();
    while found.len() < most {
        let far = |p: &P3| {
            let all = taken.iter().map(|t| distance(*t, *p));
            all.fold(f64::INFINITY, f64::min)
        };
        // (Of two as far, the first.)
        let best = seen.iter().enumerate().map(|(i, p)| (far(p), i));
        let best = best.reduce(|a, b| if b.0 > a.0 { b } else { a });
        let Some((_, i)) = best.filter(|b| b.0 >= APART) else {
            break;
        };
        let place = seen.swap_remove(i);
        if fits(place) {
            taken.push(place);
            found.push(place);
        }
    }
    found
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

    /// A room of 1000 by 1000 with its floor at 0, a wall across it with a
    /// door, a pit and a low ceiling in a corner: places in all of it but
    /// those, and none outside.
    #[test]
    fn more_places_are_where_one_can_walk_to() {
        // (Boxes, by their least and most.)
        let solid: [[P3; 2]; 7] = [
            [[-600.0, -200.0, -600.0], [600.0, -100.0, 600.0]],
            [[-600.0, -100.0, -600.0], [300.0, 0.0, 600.0]],
            [[-600.0, 0.0, -600.0], [-500.0, 300.0, 600.0]],
            [[500.0, -100.0, -600.0], [600.0, 300.0, 600.0]],
            [[-600.0, 0.0, -600.0], [600.0, 300.0, -500.0]],
            [[-600.0, 0.0, 500.0], [600.0, 300.0, 600.0]],
            [[-100.0, 0.0, -500.0], [-80.0, 300.0, 300.0]],
        ];
        let ray = |a: P3, b: P3| {
            let near = |[lo, hi]: &[P3; 2]| {
                let (mut from, mut to) = (0.0f64, 1.0f64);
                for k in 0..3 {
                    let d = b[k] - a[k];
                    if d.abs() < 1e-9 {
                        if a[k] <= lo[k] || a[k] >= hi[k] {
                            return None;
                        }
                        continue;
                    }
                    let (s, t) = ((lo[k] - a[k]) / d, (hi[k] - a[k]) / d);
                    (from, to) = (from.max(s.min(t)), to.min(s.max(t)));
                }
                (from < to).then_some(from)
            };
            let first = solid.iter().filter_map(near).reduce(f64::min)?;
            Some([0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * first))
        };
        let start = [-300.0, 60.0, -300.0];
        let places = more(&[start], 5, &ray);
        assert_eq!(places.len(), 5, "{places:?}");
        for (i, p) in places.iter().enumerate() {
            assert!(p[1] == 0.0 && p[0].abs() <= 456.0 && p[2].abs() <= 456.0, "{p:?}");
            assert!(p[0] < 300.0, "in the pit: {p:?}");
            assert!((p[0] + 90.0).abs() > 40.0 || p[2] > 300.0, "in the wall: {p:?}");
            let others = places[..i].iter().chain([&[-300.0, 0.0, -300.0]]);
            assert!(others.into_iter().all(|o| distance(*o, *p) >= APART));
        }
        assert!(places.iter().any(|p| p[0] > 0.0), "round the wall");
        assert_eq!(places, more(&[start], 5, &ray));
        // From a pillar there is no way but down.
        let pillar = |a: P3, b: P3| {
            let up = |p: P3| p[0].abs().max(p[2].abs()) <= 30.0;
            let [x, _, z] = b;
            if x.abs().max(z.abs()) > 400.0 {
                return None;
            }
            let top = if up(b) { 300.0 } else { 0.0 };
            ((a[0], a[2]) == (x, z) && a[1] >= top && b[1] < top).then_some([x, top, z])
        };
        let below = more(&[[0.0, 350.0, 0.0]], 3, &pillar);
        assert!(below.len() == 3 && below.iter().all(|p| p[1] == 0.0), "{below:?}");
        // Nothing to stand on, and nobody to begin from.
        assert!(more(&[start], 5, &|_, _| None).is_empty() && more(&[], 5, &ray).is_empty());
    }
}
