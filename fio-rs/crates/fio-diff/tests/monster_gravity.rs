//! Monsters and physics bodies in gravity volumes, against the Python
//! reference: whole Play sessions (`engine/monster_gravity.py` --
//! `MonsterGravity.select`, `update_row`, `fall`, the per-monster tick with
//! `current` naming the row -- and Soma's own gravity per body).
//!
//! `diff/python/emit_monster_gravity_fixtures.py` writes the scenario maps
//! (`diff/maps/monster_gravity*.json`) and, per map, after each tick (as
//! `FioTestSession.step` runs it: the logic tick, then the monster AI every
//! other tick): every monster's position, health, `dead`, `_sprite_up` and
//! gravity row (`g_active`, `g_axis`, `g_volume`, `g_vel`), every body's
//! centre and velocity; the I/O inputs delivered to the volumes before each
//! tick. Compared bit for bit (`-0.0 == 0.0`); the report names the first
//! tick where Rust leaves Python.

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

fn num(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64)
}

/// The I/O inputs of one tick, delivered to the named volumes as the
/// console does.
fn deliver(session: &mut PlaySession, world: &mut fio_world::World, ops: &Value) {
    for op in ops.as_array().unwrap() {
        let op = op.as_array().unwrap();
        let (name, input, param) = (
            op[0].as_str().unwrap(),
            op[1].as_str().unwrap(),
            op[2].as_str().unwrap(),
        );
        session.fire_input(world, name, input, param);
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
    let ops = doc.get("ops").and_then(Value::as_array).unwrap();
    let mut frame = fio_sim::publish::Frame::default();
    for (t, tick) in ticks.iter().enumerate() {
        if t > 0 {
            deliver(&mut session, &mut world, &ops[t - 1]);
            session.step(&mut world, &TickInput::default());
            PlaySession::publish(&world, Some(&session), &mut frame);
            session.step_monster_ai(&mut world);
        }
        let bodies = tick.get("bodies").and_then(Value::as_array).unwrap();
        let soma = &session.props.soma;
        if soma.len() != bodies.len() {
            return Some(format!(
                "{level}: tick {t}: {} bodies, Python {}",
                soma.len(),
                bodies.len()
            ));
        }
        for (i, b) in bodies.iter().enumerate() {
            let x = arr::<3>(b.get("x").unwrap());
            let v = arr::<3>(b.get("v").unwrap());
            let (ox, ov) = (soma.rows.position[i], soma.rows.velocity[i]);
            if !same(ox, x) || !same(ov, v) {
                return Some(format!(
                    "{level}: tick {t} body {i}: x {ox:?} vs {x:?} (by {:e}), v {ov:?} vs {v:?} (by {:e})",
                    gap(ox, x),
                    gap(ov, v)
                ));
            }
        }
        let table = &session.monsters.ai.table;
        for m in tick.get("monsters").and_then(Value::as_array).unwrap() {
            let thing = m.get("thing").and_then(Value::as_f64).unwrap() as usize;
            let pos = arr::<3>(m.get("pos").unwrap());
            let health = num(m.get("health"));
            let dead = m.get("dead").and_then(Value::as_bool).unwrap();
            let up = num(m.get("sprite_up"));
            let p = &world.things.props[thing];
            let at = world.things.pos[thing].to_array();
            let ours = num(p.get("health"));
            let name = p
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("?")
                .to_string();
            let our_dead = p.get("dead").is_some_and(Value::truthy);
            let our_up = num(p.get("_sprite_up"));
            if !same(at, pos) || ours != health || our_dead != dead || our_up != up {
                return Some(format!(
                    "{level}: tick {t} monster {name} (thing {thing}): pos {at:?} vs {pos:?} (by {:e}), health {ours:?} vs {health:?}, dead {our_dead} vs {dead}, up {our_up:?} vs {up:?}",
                    gap(at, pos)
                ));
            }
            let Some(g) = m.get("g").filter(|g| g.as_object().is_some()) else {
                continue;
            };
            let h = world.things.handle(thing);
            let Some(&row) = table.row_of.get(&h) else {
                return Some(format!("{level}: tick {t} monster {name}: no table row"));
            };
            let ours = table.g[row];
            let active = g.get("active").and_then(Value::as_bool).unwrap();
            let axis = num(g.get("axis")).unwrap() as u8;
            let volume = num(g.get("volume")).unwrap() as i32;
            let vel = arr::<3>(g.get("vel").unwrap());
            if ours.active != active
                || ours.axis != axis
                || ours.volume != volume
                || !same(ours.vel, vel)
            {
                return Some(format!(
                    "{level}: tick {t} monster {name}: g active {} axis {} volume {} vel {:?}, Python {active} {axis} {volume} {vel:?}",
                    ours.active, ours.axis, ours.volume, ours.vel
                ));
            }
        }
    }
    session.stop(&mut world);
    None
}

#[test]
fn monsters_and_bodies_in_gravity_volumes_as_python() {
    let dir = workspace_root().join("diff/fixtures/monster_gravity");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no monster gravity fixtures (run diff/python/emit_monster_gravity_fixtures.py)");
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
    assert!(
        report.is_empty(),
        "{} of {} maps diverge:\n{}",
        report.len(),
        files.len(),
        report.join("\n")
    );
}
