//! Monsters meet Soma bodies, against the Python reference: whole Play
//! sessions in which bodies fall on, roll into and are pushed by monsters
//! (`engine/monster_physics.py::MonsterPhysics.after_step`, run right after
//! each Soma step), and a shot's jolt (`LogicCombat._jolt`: an impulse of
//! `SHOT_PUSH` per point of damage) sets a body going.
//!
//! `diff/python/emit_monster_physics_fixtures.py` writes the scenario maps
//! (`diff/maps/monster_bodies*.json`) and, per map, after each tick (as
//! `FioTestSession.step` runs it: the logic tick, then the monster AI every
//! other tick): every body's centre, orientation, velocity, spin and awake
//! flag, every monster's position, health, `dead` and `awake`, and the
//! pass's counters; the ops (impulses, the player's blame) fed to Soma
//! before each tick. Compared bit for bit; the report names the first tick
//! where Rust leaves Python.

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

fn opt_arr(v: Option<&Value>) -> Option<[f64; 3]> {
    v.filter(|v| v.as_array().is_some()).map(arr::<3>)
}

fn truthy(v: Option<&Value>) -> bool {
    v.is_some_and(Value::truthy)
}

/// One scripted op: Soma.impulse / blame_player on the body of the map's
/// thing `thing`.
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
        "impulse" => {
            soma.impulse(row, arr::<3>(op.get("j").unwrap()), opt_arr(op.get("point")));
        }
        "blame" => soma.blame_player(row),
        other => panic!("unknown op {other}"),
    }
}

/// The first divergence of one fixture: `None` when every tick is the same.
fn first_divergence(path: &std::path::Path) -> Option<String> {
    let root = workspace_root();
    let doc = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let level = doc.get("level").and_then(Value::as_str).unwrap();
    let mut world = load_world(&root.join("..").join(level)).unwrap();
    let mut session = PlaySession::start_in(&mut world, &root.join("..")).unwrap();
    let ticks = doc.get("ticks").and_then(Value::as_array).unwrap();
    let ops = doc.get("ops").and_then(Value::as_array);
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
        let bodies = tick.get("bodies").and_then(Value::as_array).unwrap();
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
                ("x", same(soma.rows.position[i], x), gap(soma.rows.position[i], x)),
                ("q", same(soma.rows.orientation[i], q), gap(soma.rows.orientation[i], q)),
                ("v", same(soma.rows.velocity[i], v), gap(soma.rows.velocity[i], v)),
                ("w", same(soma.rows.spin[i], w), gap(soma.rows.spin[i], w)),
                ("awake", soma.rows.awake[i] == awake, f64::from(u8::from(soma.rows.awake[i] != awake))),
            ];
            if let Some((name, _, g)) = fields.iter().find(|f| !f.1) {
                return Some(format!(
                    "{level}: tick {t} body {i} (thing {thing}) {name} differs by {g:e} (x {:?} vs {:?}, v {:?} vs {:?}, awake {} vs {})",
                    soma.rows.position[i], x, soma.rows.velocity[i], v, soma.rows.awake[i], awake
                ));
            }
        }
        for m in tick.get("monsters").and_then(Value::as_array).unwrap() {
            let thing = m.get("thing").and_then(Value::as_f64).unwrap() as usize;
            let pos = arr::<3>(m.get("pos").unwrap());
            let health = m.get("health").and_then(Value::as_f64);
            let dead = m.get("dead").and_then(Value::as_bool).unwrap();
            let awake = m.get("awake").and_then(Value::as_bool).unwrap();
            let p = &world.things.props[thing];
            let at = world.things.pos[thing].to_array();
            let ours = p.get("health").and_then(Value::as_f64);
            let name = p.get("name").and_then(Value::as_str).unwrap_or("?");
            let (our_dead, our_awake) = (truthy(p.get("dead")), truthy(p.get("awake")));
            if !same(at, pos) || ours != health || our_dead != dead || our_awake != awake {
                return Some(format!(
                    "{level}: tick {t} monster {name} (thing {thing}): pos {at:?} vs {pos:?}, health {ours:?} vs {health:?}, dead {our_dead} vs {dead}, awake {our_awake} vs {awake}"
                ));
            }
        }
        let passes = tick.get("passes").and_then(Value::as_f64).unwrap() as u64;
        let pairs = tick.get("pairs_met").and_then(Value::as_f64).unwrap() as u64;
        if (session.meet.passes, session.meet.pairs_met) != (passes, pairs) {
            return Some(format!(
                "{level}: tick {t}: passes {} pairs {}, Python {passes} {pairs}",
                session.meet.passes, session.meet.pairs_met
            ));
        }
    }
    session.stop(&mut world);
    None
}

#[test]
fn monsters_meet_bodies_as_python() {
    let dir = workspace_root().join("diff/fixtures/monster_physics");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no monster physics fixtures (run diff/python/emit_monster_physics_fixtures.py)");
        return;
    };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    assert!(!files.is_empty());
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
