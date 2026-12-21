//! The player meeting Soma bodies in Play, against the Python reference,
//! tick by tick.
//!
//! `diff/python/emit_soma_play_fixtures.py` plays the maps of
//! `emit_soma_player_fixtures.py` (`diff/maps/soma_player_*.json`: light
//! bodies walked and run into, a heavy one, one pinning and one crushing
//! the player against a wall, a raft stood on and ridden, a ball slid off,
//! held and carried bodies, a crowd, a wall-gravity volume) and its own
//! (`diff/maps/soma_play_*.json`: a turned heavy drum jumped onto, stood on
//! and walked off, a drum on its side walked into; a drum walked through
//! with the player's physics off and into with it on; a raft jumped onto
//! and ridden while it is knocked and spun; unarmed, a drum taken off a
//! shelf by the use key, carried and thrown by the fire button, a heavier
//! one taken and put down) with scripted keys (and use and fire) and ops,
//! and records after every tick the player (position, velocity, push
//! velocity, on the ground, what it stands on -- a body by its thing, a
//! brush by its index -- and its health) and every body (centre,
//! orientation, velocity, spin, awake) and what the player holds. The
//! session is replayed here through `fio_sim::PlaySession` and every value
//! compared bit for bit (a
//! zero's sign aside); the report names, per map, the first tick and value
//! where Rust leaves Python.

use fio_diff::{load_world, workspace_root};
use fio_json::Value;
use fio_math::Vec3;
use fio_physics::Ground;
use fio_sim::input::{Keys, TickInput};
use fio_sim::PlaySession;
use fio_world::World;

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

fn v3(v: Vec3) -> [f64; 3] {
    [v.x as f64, v.y as f64, v.z as f64]
}

fn opt_arr(v: Option<&Value>) -> Option<[f64; 3]> {
    v.filter(|v| v.as_array().is_some()).map(arr::<3>)
}

/// A tick's keys as the emitter writes them: held keys, plus `E` (the use
/// key, `set_use_key_pressed`) and `F` (the fire button as the tick takes
/// it, `queue_shot`).
fn keys_of(k: &str) -> TickInput {
    let mut keys = Keys::NONE;
    for c in k.chars() {
        keys = keys
            | match c {
                'W' => Keys::W,
                'S' => Keys::S,
                'A' => Keys::A,
                'D' => Keys::D,
                ' ' => Keys::SPACE,
                'R' => Keys::SHIFT,
                _ => Keys::NONE,
            };
    }
    TickInput {
        keys,
        use_key: k.contains('E'),
        shoot: k.contains('F'),
        ..Default::default()
    }
}

/// The handle of the map's thing `index`.
fn thing(world: &World, index: usize) -> fio_world::Handle {
    world.things.handle(index)
}

/// One scripted op, before its tick (`apply_ops` in the emitters).
fn apply_op(session: &mut PlaySession, world: &mut World, op: &Value) {
    let kind = op.get("op").and_then(Value::as_str).unwrap();
    match kind {
        "physics" => {
            session.player.physics_enabled = op.get("on").and_then(Value::as_bool).unwrap();
            return;
        }
        "place" => {
            let [x, y, z] = arr::<3>(op.get("at").unwrap());
            session.player.pos = Vec3::new(x as f32, y as f32, z as f32);
            session.player.velocity = Vec3::ZERO;
            return;
        }
        _ => {}
    }
    let h = thing(
        world,
        op.get("thing").and_then(Value::as_f64).unwrap() as usize,
    );
    if kind == "kinematic" {
        let on = op.get("on").and_then(Value::as_bool).unwrap();
        session.set_body_kinematic(world, h, on);
        return;
    }
    let row = session.props.row_of(h).expect("the op's thing has a body");
    let soma = &mut session.props.soma;
    match kind {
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
            if let Some(spin) = opt_arr(op.get("spin")) {
                soma.rows.spin[row] = spin;
            }
        }
        "wake" => soma.wake(row, None),
        other => panic!("unknown op {other}"),
    }
}

/// What the player stands on, as the fixture names it.
fn ground_of(session: &PlaySession, world: &World) -> Value {
    let named =
        |kind: &str, index: i64| Value::Array(vec![Value::Str(kind.into()), Value::Int(index)]);
    match session.player.ground_object {
        None => Value::Null,
        Some(Ground::Terrain) => Value::Array(vec![Value::Str("other".into())]),
        Some(g @ Ground::Body(_)) => {
            let row = session.props.soma.ground_row(Some(g));
            let index = row
                .and_then(|r| session.props.things.get(r))
                .and_then(|h| world.things.row(*h))
                .map_or(-1, |r| r as i64);
            named("body", index)
        }
        Some(Ground::Brush(h)) => named("brush", world.brushes.row(h).map_or(-1, |r| r as i64)),
    }
}

fn agree(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| agree(p, q))
        }
        (Value::Int(_) | Value::Float(_), Value::Int(_) | Value::Float(_)) => {
            a.as_f64() == b.as_f64()
        }
        _ => a == b,
    }
}

/// Tick `t`'s record against the session; the first difference.
fn compare(t: usize, rec: &Value, session: &PlaySession, world: &World) -> Option<String> {
    let want = rec.get("player").unwrap();
    let p = &session.player;
    for (name, have, py) in [
        ("pos", v3(p.pos), arr::<3>(want.get("pos").unwrap())),
        ("v", v3(p.velocity), arr::<3>(want.get("v").unwrap())),
    ] {
        if !same(have, py) {
            return Some(format!(
                "tick {t}: player {name} {have:?}, Python {py:?} (off by {:e})",
                gap(have, py)
            ));
        }
    }
    if let Some(pv) = opt_arr(want.get("pv")) {
        let have = v3(p.push_velocity);
        if !same(have, pv) {
            return Some(format!(
                "tick {t}: player push velocity {have:?}, Python {pv:?}"
            ));
        }
    }
    let on_ground = want.get("on_ground").and_then(Value::as_bool).unwrap();
    if p.on_ground != on_ground {
        return Some(format!(
            "tick {t}: player on the ground {}, Python {on_ground}",
            p.on_ground
        ));
    }
    let ground = ground_of(session, world);
    let py_ground = want.get("ground").unwrap();
    if !agree(&ground, py_ground) {
        return Some(format!(
            "tick {t}: player stands on {ground:?}, Python {py_ground:?}"
        ));
    }
    let health = want.get("health").and_then(Value::as_f64).unwrap();
    if session.player_health() != health {
        return Some(format!(
            "tick {t}: player health {}, Python {health}",
            session.player_health()
        ));
    }
    // What the player holds (`prop_runtime.held`), by its thing's index;
    // recorded by the fixtures that carry by the use key.
    if let Some(py_held) = rec.get("held") {
        let have = session
            .pickups
            .held_thing()
            .and_then(|h| world.things.row(h));
        let want = py_held.as_f64().map(|i| i as usize);
        if have != want {
            return Some(format!("tick {t}: holds thing {have:?}, Python {want:?}"));
        }
    }
    let bodies = rec.get("bodies").and_then(Value::as_array).unwrap();
    let soma = &session.props.soma;
    if soma.len() != bodies.len() {
        return Some(format!(
            "tick {t}: {} bodies, Python {}",
            soma.len(),
            bodies.len()
        ));
    }
    for (i, b) in bodies.iter().enumerate() {
        let index = b.get("thing").and_then(Value::as_f64).unwrap() as i64;
        let row = session
            .props
            .things
            .get(i)
            .and_then(|h| world.things.row(*h))
            .map_or(-1, |r| r as i64);
        if row != index {
            return Some(format!("tick {t}: body {i} is thing {row}, Python {index}"));
        }
        let x = arr::<3>(b.get("x").unwrap());
        let q = arr::<4>(b.get("q").unwrap());
        let v = arr::<3>(b.get("v").unwrap());
        let w = arr::<3>(b.get("w").unwrap());
        let awake = b.get("awake").and_then(Value::as_bool).unwrap();
        let r = &soma.rows;
        let fields = [
            ("x", same(r.position[i], x), gap(r.position[i], x)),
            ("q", same(r.orientation[i], q), gap(r.orientation[i], q)),
            ("v", same(r.velocity[i], v), gap(r.velocity[i], v)),
            ("w", same(r.spin[i], w), gap(r.spin[i], w)),
            (
                "awake",
                r.awake[i] == awake,
                f64::from(u8::from(r.awake[i] != awake)),
            ),
        ];
        if let Some((name, _, g)) = fields.iter().find(|f| !f.1) {
            return Some(format!(
                "tick {t}: body {i} {name} differs by {g:e} (x {:?} vs {x:?}, awake {} vs {awake})",
                r.position[i], r.awake[i]
            ));
        }
    }
    None
}

/// The first divergence of one fixture, and how many ticks the player
/// stood on a body.
fn first_divergence(path: &std::path::Path) -> (Option<String>, usize) {
    let root = workspace_root();
    let doc = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let level = doc.get("level").and_then(Value::as_str).unwrap();
    let mut world = load_world(&root.join("..").join(level)).unwrap();
    let mut session = PlaySession::start_in(&mut world, &root.join("..")).unwrap();
    let ticks = doc.get("ticks").and_then(Value::as_array).unwrap();
    let keys = doc.get("keys").and_then(Value::as_array).unwrap();
    let ops = doc.get("ops").and_then(Value::as_array).unwrap();
    let mut on_body = 0;
    for (t, rec) in ticks.iter().enumerate() {
        if t > 0 {
            // After the player's death the world keeps ticking in Rust
            // (owner rule, 2026-12-16) where Python's tick returns early:
            // the fixture is compared up to the death and no further.
            if session.monsters.combat.dead {
                eprintln!("{level}: compared to tick {}, where the player died (the world goes on in Rust: owner rule)", t - 1);
                return (None, on_body);
            }
            for op in ops[t - 1].as_array().unwrap() {
                apply_op(&mut session, &mut world, op);
            }
            let input = keys_of(keys[t - 1].as_str().unwrap());
            session.step(&mut world, &input);
            // `FioTestSession.step`: the monster AI every other tick.
            session.step_monster_ai(&mut world);
        }
        // `SOMA_PLAY_DEBUG=<map>:<from>:<to>` prints Rust's state over ticks.
        if let Ok(spec) = std::env::var("SOMA_PLAY_DEBUG") {
            let mut it = spec.split(':');
            let (name, a, b) = (
                it.next().unwrap(),
                it.next().unwrap().parse::<usize>().unwrap(),
                it.next().unwrap().parse::<usize>().unwrap(),
            );
            if level.contains(name) && (a..=b).contains(&t) {
                let p = &session.player;
                eprintln!(
                    "DBG {t} pos {:?} v {:?} pv {:?} on {} ground {:?} hp {} dead {} bodies {:?}",
                    v3(p.pos),
                    v3(p.velocity),
                    v3(p.push_velocity),
                    p.on_ground,
                    ground_of(&session, &world),
                    session.player_health(),
                    session.monsters.combat.dead,
                    (0..session.props.soma.len())
                        .map(|i| (
                            session.props.soma.rows.position[i],
                            session.props.soma.rows.velocity[i],
                            session.props.soma.rows.awake[i]
                        ))
                        .collect::<Vec<_>>()
                );
            }
        }
        if let Some(d) = compare(t, rec, &session, &world) {
            return (Some(format!("{level}: {d}")), on_body);
        }
        on_body += usize::from(matches!(
            session.player.ground_object,
            Some(Ground::Body(_))
        ));
    }
    (None, on_body)
}

/// The maps that still leave Python, and why. Each is reported; every
/// other map must be the same bit for bit.
/// (`soma_player_crowd` is the same for all 380 ticks when Python's
/// `_standing_meshes` is switched off for the emitter, checked by hand:
/// what differs is books meeting books, not the player.)
const KNOWN: &[(&str, &str)] = &[(
    "soma_player_crowd",
    "Mesh bodies standing as placed (Soma._standing_meshes: the books) are not ported; they meet bodies as their box",
)];

#[test]
#[cfg_attr(
    not(feature = "platform-libm"),
    ignore = "bit-exact to glibc's rounding: run with --features fio-diff/platform-libm on Linux"
)]
fn the_player_meets_bodies_as_python() {
    // `SOMA_PLAY_DIR` reads fixtures emitted elsewhere (a probe's).
    let dir = std::env::var_os("SOMA_PLAY_DIR").map_or_else(
        || workspace_root().join("diff/fixtures/soma_play"),
        std::path::PathBuf::from,
    );
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no soma Play fixtures (run diff/python/emit_soma_play_fixtures.py)");
        return;
    };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    assert!(!files.is_empty());
    let mut report = Vec::new();
    for f in &files {
        let stem = f
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        match first_divergence(f) {
            (None, on_body) => eprintln!("{stem}: same ({on_body} ticks on a body)"),
            (Some(d), _) => match KNOWN.iter().find(|(name, _)| *name == stem) {
                Some((_, why)) => eprintln!("known ({why}): {d}"),
                None => {
                    eprintln!("{d}");
                    report.push(d);
                }
            },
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
