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

/// Whether one of `others` stands at `at`.
pub fn taken(at: P3, others: &[(P3, bool)]) -> bool {
    others.iter().any(|o| distance(at, o.0) <= TAKEN)
}

/// The nearest place on the floor beside `start`, a taken one's, that nobody
/// stands on and that is reached from it in a straight line: with room for one
/// that flies, if there is such. Where there is none it is in the air, which
/// is told with it. The `others` are at `middle` over their floor.
pub fn beside(
    start: P3,
    middle: f64,
    others: &[(P3, bool)],
    ray: &dyn Fn(P3, P3) -> Option<P3>,
) -> Option<(P3, bool)> {
    let up = |p: P3, by: f64| [p[0], p[1] + by, p[2]];
    let from = floor(up(start, EYES), ray)?;
    let found = |room: (f64, f64)| {
        (0..BESIDES).find_map(|n| {
            let far = TAKEN * (1.1 + 0.55 * (n / 8) as f64);
            let turn = (n as f64 * 3.0 + (n / 8) as f64 * 0.5) * std::f64::consts::FRAC_PI_4 + 0.1;
            let there = [
                from[0] + far * turn.cos(),
                from[1] + EYES,
                from[2] + far * turn.sin(),
            ];
            if ray(up(from, EYES), there).is_some() {
                return None;
            }
            let on = floor(there, ray).filter(|f| (f[1] - from[1]).abs() <= STEP)?;
            let free = !taken(up(on, middle), others);
            (free && fits(on, room, ray)).then_some(on)
        })
    };
    let on_floor = found(FLYERS).or_else(|| found((ROOM, TALL)));
    let on_floor = on_floor.map(|p| (p, false));
    on_floor.or_else(|| in_the_air(from, middle, others, ray).map(|p| (p, true)))
}

/// Where there is no floor to spare, as in a nest, one that flies begins in
/// the free air over `from` or beside it: how high its feet are.
fn in_the_air(
    from: P3,
    middle: f64,
    others: &[(P3, bool)],
    ray: &dyn Fn(P3, P3) -> Option<P3>,
) -> Option<P3> {
    let by = |p: P3, [x, y, z]: P3| [p[0] + x, p[1] + y, p[2] + z];
    let (room, _) = FLYERS;
    let body = by(from, [0.0, MIDDLE, 0.0]);
    (0..BESIDES).find_map(|n| {
        let (up, far) = ((n % 4) as f64 * TAKEN, (1 + n / 16) as f64 * 1.6 * TAKEN);
        let turn = (n / 4) as f64 * std::f64::consts::FRAC_PI_2 + 0.1 + (n / 16) as f64 * 0.7;
        let there = by(body, [far * turn.cos(), up, far * turn.sin()]);
        let sides = [
            [room, 0.0, 0.0],
            [-room, 0.0, 0.0],
            [0.0, room, 0.0],
            [0.0, -room, 0.0],
            [0.0, 0.0, room],
            [0.0, 0.0, -room],
        ];
        let clear = ray(body, there).is_none()
            && sides
                .into_iter()
                .all(|s| ray(there, by(there, s)).is_none());
        let feet = by(there, [0.0, -MIDDLE, 0.0]);
        (clear && !taken(by(feet, [0.0, middle, 0.0]), others)).then_some(feet)
    })
}

/// So many places are tried beside a taken one: rings of eight.
const BESIDES: usize = 40;

/// Whether one has room on the floor at `p`: `room` to each side and `tall`
/// over it, and it is level.
fn fits(p: P3, (room, tall): (f64, f64), ray: &dyn Fn(P3, P3) -> Option<P3>) -> bool {
    let up = |p: P3, by: f64| [p[0], p[1] + by, p[2]];
    let side = |[x, z]: [f64; 2], high: f64| [p[0] + x, p[1] + high, p[2] + z];
    let free = |to: [f64; 2]| {
        let level = |f: P3| (f[1] - p[1]).abs() <= LEVEL;
        let clear = |high: f64| ray(up(p, high), side(to, high)).is_none();
        clear(EYES) && clear(MIDDLE) && floor(side(to, EYES), ray).is_some_and(level)
    };
    let sides = [[room, 0.0], [-room, 0.0], [0.0, room], [0.0, -room]];
    ray(up(p, EYES), up(p, tall)).is_none() && sides.into_iter().all(free)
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
/// The same for one that flies, which is wider: such places come first, if
/// there are enough of them.
const FLYERS: (f64, f64) = (84.0, 180.0);
const ENOUGH: usize = 4;
/// A flyer's middle, as high as `FLYER_UP`: a wall may lean.
const MIDDLE: f64 = 96.0;
/// Nor does it stand on a slope, or on an edge.
const LEVEL: f64 = 24.0;
/// The floor is no farther below somebody than this.
const DROP: f64 = 1024.0;
/// So many places are looked at.
const MOST_SEEN: usize = 3000;
/// And so many are tried for their room.
const MOST_TRIED: usize = 400;
/// Maps are made on a grid: a ray that ends on a wall, and one that begins
/// there, do not meet it. So one looks from a little beside the grid.
const BESIDE: [f64; 2] = [0.37, 0.61];
/// Two to come back at are at least this far apart: as wide as a bot looks.
const APART: f64 = 128.0;

/// The floor under `at`. `ray`: what a line from one place to another meets.
pub fn floor(at: P3, ray: &dyn Fn(P3, P3) -> Option<P3>) -> Option<P3> {
    ray(at, [at[0], at[1] - DROP, at[2]])
}

/// More places on the floor to come back at, for a map with few: up to
/// `most`, each as far from all others as can be. Only where one can walk to
/// from `starts`, stride by stride with no wall between, and back: never in a
/// wall or outside the map. Where that finds few, the strides are shorter (a
/// room full of chairs), and at last one may drop (from the top of a pillar).
pub fn more(starts: &[P3], most: usize, ray: &dyn Fn(P3, P3) -> Option<P3>) -> Vec<P3> {
    let mut best = Vec::new();
    for (stride, drop) in [(STRIDE, STEP), (STRIDE / 2.0, STEP), (STRIDE, DROP)] {
        let found = reached(starts, most, stride, drop, ray);
        if found.len() > best.len() {
            best = found;
        }
        if 2 * best.len() >= most {
            break;
        }
    }
    best
}

/// The same, by strides of `stride` and with no drop deeper than `drop`.
fn reached(
    starts: &[P3],
    most: usize,
    stride: f64,
    drop: f64,
    ray: &dyn Fn(P3, P3) -> Option<P3>,
) -> Vec<P3> {
    let up = |p: P3, by: f64| [p[0], p[1] + by, p[2]];
    let starts = starts
        .iter()
        .map(|s| [s[0] + BESIDE[0], s[1], s[2] + BESIDE[1]]);
    let starts: Vec<P3> = starts.filter_map(|s| floor(s, ray)).collect();
    let mut seen = starts.clone();
    let cell = |p: P3| [(p[0] / stride), (p[1] / TALL), (p[2] / stride)].map(|v| v.round() as i64);
    let mut known: BTreeSet<[i64; 3]> = seen.iter().map(|p| cell(*p)).collect();
    let mut next = 0;
    while next < seen.len() && seen.len() < MOST_SEEN {
        let here = seen[next];
        next += 1;
        for [x, z] in [[stride, 0.0], [-stride, 0.0], [0.0, stride], [0.0, -stride]] {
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
    // How far each is from the nearest that is taken.
    let nearest = |p: &P3, taken: &[P3]| {
        let all = taken.iter().map(|t| distance(*t, *p));
        all.fold(f64::INFINITY, f64::min)
    };
    let begin: Vec<f64> = seen.iter().map(|p| nearest(p, &starts)).collect();
    let with = |room: (f64, f64)| {
        let (mut far, mut found) = (begin.clone(), Vec::new());
        for _ in 0..MOST_TRIED {
            // (Of two as far, the first.)
            let best = (0..seen.len()).reduce(|a, b| if far[b] > far[a] { b } else { a });
            let Some(i) = best.filter(|&i| found.len() < most && far[i] >= APART) else {
                break;
            };
            let place = seen[i];
            far[i] = 0.0;
            if fits(place, room, ray) {
                found.push(place);
                for (far, p) in far.iter_mut().zip(&seen) {
                    *far = far.min(distance(place, *p));
                }
            }
        }
        found
    };
    let wide = with(FLYERS);
    if wide.len() >= ENOUGH.min(most) {
        return wide;
    }
    let narrow = with((ROOM, TALL));
    if narrow.len() > wide.len() {
        narrow
    } else {
        wide
    }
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
            // (As far from the start as so many strides.)
            [[-108.0, 0.0, -500.0], [-60.0, 300.0, 300.0]],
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
                // (Fio's ray is blind to a wall it begins in, too.)
                (from < to && from > 0.0).then_some(from)
            };
            let first = solid.iter().filter_map(near).reduce(f64::min)?;
            Some([0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * first))
        };
        let start = [-300.0, 60.0, -300.0];
        let places = more(&[start], 5, &ray);
        assert_eq!(places.len(), 5, "{places:?}");
        for (i, p) in places.iter().enumerate() {
            assert!(
                p[1].abs() < 1e-6 && p[0].abs() <= 456.0 && p[2].abs() <= 456.0,
                "{p:?}"
            );
            assert!(p[0] < 300.0, "in the pit: {p:?}");
            assert!(
                (p[0] + 84.0).abs() > 60.0 || p[2] > 300.0,
                "in the wall: {p:?}"
            );
            let others = places[..i].iter().chain([&[-299.63, 0.0, -299.39]]);
            assert!(others.into_iter().all(|o| distance(*o, *p) >= APART));
        }
        assert!(places.iter().any(|p| p[0] > 0.0), "round the wall");
        assert_eq!(places, more(&[start], 5, &ray));
        // Beside one who stands there: near, on the floor, each at a place of
        // their own.
        let mut others = vec![([-300.0, 50.0, -300.0], false)];
        for n in 0..6 {
            let (at, aloft) = beside(start, 50.0, &others, &ray).expect("room");
            assert!(
                !aloft && at[1].abs() < 1e-6 && at[0] < -130.0,
                "{n}: {at:?}"
            );
            let stands = [at[0], 50.0, at[2]];
            assert!(!taken(stands, &others), "{n}: {at:?}");
            others.push((stands, false));
        }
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
        assert!(
            below.len() == 3 && below.iter().all(|p| p[1] == 0.0),
            "{below:?}"
        );
        // Nothing to stand on, and nobody to begin from.
        assert!(more(&[start], 5, &|_, _| None).is_empty() && more(&[], 5, &ray).is_empty());
    }
}
