//! Soma stepped, against the Python reference: whole Play sessions with
//! physics props, every body's state after each 60 Hz tick. A fixture with
//! `ops` (`soma_hold`) also feeds Soma.hold / let_go / impulse before the
//! ticks they are listed at.
//!
//! `diff/python/emit_soma_step_fixtures.py` writes the scenario maps
//! (`tests/diff/maps/soma_*.json`) and, per map (those, `maps/gravity_test.json`
//! and `maps/physics_test.json`, whose crates are brushes made
//! prop_physics), each body's centre, orientation, velocity,
//! spin and awake flag per tick (`tests/diff/fixtures/soma_step/`). Compared here
//! bit for bit; the report names, per map, the first tick and body where
//! Rust leaves Python, and how far apart they are then.

use fio_diff::{load_world, workspace_root};
use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::PlaySession;

fn arr<const N: usize>(v: &Value) -> [f64; N] {
    let a = v.as_array().unwrap();
    std::array::from_fn(|k| a[k].as_f64().unwrap())
}

fn same<const N: usize>(a: [f64; N], b: [f64; N]) -> bool {
    a.iter()
        .zip(b.iter())
        .all(|(x, y)| x.to_bits() == y.to_bits() || (*x == 0.0 && *y == 0.0))
}

fn gap<const N: usize>(a: [f64; N], b: [f64; N]) -> f64 {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

fn opt_arr(v: Option<&Value>) -> Option<[f64; 3]> {
    v.filter(|v| v.as_array().is_some()).map(arr::<3>)
}

/// One scripted op (`soma_hold`): Soma.hold / let_go / impulse on the
/// body of the map's thing `thing`.
fn apply_op(session: &mut PlaySession, world: &fio_world::World, op: &Value) {
    let thing = op.get("thing").and_then(Value::as_f64).unwrap() as usize;
    let row = session
        .props
        .things
        .iter()
        .position(|h| world.things.row(*h) == Some(thing))
        .expect("the op's thing has a body");
    let soma = &mut session.props.soma;
    match op.get("op").and_then(Value::as_str).unwrap() {
        "hold" => {
            let at = arr::<3>(op.get("at").unwrap());
            let turn = op.get("turn").and_then(Value::as_f64).unwrap();
            soma.hold(row, at, turn);
        }
        "let_go" => soma.let_go(row, opt_arr(op.get("v"))),
        "impulse" => {
            soma.impulse(
                row,
                arr::<3>(op.get("j").unwrap()),
                opt_arr(op.get("point")),
            );
        }
        other => panic!("unknown op {other}"),
    }
}

/// The first divergence of one fixture: `None` when every tick is the same.
fn first_divergence(path: &std::path::Path, only_brushes: bool) -> Option<String> {
    let root = workspace_root();
    let doc = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let level = doc.get("level").and_then(Value::as_str).unwrap();
    let mut world = load_world(&root.join(level)).unwrap();
    let mut session = PlaySession::start_in(&mut world, &root).unwrap();
    let ticks = doc.get("ticks").and_then(Value::as_array).unwrap();
    let ops = doc.get("ops").and_then(Value::as_array);
    // `FioTestSession.step(1)` runs the monster AI after each tick (every
    // other tick, two ticks' time): gravity_test's Flyer is placed by it.
    let mut frame = fio_sim::publish::Frame::default();
    for (t, tick) in ticks.iter().enumerate() {
        if t > 0 {
            if let Some(now) = ops.and_then(|o| o.get(t - 1)).and_then(Value::as_array) {
                for op in now {
                    apply_op(&mut session, &world, op);
                }
            }
            session.step(&mut world, &TickInput::default());
            PlaySession::publish(&world, Some(&session), &mut frame);
            session.step_monster_ai(&mut world);
        }
        let bodies = tick.as_array().unwrap();
        let soma = &session.props.soma;
        if soma.len() != bodies.len() {
            return Some(format!(
                "{level}: tick {t}: {} bodies, Python {}",
                soma.len(),
                bodies.len()
            ));
        }
        for (i, b) in bodies.iter().enumerate() {
            let thing = b.get("thing").and_then(Value::as_f64).unwrap() as i64;
            let row = session
                .props
                .things
                .get(i)
                .and_then(|h| world.things.row(*h))
                .map_or(-1, |r| r as i64);
            if row != thing {
                return Some(format!("{level}: body {i} is thing {row}, Python {thing}"));
            }
            // A brush made prop_physics: the brush it stands for.
            let brush = b
                .get("brush")
                .and_then(Value::as_f64)
                .map_or(-1, |v| v as i64);
            let row = session
                .props
                .brushes
                .get(i)
                .copied()
                .flatten()
                .and_then(|h| world.brushes.row(h))
                .map_or(-1, |r| r as i64);
            if row != brush {
                return Some(format!("{level}: body {i} is brush {row}, Python {brush}"));
            }
            if only_brushes && brush < 0 {
                continue;
            }
            let x = arr::<3>(b.get("x").unwrap());
            let q = arr::<4>(b.get("q").unwrap());
            let v = arr::<3>(b.get("v").unwrap());
            let w = arr::<3>(b.get("w").unwrap());
            let awake = b.get("awake").and_then(Value::as_bool).unwrap();
            let fields = [
                (
                    "x",
                    same(soma.rows.position[i], x),
                    gap(soma.rows.position[i], x),
                ),
                (
                    "q",
                    same(soma.rows.orientation[i], q),
                    gap(soma.rows.orientation[i], q),
                ),
                (
                    "v",
                    same(soma.rows.velocity[i], v),
                    gap(soma.rows.velocity[i], v),
                ),
                ("w", same(soma.rows.spin[i], w), gap(soma.rows.spin[i], w)),
                (
                    "awake",
                    soma.rows.awake[i] == awake,
                    f64::from(u8::from(soma.rows.awake[i] != awake)),
                ),
            ];
            if let Some((name, _, g)) = fields.iter().find(|f| !f.1) {
                return Some(format!(
                    "{level}: tick {t} body {i} {name} differs by {g:e} (x {:?} vs {:?}, awake {} vs {})",
                    soma.rows.position[i], x, soma.rows.awake[i], awake
                ));
            }
        }
    }
    None
}

/// The scenes that still leave Python, and why. Each is reported; every
/// other scene must be the same bit for bit. None now: gravity_test, whose
/// Flyer (under the chamber's up gravity) meets Drum_3 and the brush
/// Crate_1, matches since the monster AI is stepped as Python's session
/// steps it and monster gravity is ported (`fio_ai::gravity`).
const KNOWN: &[(&str, &str)] = &[];

#[test]
#[cfg_attr(
    not(feature = "platform-libm"),
    ignore = "bit-exact to glibc's rounding: run with --features fio-diff/platform-libm on Linux"
)]
fn soma_steps_match_python() {
    let dir = workspace_root().join("tests/diff/fixtures/soma_step");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no stepped soma fixtures (run diff/python/emit_soma_step_fixtures.py)");
        return;
    };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    let mut report = Vec::new();
    for f in &files {
        match first_divergence(f, false) {
            None => eprintln!("{}: same", f.display()),
            Some(d) => {
                let stem = f.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                match KNOWN.iter().find(|(name, _)| *name == stem) {
                    Some((_, why)) => eprintln!("known ({why}): {d}"),
                    None => {
                        eprintln!("{d}");
                        report.push(d);
                    }
                }
            }
        }
    }
    assert!(
        report.is_empty(),
        "{} of {} maps diverge:\n{}",
        report.len(),
        files.len(),
        report.join("\n")
    );
}

/// The brushes made prop_physics alone (`brush_body.py`), on every scene
/// not in `KNOWN`: each such body's state after every tick, bit for bit.
#[test]
fn brush_bodies_match_python() {
    let dir = workspace_root().join("tests/diff/fixtures/soma_step");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no stepped soma fixtures (run diff/python/emit_soma_step_fixtures.py)");
        return;
    };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    let report: Vec<String> = files
        .iter()
        .filter(|f| {
            let stem = f.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            !KNOWN.iter().any(|(name, _)| *name == stem)
        })
        .filter_map(|f| first_divergence(f, true))
        .collect();
    assert!(
        report.is_empty(),
        "brush bodies diverge:\n{}",
        report.join("\n")
    );
}
