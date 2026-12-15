//! Soma stepped, against the Python reference: whole Play sessions with
//! physics props, every body's state after each 60 Hz tick.
//!
//! `diff/python/emit_soma_step_fixtures.py` writes the scenario maps
//! (`diff/maps/soma_*.json`) and, per map (those and
//! `maps/gravity_test.json`), each body's centre, orientation, velocity,
//! spin and awake flag per tick (`diff/fixtures/soma_step/`). Compared here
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
    a.iter().zip(b.iter()).all(|(x, y)| x.to_bits() == y.to_bits() || (*x == 0.0 && *y == 0.0))
}

fn gap<const N: usize>(a: [f64; N], b: [f64; N]) -> f64 {
    a.iter().zip(b.iter()).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max)
}

/// The first divergence of one fixture: `None` when every tick is the same.
fn first_divergence(path: &std::path::Path) -> Option<String> {
    let root = workspace_root();
    let doc = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let level = doc.get("level").and_then(Value::as_str).unwrap();
    let mut world = load_world(&root.join("..").join(level)).unwrap();
    let mut session = PlaySession::start_in(&mut world, &root.join("..")).unwrap();
    let ticks = doc.get("ticks").and_then(Value::as_array).unwrap();
    for (t, tick) in ticks.iter().enumerate() {
        if t > 0 {
            session.step(&mut world, &TickInput::default());
        }
        let bodies = tick.as_array().unwrap();
        let soma = &session.props.soma;
        if soma.len() != bodies.len() {
            return Some(format!("{level}: tick {t}: {} bodies, Python {}", soma.len(), bodies.len()));
        }
        for (i, b) in bodies.iter().enumerate() {
            let thing = b.get("thing").and_then(Value::as_f64).unwrap() as i64;
            let row = session.props.things.get(i).and_then(|h| world.things.row(*h)).map_or(-1, |r| r as i64);
            if row != thing {
                return Some(format!("{level}: body {i} is thing {row}, Python {thing}"));
            }
            let x = arr::<3>(b.get("x").unwrap());
            let q = arr::<4>(b.get("q").unwrap());
            let v = arr::<3>(b.get("v").unwrap());
            let w = arr::<3>(b.get("w").unwrap());
            let awake = b.get("awake").and_then(Value::as_bool).unwrap();
            let fields = [
                ("x", same(soma.position[i], x), gap(soma.position[i], x)),
                ("q", same(soma.orientation[i], q), gap(soma.orientation[i], q)),
                ("v", same(soma.velocity[i], v), gap(soma.velocity[i], v)),
                ("w", same(soma.spin[i], w), gap(soma.spin[i], w)),
                ("awake", soma.awake[i] == awake, f64::from(u8::from(soma.awake[i] != awake))),
            ];
            if let Some((name, _, g)) = fields.iter().find(|f| !f.1) {
                return Some(format!(
                    "{level}: tick {t} body {i} {name} differs by {g:e} (x {:?} vs {:?}, awake {} vs {})",
                    soma.position[i], x, soma.awake[i], awake
                ));
            }
        }
    }
    None
}

#[test]
#[ignore = "Soma does not step yet: rigid.step is being ported"]
fn soma_steps_match_python() {
    let dir = workspace_root().join("diff/fixtures/soma_step");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no stepped soma fixtures (run diff/python/emit_soma_step_fixtures.py)");
        return;
    };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    let mut report = Vec::new();
    for f in &files {
        match first_divergence(f) {
            None => eprintln!("{}: same", f.display()),
            Some(d) => {
                eprintln!("{d}");
                report.push(d);
            }
        }
    }
    assert!(report.is_empty(), "{} of {} maps diverge:\n{}", report.len(), files.len(), report.join("\n"));
}
