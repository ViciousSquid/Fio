//! Monsters at work, against the Python reference over whole Play sessions:
//! seeing, shooting and walking through open portal pairs
//! (`engine/portal_sight.py`, `engine/monster_ai.py`), crossfire and
//! infighting, flyers, knockback, a cutscene's actors and fights
//! (`engine/cutscene_runtime.py`).
//!
//! `diff/python/emit_monster_play_fixtures.py` writes the scenario maps and,
//! per map (`diff/fixtures/monster_play/<map>.json`), what every monster,
//! projectile and the player are after each tick, the portals' plugin
//! events, and the `ops` fed before each tick. Compared bit for bit
//! (`-0.0 == 0.0`; headings to their last place unless built with
//! `platform-libm`, whose rounding the fixtures have); the report names the first tick where Rust leaves
//! Python.

use fio_diff::{load_world, workspace_root};
use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::plugin_events::{
    PluginEvent, PORTAL_EXIT_PUSH, PORTAL_MONSTER_TRANSIT, PORTAL_TRANSIT,
};
use fio_sim::PlaySession;
use fio_world::{Handle, World};

fn num(v: &Value) -> f64 {
    v.as_f64()
        .or_else(|| v.as_bool().map(|b| b as i64 as f64))
        .unwrap_or(f64::NAN)
}

fn get<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or_else(|| panic!("no {key}"))
}

fn nums(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(num).collect()
}

fn same(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.to_bits() == y.to_bits() || x == y || (x.is_nan() && y.is_nan()))
}

fn named(world: &World, name: &str) -> Handle {
    let t = &world.things;
    let row = (0..t.len())
        .find(|&r| t.props[r].get("name").and_then(Value::as_str) == Some(name))
        .unwrap_or_else(|| panic!("no {name}"));
    t.handle(row)
}

fn apply(session: &mut PlaySession, world: &mut World, ops: &Value) {
    for op in ops.as_array().unwrap() {
        let op = op.as_array().unwrap();
        let text = |i: usize| op[i].as_str().unwrap();
        match text(0) {
            "input" => session.fire_input(world, text(1), text(2), text(3)),
            "knock" => {
                let m = named(world, text(1));
                session
                    .monsters
                    .ai
                    .knock_back(m, num(&op[2]), num(&op[3]), num(&op[4]));
            }
            "notarget" => session.players.vitals.notarget = op[1].as_bool().unwrap(),
            "set" => {
                let m = named(world, text(1));
                world.set_thing_property(m, text(2), op[3].clone());
            }
            "heal" => session.players.vitals.health = num(&op[1]),
            other => panic!("op {other}"),
        }
    }
}

/// What a cutscene does to the world, as the emitter's `scene`.
fn scene(world: &World, session: &PlaySession) -> Vec<(&'static str, Value)> {
    let t = &world.things;
    let rows = || 0..t.len();
    let floats = |v: &[f64]| Value::Array(v.iter().map(|x| Value::Float(*x)).collect());
    let disabled = rows()
        .filter(|&r| t.props[r].get("disabled").is_some_and(Value::truthy))
        .map(|r| Value::Int(r as i64));
    let marks = rows().filter(|&r| &*t.kind[r] == "monster").map(|r| {
        let mark = t.props[r].get("target_name").and_then(Value::as_str);
        Value::Str(mark.unwrap_or("").into())
    });
    let camera = session.cutscene.state.as_ref().map_or(vec![], |c| {
        let mut v = c.cam_pos.unwrap().to_vec();
        v.extend([c.cam_angle, c.cam_pitch, c.fov].map(Option::unwrap));
        v
    });
    vec![
        ("things", floats(&[t.len() as f64])),
        ("disabled", Value::Array(disabled.collect())),
        ("marks", Value::Array(marks.collect())),
        ("camera", floats(&camera)),
    ]
}

/// The first place `tick` differs from the session, `None` where the same.
fn differs(
    world: &World,
    session: &PlaySession,
    events: &[PluginEvent],
    columns: &[&str],
    actors: &[&str],
    tick: &Value,
) -> Option<String> {
    let ai = &session.monsters.ai;
    for m in get(tick, "monsters").as_array().unwrap() {
        let m = m.as_array().unwrap();
        let thing = num(&m[0]) as usize;
        let p = &world.things.props[thing];
        let h = world.things.handle(thing);
        let name = p.get("name").and_then(Value::as_str).unwrap_or("?");
        // A cutscene's actor: Python never turns one (see the emitter).
        let actor = p
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| actors.contains(&id));
        let prop = |k: &str| p.get(k).map_or(f64::NAN, num);
        let flag = |k: &str| p.get(k).is_some_and(Value::truthy) as i64 as f64;
        let st = ai.states.get(&h);
        let row = ai.table.row_of.get(&h).copied();
        let [x, y, z] = world.things.pos[thing].to_array();
        // `COLUMNS` of the emitter, less `thing` and `detour`.
        let ours: [f64; 15] = [
            x,
            y,
            z,
            p.get("angle").map_or(0.0, num),
            prop("health"),
            flag("dead"),
            flag("awake"),
            flag("is_shooting"),
            flag("_aggro_target"),
            prop("alert_icon"),
            st.map_or(f64::NAN, |s| s.shoot_timer),
            st.map_or(0.0, |s| s.patrol_chain_idx as f64),
            st.map_or(0.0, |s| s.patrol_blocked_count as f64),
            row.map_or(-1.0, |r| ai.table.portal_via[r] as f64),
            row.map_or(-2.0, |r| ai.table.target[r] as f64),
        ];
        for (i, &v) in ours.iter().enumerate() {
            if actor && i == 3 {
                continue;
            }
            let want = num(&m[i + 1]);
            // Python's `atan2` is glibc's, ours `fio_math::det`'s: without
            // `platform-libm` a heading may differ in its last place.
            let turn = cfg!(not(feature = "platform-libm")) && i == 3;
            if !same(&[v], &[want]) && !(turn && (v - want).abs() < 1e-9) {
                return Some(format!("{name}: {} {v:?}, Python {want:?}", columns[i + 1]));
            }
        }
        let detour = st.map_or("", |s| s.detour_node.as_str());
        let want = m[16].as_str().unwrap();
        if detour != want {
            return Some(format!("{name}: detour {detour:?}, Python {want:?}"));
        }
    }
    if let Some(want) = tick.get("scene") {
        let ours = scene(world, session);
        for (key, v) in ours {
            let (v, w) = (v.as_array().unwrap(), get(want, key).as_array().unwrap());
            let same = v.len() == w.len()
                && v.iter().zip(w).all(|(a, b)| match a {
                    Value::Str(_) => a == b,
                    _ => {
                        let (a, b) = (num(a), num(b));
                        // The camera's look-at angles are `atan2` / `asin`.
                        a == b || (cfg!(not(feature = "platform-libm")) && (a - b).abs() < 1e-9)
                    }
                });
            if !same {
                return Some(format!("scene {key}: {v:?}, Python {w:?}"));
            }
        }
    }
    let shots = &session.monsters.combat.projectiles;
    let want = get(tick, "shots").as_array().unwrap();
    if shots.len() != want.len() {
        return Some(format!("{} shots, Python {}", shots.len(), want.len()));
    }
    for (i, w) in want.iter().enumerate() {
        let (p, v) = (shots.pos[i], shots.vel[i]);
        let ours = [
            p[0],
            p[1],
            p[2],
            v[0],
            v[1],
            v[2],
            shots.damage[i],
            shots.lifetime[i],
        ]
        .map(f64::from);
        if !same(&ours, &nums(w)) {
            return Some(format!("shot {i}: {ours:?}, Python {:?}", nums(w)));
        }
    }
    let p = session.players.body.pos;
    let combat = &session.monsters.combat;
    let ours = [
        p.x as f64,
        p.y as f64,
        p.z as f64,
        combat.health,
        combat.dead as i64 as f64,
        ai.portal_route_checks as f64,
    ];
    let mut theirs = nums(get(tick, "player"));
    theirs.extend([
        num(get(tick, "health")),
        num(get(tick, "dead")),
        num(get(tick, "routes")),
    ]);
    if !same(&ours, &theirs) {
        return Some(format!(
            "player, health, dead, routes {ours:?}, Python {theirs:?}"
        ));
    }
    let row = |h: &Handle| world.things.row(*h).map_or(-1, |r| r as i64);
    let ours: Vec<String> = events
        .iter()
        .map(|e| {
            let of = match e {
                PluginEvent::PortalMonsterTransit {
                    monster,
                    portal_from,
                    portal_to,
                } => vec![monster, portal_from, portal_to],
                PluginEvent::PortalTransit {
                    portal_from,
                    portal_to,
                } => vec![portal_from, portal_to],
                PluginEvent::PortalExitPush {
                    monster, portal, ..
                } => vec![monster, portal],
                _ => vec![],
            };
            format!(
                "{} {:?}",
                e.name(),
                of.into_iter().map(row).collect::<Vec<_>>()
            )
        })
        .collect();
    let theirs: Vec<String> = get(tick, "events")
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let e = e.as_array().unwrap();
            let of: Vec<i64> = e[1..].iter().map(|v| num(v) as i64).collect();
            format!("{} {of:?}", e[0].as_str().unwrap())
        })
        .collect();
    (ours != theirs).then(|| format!("events {ours:?}, Python {theirs:?}"))
}

/// The first divergence of one fixture: `None` when every tick is the same.
fn first_divergence(path: &std::path::Path) -> Option<String> {
    let root = workspace_root();
    let doc = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let level = get(&doc, "level").as_str().unwrap();
    let mut world = load_world(&root.join("..").join(level)).unwrap();
    // Python's project folder: the repository, unless the scene names one.
    let project = root
        .join("..")
        .join(doc.get("root").and_then(Value::as_str).unwrap_or(""));
    let mut session = PlaySession::start_in(&mut world, &project).unwrap();
    let actors: Vec<&str> = doc
        .get("actors")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    for e in [PORTAL_TRANSIT, PORTAL_EXIT_PUSH, PORTAL_MONSTER_TRANSIT] {
        session.plugin_events.listen(e);
    }
    let ops = get(&doc, "ops").as_array().unwrap();
    let columns = get(&doc, "columns").as_array().unwrap();
    let columns: Vec<&str> = columns.iter().map(|c| c.as_str().unwrap()).collect();
    let mut frame = fio_sim::publish::Frame::default();
    let mut found = None;
    for (t, tick) in get(&doc, "ticks").as_array().unwrap().iter().enumerate() {
        if t > 0 {
            apply(&mut session, &mut world, &ops[t - 1]);
            session.step(&mut world, &TickInput::default());
            PlaySession::publish(&world, Some(&session), &mut frame);
            session.step_monster_ai(&mut world);
        }
        let events: Vec<PluginEvent> = session.plugin_events.drain().collect();
        if let Some(d) = differs(&world, &session, &events, &columns, &actors, tick) {
            found = Some(format!("{level}: tick {t}: {d}"));
            break;
        }
    }
    session.stop(&mut world);
    found
}

#[test]
fn monsters_play_as_python() {
    let dir = workspace_root().join("diff/fixtures/monster_play");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no fixtures (run diff/python/emit_monster_play_fixtures.py)");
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
