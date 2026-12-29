//! `Block::climbs` leaves out the sides of a solid that cannot cut a body's
//! box, and `furthest` stops looking along a line nothing is left of. Both
//! are held here to what all the sides, each line followed to its end, say:
//! solids of many sides and bodies of many sizes, near, far, touching.

use fio_nav::body::Block;

/// `fio_physics::grid::furthest` as it was: every line cut by every side.
fn furthest_whole(sides: &[[f64; 4]], n: [f64; 3]) -> Option<f64> {
    let dot = |a: &[f64; 4], p: &[f64; 3]| a[0] * p[0] + a[1] * p[1] + a[2] * p[2];
    let cross = |a: &[f64; 3], b: &[f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let mut best: Option<f64> = None;
    for (i, a) in sides.iter().enumerate() {
        for b in &sides[..i] {
            let (na, nb) = ([a[0], a[1], a[2]], [b[0], b[1], b[2]]);
            let along = cross(&na, &nb);
            let size = along.iter().map(|v| v * v).sum::<f64>();
            if size < 1e-9 {
                continue;
            }
            let (u, v) = (cross(&nb, &along), cross(&along, &na));
            let at: [f64; 3] = std::array::from_fn(|k| (a[3] * u[k] + b[3] * v[k]) / size);
            let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
            for c in sides {
                let (speed, room) = (dot(c, &along), c[3] - dot(c, &at));
                if speed.abs() < 1e-9 {
                    if room < -1e-6 {
                        t1 = f64::NEG_INFINITY;
                    }
                } else if speed > 0.0 {
                    t1 = t1.min(room / speed);
                } else {
                    t0 = t0.max(room / speed);
                }
            }
            if t0 <= t1 && t0.is_finite() && t1.is_finite() {
                for t in [t0, t1] {
                    let f = (0..3).map(|k| n[k] * (at[k] + along[k] * t)).sum::<f64>();
                    best = Some(best.map_or(f, |b| b.max(f)));
                }
            }
        }
    }
    best
}

/// `Block::climbs` as it was, for a solid with sides: all of them asked.
fn climbs_whole(planes: &[[f64; 4]], lo: [f64; 3], hi: [f64; 3]) -> bool {
    const TOUCH: f64 = 1.0;
    let half = (hi[0] - lo[0]) * 0.5;
    let at = [lo[0] + half, lo[2] + half];
    let mut sides = planes.to_vec();
    for k in 0..3 {
        let mut n = [0.0; 4];
        (n[k], n[3]) = (1.0, hi[k] - TOUCH);
        sides.push(n);
        (n[k], n[3]) = (-1.0, -lo[k] - TOUCH);
        sides.push(n);
    }
    for (k, at) in [(0, at[0]), (2, at[1])] {
        for sign in [1.0, -1.0] {
            let mut n = [0.0, -1.0, 0.0, sign * at - lo[1]];
            n[k] = sign;
            sides.push(n);
        }
    }
    furthest_whole(&sides, [0.0, 1.0, 0.0]).is_none()
}

/// Numbers that are the same on every machine.
struct Luck(u64);

impl Luck {
    fn next(&mut self) -> f64 {
        self.0 = (self.0)
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
    }
    fn within(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

/// A solid of `sides` sides round `centre`, each `reach` or so from it; one
/// in three has sides that are not one long, as an old map's may be.
fn solid(luck: &mut Luck, sides: usize, centre: [f64; 3], reach: f64) -> Vec<[f64; 4]> {
    let scaled = luck.next() < 0.33;
    let mut planes: Vec<[f64; 4]> = Vec::new();
    // (Six that close it, then the rest any way.)
    for k in 0..3 {
        for sign in [1.0, -1.0] {
            let mut n = [0.0; 3];
            n[k] = sign;
            let d = sign * centre[k] + reach * luck.within(0.6, 1.4);
            planes.push([n[0], n[1], n[2], d]);
        }
    }
    while planes.len() < sides.max(6) {
        let n = [
            luck.within(-1.0, 1.0),
            luck.within(-1.0, 1.0),
            luck.within(-1.0, 1.0),
        ];
        let long = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if long < 0.2 {
            continue;
        }
        let by = if scaled { luck.within(0.05, 20.0) } else { 1.0 } / long;
        let n = n.map(|v| v * by);
        let d = n[0] * centre[0]
            + n[1] * centre[1]
            + n[2] * centre[2]
            + reach * luck.within(0.5, 1.3) * by * long;
        planes.push([n[0], n[1], n[2], d]);
    }
    planes
}

#[test]
fn climbs_says_what_all_the_sides_say() {
    let mut luck = Luck(0x5eed_f10);
    let (mut asked, mut climbed) = (0, 0);
    for round in 0..600 {
        let sides = [6, 8, 12, 20, 40, 70][round % 6];
        let centre = [
            luck.within(-200.0, 200.0),
            luck.within(-100.0, 100.0),
            luck.within(-200.0, 200.0),
        ];
        let reach = luck.within(8.0, 400.0);
        let planes = solid(&mut luck, sides, centre, reach);
        for _ in 0..12 {
            // A body's box, as `box_of` makes it: near the solid's edge, in
            // it, well away from it, or just touching one of its first sides.
            let wide = [4.0, 24.0, 32.0, 64.0, 160.0][(luck.next() * 5.0) as usize];
            let tall = luck.within(8.0, 200.0);
            let mut feet: [f64; 3] =
                std::array::from_fn(|k| centre[k] + luck.within(-1.6, 1.6) * reach);
            if luck.next() < 0.25 {
                // (Whole numbers: sides that only just meet.)
                feet = feet.map(f64::round);
            }
            let half = wide * 0.5;
            let lo = [feet[0] - half, feet[1], feet[2] - half];
            let hi = [feet[0] + half, feet[1] + tall, feet[2] + half];
            let block = Block {
                lo: [f64::NEG_INFINITY; 3],
                hi: [f64::INFINITY; 3],
                planes: &planes,
                is_door: false,
                is_mover: false,
                id: "",
                row: 0,
            };
            let (now, whole) = (block.climbs(lo, hi), climbs_whole(&planes, lo, hi));
            assert_eq!(now, whole, "round {round}: {planes:?} {lo:?} {hi:?}");
            asked += 1;
            climbed += usize::from(now);
        }
    }
    // (Both answers come up often: it is no test of one of them alone.)
    assert!(
        climbed * 10 > asked && (asked - climbed) * 10 > asked,
        "{climbed} of {asked}"
    );
}

#[test]
fn furthest_says_what_every_line_followed_to_its_end_says() {
    let mut luck = Luck(0xf10_f10);
    for round in 0..400 {
        let sides = [6, 9, 14, 30][round % 4];
        let centre = [
            luck.within(-50.0, 50.0),
            luck.within(-50.0, 50.0),
            luck.within(-50.0, 50.0),
        ];
        let reach = luck.within(4.0, 300.0);
        let mut planes = solid(&mut luck, sides, centre, reach);
        // (Now and then a side that leaves nothing.)
        if round % 5 == 0 {
            let p = planes[0];
            planes.push([-p[0], -p[1], -p[2], -p[3] - luck.within(-2.0, 50.0)]);
        }
        let n = [
            luck.within(-1.0, 1.0),
            luck.within(-1.0, 1.0),
            luck.within(-1.0, 1.0),
        ];
        let (now, whole) = (
            fio_physics::grid::furthest(&planes, n),
            furthest_whole(&planes, n),
        );
        assert_eq!(
            now.map(f64::to_bits),
            whole.map(f64::to_bits),
            "round {round}"
        );
    }
}
