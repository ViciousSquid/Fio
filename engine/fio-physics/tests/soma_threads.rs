//! Soma on several cores: the same bits on any number of them (Rust only).

mod common;

use common::{angled_brush, box_brush, room};
use fio_physics::rigid::bodies::{Bodies, Contacts};
use fio_physics::rigid::pairs::{body_pairs, PairScratch};
use fio_physics::rigid::step::{step, StepScratch, SHARED_FROM};
use fio_physics::rigid::{inertia, BOX, CYLINDER, SPHERE, UNTURNED};
use fio_physics::FlatTerrain;
use std::sync::Arc;

/// A small generator of its own: the same numbers everywhere.
struct Rng(u64);

impl Rng {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn within(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

/// `n` boxes, drums and balls dropped close together.
fn heap(n: usize) -> Bodies {
    let mut r = Rng(0x5EED_1234_ABCD);
    let mut b = Bodies {
        position: Vec::new(),
        orientation: vec![UNTURNED; n],
        velocity: Vec::new(),
        spin: Vec::new(),
        still: vec![0.0; n],
        awake: vec![true; n],
        kind: Vec::new(),
        half: Vec::new(),
        inv_mass: vec![1.0 / 20.0; n],
        inv_moments: Vec::new(),
        friction: vec![0.55; n],
        restitution: vec![0.2; n],
        falls: vec![true; n],
        damping: vec![0.08; n],
        spin_damping: vec![0.6; n],
        moves: vec![true; n],
        solid: vec![true; n],
        fixed: vec![false; n],
        coarse: vec![false; n],
        gravity: vec![[f64::NAN; 3]; n],
        meshes: None,
    };
    for i in 0..n {
        let kind = [BOX, CYLINDER, SPHERE][i % 3];
        let (w, h) = (r.within(8.0, 14.0), r.within(8.0, 18.0));
        let half = if kind == SPHERE { [w; 3] } else { [w, h, w] };
        let m = inertia(kind, half, 20.0);
        b.kind.push(kind);
        b.half.push(half);
        b.inv_moments.push([1.0 / m[0], 1.0 / m[1], 1.0 / m[2]]);
        let (x, y, z) = (i % 8, i / 64, i / 8 % 8);
        b.position.push([
            x as f64 * 24.0 - 84.0 + r.within(-3.0, 3.0),
            14.0 + y as f64 * 25.0,
            z as f64 * 24.0 - 84.0 + r.within(-3.0, 3.0),
        ]);
        b.velocity.push([
            r.within(-80.0, 80.0),
            r.within(-90.0, 0.0),
            r.within(-80.0, 80.0),
        ]);
        b.spin.push([
            r.within(-2.0, 2.0),
            r.within(-2.0, 2.0),
            r.within(-2.0, 2.0),
        ]);
    }
    b
}

/// Every step's contacts and the bodies after it, as bits.
fn run(threads: usize, own_gravity: bool) -> (Vec<u64>, usize) {
    fio_par::with_threads(threads, || {
        // A pit with a step and a slope in it, the ground a little over its floor.
        let mut brushes = room(260.0, 16.0, 400.0, 0.0);
        brushes.push(box_brush(
            "step",
            [-60.0, 10.0, -60.0],
            [80.0, 20.0, 80.0],
            &[],
        ));
        brushes.push(angled_brush(
            "slope",
            [60.0, 30.0, 40.0],
            [90.0, 60.0, 90.0],
            [-1.0, 1.0, 0.0],
            None,
        ));
        let mut world = common::world_of(brushes);
        let mut grid = common::grid_of(&mut world);
        grid.set_terrain(Some(Arc::new(FlatTerrain {
            height: 1.5,
            solid: true,
        })));
        let mut b = heap(640);
        let own = vec![[40.0, -700.0, 0.0]; b.len()];
        let (mut s, mut c) = (StepScratch::default(), Contacts::default());
        let (mut bits, mut most) = (Vec::new(), 0);
        for _ in 0..35 {
            step(
                &mut b,
                &grid,
                1.0 / 30.0,
                -800.0,
                true,
                own_gravity.then_some(&own[..]),
                &mut c,
                &mut s,
            );
            most = most.max(c.len());
            bits.extend(c.body.iter().map(|&v| v as u64));
            bits.extend(c.other.iter().map(|&v| v as u64));
            for v in [&c.point, &c.normal, &b.position, &b.velocity, &b.spin] {
                bits.extend(v.iter().flatten().map(|f| f.to_bits()));
            }
            bits.extend(b.orientation.iter().flatten().map(|f| f.to_bits()));
            bits.extend(c.depth.iter().chain(&c.speed).map(|f| f.to_bits()));
            bits.extend(b.awake.iter().map(|&a| a as u64));
        }
        (bits, most)
    })
}

#[test]
fn a_heap_steps_to_the_same_bits_on_any_number_of_threads() {
    assert!(640 >= SHARED_FROM);
    for own in [false, true] {
        let (one, most) = run(1, own);
        assert!(most > 1500, "enough to share out: {most} contacts");
        for threads in [2, 4] {
            assert!(
                run(threads, own).0 == one,
                "{threads} threads, own gravity {own}"
            );
        }
    }
}

/// The pairs `body_pairs` answers, by looking at every two bodies.
fn every_pair(lo: &[[f64; 3]], hi: &[[f64; 3]], mine: &[bool], others: &[bool]) -> Vec<(u32, u32)> {
    let mut order: Vec<usize> = (0..lo.len()).filter(|&r| others[r]).collect();
    order.sort_by(|&p, &q| lo[p][0].partial_cmp(&lo[q][0]).unwrap());
    let mut out = Vec::new();
    for (p, &i) in order.iter().enumerate() {
        for &j in &order[p + 1..] {
            if (mine[i] || mine[j]) && (0..3).all(|k| lo[i][k] <= hi[j][k] && lo[j][k] <= hi[i][k])
            {
                out.push((i.min(j) as u32, i.max(j) as u32));
            }
        }
    }
    out
}

#[test]
fn the_broad_phase_finds_every_pair_in_the_sweeps_order() {
    let mut r = Rng(99);
    let mut s = PairScratch::default();
    let (mut a, mut b) = (Vec::new(), Vec::new());
    // Heaps of one size and of many, some bodies huge, most or few of them
    // moving, equal starts, touching faces, far from the origin.
    for case in 0..240 {
        let n = [2, 31, 32, 90, 300, 700][case % 6];
        let far = [0.0, -5000.0, 3e7, 2e9][case / 6 % 4];
        let room = [60.0, 250.0, 900.0][case % 3];
        let moving = [1.0, 0.5, 0.03][case / 3 % 3];
        let whole = case % 2 == 0;
        let (mut lo, mut hi, mut mine, mut others) = (vec![], vec![], vec![], vec![]);
        for _ in 0..n {
            let big = r.unit() < 0.02;
            let w = if big {
                r.within(100.0, 2000.0)
            } else {
                r.within(4.0, 30.0)
            };
            let mut at = [0.0; 3];
            for v in &mut at {
                *v = far + r.within(-room, room);
                if whole {
                    *v = (*v / 8.0).round() * 8.0;
                }
            }
            let w = if whole { (w / 8.0).ceil() * 8.0 } else { w };
            lo.push([at[0] - w, at[1] - w, at[2] - w]);
            hi.push([at[0] + w, at[1] + w, at[2] + w]);
            mine.push(r.unit() < moving);
            others.push(r.unit() < 0.95);
        }
        for r in 0..n {
            mine[r] &= others[r];
        }
        body_pairs(&lo, &hi, &mine, &others, &mut s, &mut a, &mut b);
        let got: Vec<_> = a.iter().copied().zip(b.iter().copied()).collect();
        assert!(
            got == every_pair(&lo, &hi, &mine, &others),
            "case {case}, {n} bodies"
        );
    }
}

/// One body moving among many at rest, or two far apart: those that rest
/// away from it are left out before the sweep, and the pairs are the same.
#[test]
fn the_broad_phase_finds_what_one_mover_meets_among_many_at_rest() {
    let mut r = Rng(7);
    let mut s = PairScratch::default();
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let mut met = 0;
    for case in 0..300 {
        let n = [2, 40, 400, 1500][case % 4];
        let (mut lo, mut hi) = (vec![], vec![]);
        for _ in 0..n {
            // (On whole numbers, so that faces touch and starts are equal.)
            let w = (r.within(1.0, 5.0)).round() * 8.0;
            let at: [f64; 3] = std::array::from_fn(|k| {
                let room = if k == 1 { 60.0 } else { 600.0 };
                (r.within(-room, room) / 8.0).round() * 8.0
            });
            lo.push(at.map(|v| v - w));
            hi.push(at.map(|v| v + w));
        }
        let mut mine = vec![false; n];
        for _ in 0..1 + case % 2 {
            mine[(r.unit() * n as f64) as usize % n] = true;
        }
        let others: Vec<bool> = (0..n).map(|k| mine[k] || r.unit() < 0.95).collect();
        body_pairs(&lo, &hi, &mine, &others, &mut s, &mut a, &mut b);
        let got: Vec<_> = a.iter().copied().zip(b.iter().copied()).collect();
        assert!(
            got == every_pair(&lo, &hi, &mine, &others),
            "case {case}, {n} bodies"
        );
        met += got.len();
    }
    assert!(met > 1000, "{met}");
}
