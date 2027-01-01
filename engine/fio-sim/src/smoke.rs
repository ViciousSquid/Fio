//! Smoke that stays in the air (Rust only; owner, 2027-01-01): one breath of
//! it is gone at once, but who smokes on and on in one place makes a cloud
//! there, which comes slowly and goes slower. It stays where it was breathed
//! out. Everybody in a match has the same, sees no further through it than
//! anybody else, and monsters lose sight of whom it hides (`fio_physics::smoke`).

use crate::players::PlayerSlot;
use fio_json::Value;
use fio_physics::smoke::{Smoke, HALF};
use fio_physics::SpatialGrid;

/// The picture of the item that is smoked: a weapon that does not shoot.
pub const PICTURE: &str = "assets/sprites/custom1HUD.png";
/// The least there is of a cloud on a side, and how far into a wall it goes.
const LEAST: f64 = 60.0;
const INTO: f64 = 40.0;
/// Breath this near to a cloud goes into it.
const NEAR: f64 = 300.0;
/// Two clouds this near, and no wall between them, flow into one: so much of
/// the smaller a second. Whose they are is all the same.
const TOUCH: f64 = 520.0;
const FLOWS: f64 = 0.15;
/// How much wider two clouds are as one.
const WIDER: f64 = 0.26;
/// The most clouds at once: then the thinnest goes.
const MOST: usize = 8;
/// Seconds it takes to spread, and to leave.
const COMES: f64 = 2.5;
const LEAVES: f64 = 50.0;
/// How far in front of the eyes it is breathed out.
const BEFORE: f64 = 80.0;
/// Seconds the hand takes to the mouth, the shortest drag and the longest.
pub const RISES: f64 = 0.6;
pub const SHORTEST: f64 = 0.7;
pub const LUNGS: f64 = 6.0;

#[derive(Clone, Debug, PartialEq)]
struct Cloud {
    at: [f64; 3],
    reach: [[f64; 2]; 3],
    /// The smoke in it, and how much of that has spread: 1 is all there can be.
    smoke: f64,
    spread: f64,
    /// Seconds it has been there.
    age: f64,
    /// How much of a second cloud has come into it (0 to 1).
    joined: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clouds(Vec<Cloud>);

/// How far out a cloud is after so many seconds: it billows, and then creeps.
fn grown(age: f64) -> f64 {
    0.3 + 0.7 * age / (age + 7.0)
}

/// How thick so much smoke is, of the thickest: a breath or two is nothing.
fn thickness(spread: f64) -> f64 {
    let t = ((spread - 0.1) / 0.9).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d: [f64; 3] = std::array::from_fn(|k| a[k] - b[k]);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// How far a cloud at `at` gets along each axis before a wall: the furthest
/// of a few ways there, or a post would stop it.
fn reach(grid: &SpatialGrid, at: [f64; 3], wide: f64) -> [[f64; 2]; 3] {
    const ASIDE: [[f64; 2]; 5] = [
        [0.0, 0.0],
        [0.3, 0.1],
        [-0.3, 0.1],
        [0.1, 0.3],
        [-0.1, -0.3],
    ];
    std::array::from_fn(|k| {
        [-1.0, 1.0].map(|way| {
            let ways = ASIDE.map(|[a, b]| {
                let mut d = [0.0; 3];
                (d[k], d[(k + 1) % 3], d[(k + 2) % 3]) = (way, a, b);
                let long = (1.0 + a * a + b * b).sqrt();
                d.map(|v| v / long)
            });
            let got = grid.ray_hit_distances(at, &ways, HALF[k] * wide * 1.1, true);
            let far = got.iter().zip(&ways).map(|(far, d)| far * d[k].abs());
            (far.fold(LEAST, f64::max) + INTO).min(HALF[k] * wide)
        })
    })
}

impl Cloud {
    fn wide(&self) -> f64 {
        1.0 + WIDER * self.joined
    }
}

impl Clouds {
    /// Breathed out at `at`, after so many seconds of breathing in.
    fn breathe(&mut self, grid: &SpatialGrid, at: [f64; 3], seconds: f64) {
        let more = 0.06 + seconds * 0.03;
        let near = self.0.iter_mut().filter(|c| {
            let inside = Smoke {
                at: c.at,
                reach: c.reach,
                spread: 1.0,
                thick: 1.0,
            };
            apart(c.at, at) < NEAR && inside.holds(at)
        });
        if let Some(c) = near.min_by(|a, b| apart(a.at, at).total_cmp(&apart(b.at, at))) {
            c.smoke = (c.smoke + more).min(1.0);
            return;
        }
        if self.0.len() == MOST {
            let thin = (0..MOST).min_by(|&a, &b| self.0[a].spread.total_cmp(&self.0[b].spread));
            self.0.remove(thin.unwrap_or(0));
        }
        self.0.push(Cloud {
            at,
            reach: reach(grid, at, 1.0),
            smoke: more,
            spread: 0.0,
            age: 0.0,
            joined: 0.0,
        });
    }

    /// The nearest two that touch, the bigger first.
    fn touching(&self, grid: &SpatialGrid) -> Option<(usize, usize)> {
        let c = &self.0;
        let at = |i: usize| c[i].at.map(|v| v as f32).into();
        let pairs = (0..c.len()).flat_map(|i| (0..i).map(move |k| (k, i)));
        let near = pairs
            .map(|(a, b)| (apart(c[a].at, c[b].at), a, b))
            .filter(|&(far, a, b)| far < TOUCH && grid.has_line_of_sight(at(a), at(b), true));
        let (_, a, b) = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
        Some(if c[a].smoke >= c[b].smoke {
            (a, b)
        } else {
            (b, a)
        })
    }

    /// Two that touch become one, between where they were.
    fn flow(&mut self, grid: &SpatialGrid, dt: f64) {
        let Some((a, b)) = self.touching(grid) else {
            return;
        };
        let (from, more) = (self.0[b].at, (FLOWS * dt).min(self.0[b].smoke));
        self.0[b].smoke -= more;
        let c = &mut self.0[a];
        let part = more / (c.smoke + more);
        c.smoke = (c.smoke + more).min(1.0);
        c.joined = (c.joined + more).min(1.0);
        for k in 0..3 {
            let d = (from[k] - c.at[k]) * part;
            c.at[k] += d;
            c.reach[k] = [c.reach[k][0] + d, c.reach[k][1] - d];
        }
        let to = reach(grid, c.at, c.wide());
        for (r, to) in c.reach.iter_mut().flatten().zip(to.into_iter().flatten()) {
            *r = (*r + (to - *r) * (3.0 * dt).min(1.0)).max(LEAST);
        }
    }

    /// `dt` seconds later.
    fn step(&mut self, grid: &SpatialGrid, dt: f64) {
        if self.0.len() > 1 {
            self.flow(grid, dt);
        }
        for c in &mut self.0 {
            c.age += dt;
            c.smoke -= c.smoke * dt / LEAVES;
            c.spread += (c.smoke - c.spread) * dt / COMES;
        }
        self.0.retain(|c| c.smoke.max(c.spread) > 0.03);
    }

    /// One tick: who smokes breathes out, and the air goes on. `grid` is told
    /// what nobody sees through.
    pub(crate) fn tick(
        &mut self,
        grid: &mut SpatialGrid,
        players: std::slice::IterMut<'_, PlayerSlot>,
        dt: f64,
    ) {
        for p in players {
            let smokes = !p.vitals.dead && p.arms.smokes();
            let busy = p.gui.focus.is_some() || p.gui.holds_player() || p.hands.held.is_some();
            if smokes && !busy && p.last.does(crate::input::Action::Attack) {
                p.smoked += dt;
            } else if p.smoked > 0.0 {
                let seconds = (std::mem::take(&mut p.smoked) - RISES).clamp(SHORTEST, LUNGS);
                if smokes {
                    let eye = crate::session::eye_of(&p.body);
                    let way = eye.dir();
                    let far = grid.ray_hit_distances(eye.pos, &[way], BEFORE + 20.0, true)[0];
                    let before = (far - 20.0).clamp(0.0, BEFORE);
                    let at = std::array::from_fn(|k| eye.pos[k] + way[k] * before);
                    self.breathe(grid, at, seconds);
                }
            }
        }
        if !self.0.is_empty() {
            self.step(grid, dt);
        }
        if !(self.0.is_empty() && grid.smoke.is_empty()) {
            grid.smoke.clear();
            grid.smoke.extend(self.0.iter().filter_map(|c| {
                let thick = thickness(c.spread);
                (thick > 0.0).then_some(Smoke {
                    at: c.at,
                    reach: c.reach,
                    spread: grown(c.age) * c.wide(),
                    thick,
                })
            }));
        }
    }

    /// What two machines compare.
    pub(crate) fn numbers(&self) -> impl Iterator<Item = f64> + '_ {
        (self.0.iter()).flat_map(|c| {
            [
                c.at[0], c.at[1], c.at[2], c.smoke, c.spread, c.age, c.joined,
            ]
        })
    }

    /// For a saved game: whoever comes into a match has it from one.
    pub(crate) fn capture(&self) -> Option<Value> {
        let one = |c: &Cloud| {
            let all = c.at.into_iter().chain(c.reach.into_iter().flatten());
            Value::Array(
                all.chain([c.smoke, c.spread, c.age, c.joined])
                    .map(Value::Float)
                    .collect(),
            )
        };
        (!self.0.is_empty()).then(|| Value::Array(self.0.iter().map(one).collect()))
    }

    pub(crate) fn restore(saved: Option<&Value>) -> Clouds {
        let one = |v: &Value| {
            let n: Vec<f64> = (v.as_array()?.iter()).filter_map(Value::as_f64).collect();
            let n: [f64; 13] = n.try_into().ok()?;
            let sound = n.iter().all(|v| v.is_finite() && v.abs() < 1.0e7)
                && n[3..9].iter().all(|r| (LEAST..=HALF[0] * 1.3).contains(r))
                && n[9..11].iter().all(|s| (0.0..=1.0).contains(s))
                && n[11] >= 0.0
                && (0.0..=1.0).contains(&n[12]);
            sound.then(|| Cloud {
                at: [n[0], n[1], n[2]],
                reach: [[n[3], n[4]], [n[5], n[6]], [n[7], n[8]]],
                smoke: n[9],
                spread: n[10],
                age: n[11],
                joined: n[12],
            })
        };
        let all = saved.and_then(Value::as_array);
        Clouds(all.map_or(Vec::new(), |a| {
            a.iter().filter_map(one).take(MOST).collect()
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn later(c: &mut Clouds, seconds: f64) {
        (0..(seconds * 60.0) as usize).for_each(|_| {
            c.step(&SpatialGrid::new(), 1.0 / 60.0);
        });
    }

    fn thick(c: &Clouds) -> f64 {
        c.0.iter().map(|c| thickness(c.spread)).sum()
    }

    /// One breath is nothing; many make a cloud, which stays where it is,
    /// and goes little by little.
    #[test]
    fn breath_upon_breath_hangs_where_it_was() {
        let (grid, mut c) = (SpatialGrid::new(), Clouds::default());
        c.breathe(&grid, [0.0; 3], SHORTEST);
        later(&mut c, 5.0);
        assert!(thick(&c) < 0.01);
        let mut was = 0.0;
        for n in 1..8 {
            c.breathe(&grid, [f64::from(n) * 20.0, 0.0, 0.0], LUNGS);
            later(&mut c, 8.0);
            assert!(thick(&c) > was, "{n}");
            was = thick(&c);
        }
        assert!(
            was > 0.85 && c.0.len() == 1 && c.0[0].at == [0.0; 3],
            "{was}"
        );
        later(&mut c, 20.0);
        assert!((0.3..0.9).contains(&(thick(&c) / was)));
        later(&mut c, 180.0);
        assert!(c.0.is_empty());
        for n in 0..12 {
            c.breathe(&grid, [f64::from(n) * 1000.0, 0.0, 0.0], LUNGS);
            later(&mut c, 1.0);
        }
        assert!(c.0.len() == MOST && c.0[MOST - 1].at[0] == 11_000.0);
        assert_eq!(Clouds::restore(c.capture().as_ref()), c);
        assert_eq!(
            Clouds::restore(Some(&Value::Array(vec![Value::Null]))),
            Clouds::default()
        );
    }

    /// Two people smoke a few steps apart: it becomes one cloud, little by
    /// little, between them. Farther apart they are two.
    #[test]
    fn clouds_that_touch_become_one() {
        let grid = SpatialGrid::new();
        for (apart, left) in [(450.0, 1), (700.0, 2)] {
            let mut c = Clouds::default();
            for _ in 0..3 {
                c.breathe(&grid, [0.0; 3], LUNGS);
                c.breathe(&grid, [apart, 0.0, 0.0], LUNGS);
            }
            assert_eq!(c.0.len(), 2);
            let (mut was, mut thickest) = (c.clone(), 0.0f64);
            for _ in 0..60 * 15 {
                c.step(&grid, 1.0 / 60.0);
                // (Nothing jumps.)
                for (a, b) in was.0.iter().zip(&c.0).filter(|_| was.0.len() == c.0.len()) {
                    assert!(super::apart(a.at, b.at) < 3.0);
                    assert!((thickness(a.spread) - thickness(b.spread)).abs() < 0.02);
                }
                was = c.clone();
                thickest = (c.0.iter().map(|c| thickness(c.spread))).fold(thickest, f64::max);
            }
            assert_eq!(c.0.len(), left, "{c:?}");
            let one = &c.0[0];
            if left == 1 {
                assert!((120.0..330.0).contains(&one.at[0]), "{one:?}");
                assert!(
                    one.wide() > 1.1 && one.reach[0][1] > HALF[0] * 1.1,
                    "{one:?}"
                );
                assert!(thickest > 0.8, "{thickest}");
            } else {
                assert!(one.at == [0.0; 3] && thickest < 0.8, "{thickest}");
            }
            assert_eq!(Clouds::restore(c.capture().as_ref()), c);
        }
    }
}
