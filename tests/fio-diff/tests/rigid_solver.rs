//! The rigid-body solver against the Python reference, function by
//! function.
//!
//! `diff/python/emit_rigid_solver_fixtures.py` writes, for scenes of boxes,
//! cylinders and balls (piled, side by side, overlapping, asleep, fixed),
//! the inputs and every array written by `rigid.turn`, `body_pairs`,
//! `_pair_axis`, `_pair_contacts`, `_support`, `overlap_box`, `_balls_met`,
//! `_closing`, `_solve`, `_separate` (with `_level`), `_ups`, `_across`,
//! `_rolls_on`, `_roll_resist`, `_roll_resist_up`, `_rest`, `_on_still`,
//! `_balanced`, `settle` (with `_square`), each of `_solve`, `_separate`,
//! `turn` and `overlap_box` by both of Python's paths. All compared here
//! bit for bit (`to_bits`, the sign of zero included), except where
//! Python's `np.arcsin` (NumPy's own AVX-512 kernel) differed from libm's
//! `asin` for the case: there, to 4 ulps of the value's magnitude (at
//! least 1.0; the fixture counts those cases).

use fio_diff::workspace_root;
use fio_json::{Map, Value};
use fio_physics::rigid::bodies::{Bodies, Contacts};
use fio_physics::rigid::pairs::{self, PairScratch, Substep};
use fio_physics::rigid::rest::{self, RestScratch};
use fio_physics::rigid::roll::{self, RollScratch};
use fio_physics::rigid::solve::{self, Along, SolveScratch};
use fio_physics::rigid::{qmat, turn_with, Mat3, Quat, BOX};
use fio_physics::{SpatialGrid, Still};

fn load(name: &str) -> Option<Value> {
    let path = workspace_root()
        .join("tests/diff/fixtures/rigid_solver")
        .join(name);
    let bytes = std::fs::read(&path).ok()?;
    Some(fio_json::parse_bytes(&bytes).unwrap())
}

fn arr(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

fn fs(v: &Value) -> Vec<f64> {
    arr(v).iter().map(f).collect()
}

fn v3(v: &Value) -> [f64; 3] {
    let a = arr(v);
    [f(&a[0]), f(&a[1]), f(&a[2])]
}

fn v3s(v: &Value) -> Vec<[f64; 3]> {
    arr(v).iter().map(v3).collect()
}

fn q4s(v: &Value) -> Vec<Quat> {
    arr(v)
        .iter()
        .map(|q| {
            let a = arr(q);
            [f(&a[0]), f(&a[1]), f(&a[2]), f(&a[3])]
        })
        .collect()
}

fn bools(v: &Value) -> Vec<bool> {
    arr(v).iter().map(|b| b.as_bool().unwrap()).collect()
}

fn ints(v: &Value) -> Vec<i64> {
    arr(v).iter().map(|b| f(b) as i64).collect()
}

fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or_else(|| panic!("no {k}"))
}

fn bodies(v: &Value) -> Bodies {
    let n = arr(get(v, "kind")).len();
    Bodies {
        position: v3s(get(v, "position")),
        orientation: q4s(get(v, "orientation")),
        velocity: v3s(get(v, "velocity")),
        spin: v3s(get(v, "spin")),
        still: fs(get(v, "still")),
        awake: bools(get(v, "awake")),
        kind: ints(get(v, "kind")).into_iter().map(|k| k as u8).collect(),
        half: v3s(get(v, "half")),
        inv_mass: fs(get(v, "inv_mass")),
        inv_moments: v3s(get(v, "inv_moments")),
        friction: fs(get(v, "friction")),
        restitution: fs(get(v, "restitution")),
        falls: bools(get(v, "falls")),
        damping: fs(get(v, "damping")),
        spin_damping: fs(get(v, "spin_damping")),
        moves: bools(get(v, "moves")),
        solid: bools(get(v, "solid")),
        fixed: bools(get(v, "fixed")),
        coarse: bools(get(v, "coarse")),
        gravity: vec![[f64::NAN; 3]; n],
        meshes: None,
    }
}

fn contacts(v: &Value) -> Contacts {
    let body = ints(get(v, "body"));
    let mut c = Contacts::default();
    for (k, b) in body.iter().enumerate() {
        c.push(
            *b as usize,
            ints(get(v, "other"))[k],
            v3(&arr(get(v, "point"))[k]),
            v3(&arr(get(v, "normal"))[k]),
            f(&arr(get(v, "depth"))[k]),
        );
    }
    c
}

fn rotations(b: &Bodies) -> Vec<Mat3> {
    b.orientation.iter().map(|&q| qmat(q)).collect()
}

/// Bits equal (the sign of zero too), or -- with `ulps` -- within that
/// many units of the last place of the larger magnitude (at least 1.0: a
/// quaternion's near-zero component is rounding noise of the whole).
fn same(x: f64, y: f64, ulps: u64) -> bool {
    if x.to_bits() == y.to_bits() {
        return true;
    }
    ulps > 0 && (x - y).abs() <= ulps as f64 * f64::EPSILON * x.abs().max(y.abs()).max(1.0)
}

#[track_caller]
fn check(what: &str, got: &[f64], want: &[f64], ulps: u64) {
    assert_eq!(got.len(), want.len(), "{what}: length");
    let bad: Vec<usize> = (0..got.len())
        .filter(|&i| !same(got[i], want[i], ulps))
        .collect();
    assert!(
        bad.is_empty(),
        "{what}: {} of {} differ; first at {}: rust {:e} python {:e}",
        bad.len(),
        got.len(),
        bad[0],
        got[bad[0]],
        want[bad[0]]
    );
}

#[track_caller]
fn check3(what: &str, got: &[[f64; 3]], want: &[[f64; 3]], ulps: u64) {
    check(what, &got.concat(), &want.concat(), ulps);
}

#[track_caller]
fn check4(what: &str, got: &[Quat], want: &[Quat], ulps: u64) {
    check(what, &got.concat(), &want.concat(), ulps);
}

fn along_of(v: &Value) -> (Option<Vec<f64>>, Option<Vec<[f64; 2]>>) {
    if v.is_null() {
        return (None, None);
    }
    let a = arr(v);
    if a.first().is_some_and(|x| x.as_array().is_some()) {
        (
            None,
            Some(a.iter().map(|p| [f(&arr(p)[0]), f(&arr(p)[1])]).collect()),
        )
    } else {
        (Some(fs(v)), None)
    }
}

fn grid_of(brushes: &Value) -> SpatialGrid {
    let mut list = Vec::new();
    for (k, b) in arr(brushes).iter().enumerate() {
        let mut m = Map::new();
        m.insert("id", Value::Str(format!("id-{k}")));
        m.insert("name", Value::Str(format!("brush{k}")));
        m.insert("pos", get(b, "pos").clone());
        m.insert("size", get(b, "size").clone());
        list.push(Value::Object(m));
    }
    let mut doc = Map::new();
    doc.insert("brushes", Value::Array(list));
    doc.insert("things", Value::Array(vec![]));
    let mut world = fio_world::World::from_level(&Value::Object(doc)).unwrap();
    let mut g = SpatialGrid::new();
    g.populate(&mut world, &Still, &fio_geometry::Solve);
    g
}

macro_rules! fixture {
    ($name:expr) => {
        match load($name) {
            Some(d) => d,
            None => {
                eprintln!(
                    "skipped: no {} (run diff/python/emit_rigid_solver_fixtures.py)",
                    $name
                );
                return;
            }
        }
    };
}

#[test]
#[cfg_attr(
    not(feature = "platform-libm"),
    ignore = "bit-exact to glibc's rounding: run with --features fio-diff/platform-libm on Linux"
)]
fn turn_matches_python() {
    let doc = fixture!("turn.json");
    for (i, c) in arr(get(&doc, "cases")).iter().enumerate() {
        let mut q = q4s(get(c, "q"));
        let spin = v3s(get(c, "spin"));
        turn_with(
            &mut q,
            &spin,
            f(get(c, "dt")),
            get(c, "vector").as_bool().unwrap(),
        );
        check4(&format!("turn case {i}"), &q, &q4s(get(c, "out")), 0);
    }
}

#[test]
fn body_pairs_match_python() {
    let doc = fixture!("body_pairs.json");
    let mut s = PairScratch::default();
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for (i, c) in arr(get(&doc, "cases")).iter().enumerate() {
        pairs::body_pairs(
            &v3s(get(c, "lo")),
            &v3s(get(c, "hi")),
            &bools(get(c, "candidates")),
            &bools(get(c, "others")),
            &mut s,
            &mut a,
            &mut b,
        );
        let got: Vec<i64> = a.iter().map(|&x| x as i64).collect();
        assert_eq!(got, ints(get(c, "a")), "case {i}: a");
        let got: Vec<i64> = b.iter().map(|&x| x as i64).collect();
        assert_eq!(got, ints(get(c, "b")), "case {i}: b");
    }
}

#[test]
fn pair_contacts_match_python() {
    let doc = fixture!("pair_contacts.json");
    let mut s = PairScratch::default();
    let mut total = 0;
    for (i, sc) in arr(get(&doc, "scenes")).iter().enumerate() {
        let b = bodies(get(sc, "bodies"));
        let rot = rotations(&b);
        let a: Vec<u32> = ints(get(sc, "a")).into_iter().map(|x| x as u32).collect();
        let bb: Vec<u32> = ints(get(sc, "b")).into_iter().map(|x| x as u32).collect();
        // _pair_axis.
        let (mut an, mut ad) = (Vec::new(), Vec::new());
        for (&p, &q) in a.iter().zip(&bb) {
            let (p, q) = (p as usize, q as usize);
            let (n, d) = pairs::pair_axis_one::<false>(
                b.kind[p],
                b.half[p],
                b.position[p],
                &rot[p],
                b.kind[q],
                b.half[q],
                b.position[q],
                &rot[q],
            );
            an.push(n);
            ad.push(d);
        }
        check3(
            &format!("scene {i}: axis normal"),
            &an,
            &v3s(get(sc, "axis_normal")),
            0,
        );
        check(
            &format!("scene {i}: axis depth"),
            &ad,
            &fs(get(sc, "axis_depth")),
            0,
        );
        // _pair_contacts.
        let owner: Vec<u32> = ints(get(sc, "owner"))
            .into_iter()
            .map(|x| x as u32)
            .collect();
        let world = v3s(get(sc, "world"));
        let mut c = Contacts::default();
        pairs::pair_contacts(
            &b.kind,
            &b.half,
            &b.position,
            &rot,
            &owner,
            &world,
            &a,
            &bb,
            &mut s,
            &mut c,
        );
        let want = contacts(get(sc, "contacts"));
        assert_eq!(c.body, want.body, "scene {i}: body");
        assert_eq!(c.other, want.other, "scene {i}: other");
        check3(&format!("scene {i}: point"), &c.point, &want.point, 0);
        check3(&format!("scene {i}: normal"), &c.normal, &want.normal, 0);
        check(&format!("scene {i}: depth"), &c.depth, &want.depth, 0);
        total += c.len();
        // _balls_met three ways.
        let balls = get(sc, "balls");
        let h_each = fs(get(balls, "h_each"));
        let up = v3s(get(balls, "up"));
        for (key, h, u) in [
            ("one", Substep::One(1.0 / 30.0), None),
            ("each", Substep::Each(&h_each), None),
            ("up_one", Substep::One(1.0 / 30.0), Some(up.as_slice())),
        ] {
            let mut cc = want.clone();
            pairs::balls_met(&b.kind, &b.half, &b.position, &b.velocity, &mut cc, 0, h, u);
            check3(
                &format!("scene {i}: balls_met {key}"),
                &cc.normal,
                &v3s(get(balls, key)),
                0,
            );
        }
    }
    assert!(total > 50, "few contacts: {total}");
    for (i, sp) in arr(get(&doc, "supports")).iter().enumerate() {
        let b = bodies(get(sp, "bodies"));
        let rot = rotations(&b);
        let got: Vec<[f64; 3]> = v3s(get(sp, "n"))
            .iter()
            .enumerate()
            .map(|(r, &n)| pairs::support(b.kind[r], b.half[r], b.position[r], &rot[r], n))
            .collect();
        let want = v3s(get(sp, "out"));
        assert_eq!(got.len(), want.len(), "support {i}: body count");
        for (r, (actual, expected)) in got.iter().zip(&want).enumerate() {
            // NumPy's vectorized hypot for cylinder ring support can differ
            // from Rust's scalar hypot by one ULP. Keep every other shape
            // bit-exact, and constrain this tolerance to cylinder coordinates.
            let ulps = if b.kind[r] == fio_physics::rigid::CYLINDER {
                1
            } else {
                0
            };
            check3(
                &format!("support {i}, body {r}"),
                std::slice::from_ref(actual),
                std::slice::from_ref(expected),
                ulps,
            );
        }
    }
    let id = qmat([1.0, 0.0, 0.0, 0.0]);
    for (i, ov) in arr(get(&doc, "overlaps")).iter().enumerate() {
        let b = bodies(get(ov, "bodies"));
        let rot = rotations(&b);
        let (centre, bh) = (v3(get(ov, "centre")), v3(get(ov, "box_half")));
        let small = get(ov, "small").as_bool().unwrap();
        let (mut nn, mut dd) = (Vec::new(), Vec::new());
        for r in 0..b.len() {
            let (n, d) = if small {
                pairs::pair_axis_one::<true>(
                    BOX,
                    bh,
                    centre,
                    &id,
                    b.kind[r],
                    b.half[r],
                    b.position[r],
                    &rot[r],
                )
            } else {
                pairs::pair_axis_one::<false>(
                    BOX,
                    bh,
                    centre,
                    &id,
                    b.kind[r],
                    b.half[r],
                    b.position[r],
                    &rot[r],
                )
            };
            nn.push(n);
            dd.push(d);
        }
        check3(
            &format!("overlap_box {i} (small {small}): normal"),
            &nn,
            &v3s(get(ov, "normal")),
            0,
        );
        check(
            &format!("overlap_box {i} (small {small}): depth"),
            &dd,
            &fs(get(ov, "depth")),
            0,
        );
        // The dispatching entry point agrees with the path for its count.
        let rows: Vec<usize> = (0..b.len()).collect();
        let mut out = Vec::new();
        pairs::overlap_box(
            &b.kind,
            &b.half,
            &b.position,
            &rot,
            &rows,
            centre,
            bh,
            &mut out,
        );
        if small == (rows.len() < pairs::OVERLAP_VECTOR_FROM) {
            let got: Vec<f64> = out.iter().map(|o| o.1).collect();
            check(
                &format!("overlap_box {i}: dispatched"),
                &got,
                &fs(get(ov, "depth")),
                0,
            );
        }
    }
}

#[test]
fn solve_and_separate_match_python() {
    let doc = fixture!("solve.json");
    let mut s = SolveScratch::default();
    let mut paths = [0usize; 2];
    for (i, c) in arr(get(&doc, "closing")).iter().enumerate() {
        let b = bodies(get(c, "bodies"));
        let k = contacts(get(c, "contacts"));
        let mut out = Vec::new();
        solve::closing(&b, &k.body, &k.other, &k.point, &k.normal, &mut out);
        check(&format!("closing {i}"), &out, &fs(get(c, "out")), 0);
    }
    for (i, c) in arr(get(&doc, "solve")).iter().enumerate() {
        let mut b = bodies(get(c, "bodies"));
        let rot = rotations(&b);
        let mut k = contacts(get(c, "contacts"));
        let (one, two) = along_of(get(c, "along"));
        let along = match (&one, &two) {
            (Some(a), _) => Along::One(a),
            (_, Some(a)) => Along::Two(a),
            _ => Along::World,
        };
        let vector = get(c, "vector").as_bool().unwrap();
        if vector {
            solve::solve_with::<true>(&mut b, &rot, &mut k, along, &mut s);
        } else {
            solve::solve_with::<false>(&mut b, &rot, &mut k, along, &mut s);
        }
        paths[vector as usize] += 1;
        let what = format!("solve {i} (vector {vector}, {} contacts)", k.len());
        check(&format!("{what}: speed"), &k.speed, &fs(get(c, "speed")), 0);
        check3(
            &format!("{what}: velocity"),
            &b.velocity,
            &v3s(get(c, "velocity")),
            0,
        );
        check3(&format!("{what}: spin"), &b.spin, &v3s(get(c, "spin")), 0);
    }
    for (i, c) in arr(get(&doc, "separate")).iter().enumerate() {
        let mut b = bodies(get(c, "bodies"));
        let rot = rotations(&b);
        let mut k = contacts(get(c, "contacts"));
        let (one, two) = along_of(get(c, "along"));
        let along = match (&one, &two) {
            (Some(a), _) => Along::One(a),
            (_, Some(a)) => Along::Two(a),
            _ => Along::World,
        };
        let vector = get(c, "vector").as_bool().unwrap();
        if vector {
            solve::separate_with::<true>(&mut b, &rot, &mut k, along, &mut s);
        } else {
            solve::separate_with::<false>(&mut b, &rot, &mut k, along, &mut s);
        }
        let what = format!("separate {i} (vector {vector}, {} contacts)", k.len());
        check(&format!("{what}: left"), &k.depth, &fs(get(c, "left")), 0);
        check3(
            &format!("{what}: position"),
            &b.position,
            &v3s(get(c, "position")),
            0,
        );
        check4(
            &format!("{what}: orientation"),
            &b.orientation,
            &q4s(get(c, "orientation")),
            0,
        );
    }
    assert!(paths[0] > 0 && paths[1] > 0);
}

#[test]
fn rolling_matches_python() {
    let doc = fixture!("roll.json");
    let mut s = RollScratch::default();
    let mut rolled = 0;
    for (i, c) in arr(get(&doc, "cases")).iter().enumerate() {
        let b = bodies(get(c, "bodies"));
        let k = contacts(get(c, "contacts"));
        let (mut up, mut pull) = (Vec::new(), Vec::new());
        roll::ups(&v3s(get(c, "gravity")), &mut up, &mut pull);
        check3(&format!("case {i}: up"), &up, &v3s(get(c, "up")), 0);
        check(&format!("case {i}: pull"), &pull, &fs(get(c, "pull")), 0);
        let (t1, t2): (Vec<_>, Vec<_>) = up.iter().map(|&u| roll::across(u)).unzip();
        check3(&format!("case {i}: t1"), &t1, &v3s(get(c, "t1")), 0);
        check3(&format!("case {i}: t2"), &t2, &v3s(get(c, "t2")), 0);
        let rolls: Vec<bool> = (0..b.len()).map(|r| roll::rolls_on(&b, r, up[r])).collect();
        assert_eq!(rolls, bools(get(c, "rolls_on")), "case {i}: rolls_on");
        let mut b1 = b.clone();
        roll::roll_resist(
            &mut b1,
            &k,
            800.0 * roll::ROLLING_RESISTANCE * (1.0 / 30.0),
            &mut s,
        );
        let r = get(c, "resist");
        check3(
            &format!("case {i}: resist velocity"),
            &b1.velocity,
            &v3s(get(r, "velocity")),
            0,
        );
        check3(
            &format!("case {i}: resist spin"),
            &b1.spin,
            &v3s(get(r, "spin")),
            0,
        );
        rolled += (b1.velocity != b.velocity) as usize;
        let mut b2 = b.clone();
        let slowing: Vec<f64> = pull
            .iter()
            .map(|p| p * (roll::ROLLING_RESISTANCE * (1.0 / 30.0)))
            .collect();
        roll::roll_resist_up(&mut b2, &k, &slowing, &up, &mut s);
        let r = get(c, "resist_up");
        check3(
            &format!("case {i}: resist_up velocity"),
            &b2.velocity,
            &v3s(get(r, "velocity")),
            0,
        );
        check3(
            &format!("case {i}: resist_up spin"),
            &b2.spin,
            &v3s(get(r, "spin")),
            0,
        );
    }
    assert!(rolled > 0, "nothing rolled");
}

#[test]
fn rest_and_settle_match_python() {
    let doc = fixture!("rest.json");
    let grid = grid_of(get(&doc, "brushes"));
    let mut s = RestScratch::default();
    let (mut slept, mut settled) = (0, 0);
    for (i, c) in arr(get(&doc, "rest")).iter().enumerate() {
        let mut b = bodies(get(c, "bodies"));
        let k = contacts(get(c, "contacts"));
        let rows: Vec<usize> = ints(get(c, "rows"))
            .into_iter()
            .map(|x| x as usize)
            .collect();
        let up = (!get(c, "up").is_null()).then(|| v3s(get(c, "up")));
        let pull = (!get(c, "pull").is_null()).then(|| fs(get(c, "pull")));
        let own = up.as_deref().zip(pull.as_deref());
        let awake_before = b.awake.clone();
        rest::rest(
            &mut b,
            &rows,
            Some(&k),
            1.0 / 30.0,
            Some(&grid),
            own,
            &mut s,
        );
        let out = get(c, "out");
        let ulps = if f(get(c, "asin_differs")) > 0.0 {
            4
        } else {
            0
        };
        let what = format!("rest {i}");
        check(
            &format!("{what}: still"),
            &b.still,
            &fs(get(out, "still")),
            0,
        );
        assert_eq!(b.awake, bools(get(out, "awake")), "{what}: awake");
        check3(
            &format!("{what}: velocity"),
            &b.velocity,
            &v3s(get(out, "velocity")),
            0,
        );
        check3(&format!("{what}: spin"), &b.spin, &v3s(get(out, "spin")), 0);
        check3(
            &format!("{what}: position"),
            &b.position,
            &v3s(get(out, "position")),
            ulps,
        );
        check4(
            &format!("{what}: orientation"),
            &b.orientation,
            &q4s(get(out, "orientation")),
            ulps,
        );
        slept += awake_before
            .iter()
            .zip(&b.awake)
            .filter(|(a, b)| **a && !**b)
            .count();
    }
    for (i, c) in arr(get(&doc, "on_still")).iter().enumerate() {
        let b = bodies(get(c, "bodies"));
        let k = contacts(get(c, "contacts"));
        let up = (!get(c, "up").is_null()).then(|| v3s(get(c, "up")));
        let mut sleep: Vec<usize> = ints(get(c, "sleep"))
            .into_iter()
            .map(|x| x as usize)
            .collect();
        rest::on_still(&b, &k, &mut sleep, up.as_deref(), &mut s);
        let want: Vec<usize> = ints(get(c, "out"))
            .into_iter()
            .map(|x| x as usize)
            .collect();
        assert_eq!(sleep, want, "on_still {i}");
    }
    for (i, c) in arr(get(&doc, "balanced")).iter().enumerate() {
        let b = bodies(get(c, "bodies"));
        let body: Vec<u32> = ints(get(c, "body")).into_iter().map(|x| x as u32).collect();
        let up = (!get(c, "up").is_null()).then(|| v3s(get(c, "up")));
        let (mut far, mut out) = (Vec::new(), Vec::new());
        rest::balanced(
            &b,
            &body,
            &v3s(get(c, "point")),
            up.as_deref(),
            &mut far,
            &mut out,
        );
        assert_eq!(out, bools(get(c, "out")), "balanced {i}");
    }
    for (i, c) in arr(get(&doc, "settle")).iter().enumerate() {
        let mut b = bodies(get(c, "bodies"));
        let rows: Vec<usize> = ints(get(c, "rows"))
            .into_iter()
            .map(|x| x as usize)
            .collect();
        for &r in &rows {
            b.awake[r] = false;
        }
        let up = (!get(c, "up").is_null()).then(|| v3s(get(c, "up")));
        let before = (b.position.clone(), b.orientation.clone());
        rest::settle(&mut b, Some(&grid), &rows, up.as_deref(), &mut s);
        let ulps = if f(get(c, "asin_differs")) > 0.0 {
            4
        } else {
            0
        };
        check3(
            &format!("settle {i}: position"),
            &b.position,
            &v3s(get(c, "position")),
            ulps,
        );
        check4(
            &format!("settle {i}: orientation"),
            &b.orientation,
            &q4s(get(c, "orientation")),
            ulps,
        );
        settled += (before.0 != b.position || before.1 != b.orientation) as usize;
    }
    assert!(slept > 0 && settled > 0, "slept {slept}, settled {settled}");
}
