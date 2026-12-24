//! Every class of object x every input, against Python: the fixtures of
//! `fio-rs/diff/python/emit_io_table_fixtures.py` (which says what a case
//! is) played by [`PlaySession`]. After each input: every output fired
//! since the one before, in order and at its tick, every changed value of
//! every object, the queue, the gates, the doors, movers and cinematic
//! camera, the console commands and level changes.
//!
//! `FIO_IO_TABLE=<prefix>` plays only the cases whose name starts so.

use std::collections::BTreeMap;

use fio_diff::{load_world_doc, workspace_root};
use fio_json::{Map, Value};
use fio_sim::input::{Keys, TickInput};
use fio_sim::PlaySession;
use fio_world::{ObjectRef, World};

fn get<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or_else(|| panic!("no {key}"))
}

fn list(v: &Value) -> &[Value] {
    v.as_array().expect("a list")
}

fn s(v: &str) -> Value {
    Value::Str(v.into())
}

fn floats(v: &[f64]) -> Value {
    Value::Array(v.iter().map(|x| Value::Float(*x)).collect())
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Int(i) => Some(*i as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

/// The same value, the same type (1 is not 1.0: a save would tell), floats
/// within `near`.
fn same(a: &Value, b: &Value, near: f64) -> bool {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => {
            x == y || (x.is_nan() && y.is_nan()) || (x - y).abs() <= near
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y, near))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| same(v, w, near)))
        }
        _ => a == b,
    }
}

fn text(v: &Value) -> String {
    fio_json::dumps_compact(v)
}

type Snapshot = BTreeMap<String, BTreeMap<String, Value>>;

/// The records as Python's emitter reads them, and the spawned things.
fn snapshot(world: &World, session: &PlaySession) -> (Snapshot, Vec<Value>) {
    let index = session.entity_index();
    let mut out = Snapshot::new();
    let mut new = Vec::new();
    for r in 0..world.brushes.records.len() {
        let p = &world.brushes.records[r];
        let id = p
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        out.insert(
            id,
            p.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
        );
    }
    for r in 0..world.things.props.len() {
        let p = &world.things.props[r];
        let id = p
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let pos = world.things.pos[r].to_array();
        if id.len() > 30 {
            let mut m = Map::new();
            for (k, v) in p.iter() {
                if !matches!(k.as_ref(), "id" | "name") {
                    m.insert(k, v.clone());
                }
            }
            new.push(Value::Array(vec![
                s(&world.things.kind[r]),
                floats(&pos),
                Value::Object(m),
            ]));
            continue;
        }
        let mut entry: BTreeMap<String, Value> =
            p.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
        entry.insert("*pos".into(), floats(&pos));
        if let Some(d) = index
            .lookup(ObjectRef::Thing(world.things.handle(r)))
            .and_then(|e| index.logic_data(e))
        {
            entry.insert("*data".into(), data(d));
        }
        out.insert(id, entry);
    }
    (out, new)
}

fn data(d: &fio_logic::StateMap) -> Value {
    let mut m = Map::new();
    for (k, v) in d.iter() {
        m.insert(k, v.to_json());
    }
    Value::Object(m)
}

/// Python's `extra` of the emitter.
fn beside(world: &World, session: &PlaySession, commands: &[Value], levels: &[Value]) -> Map {
    let index = session.entity_index();
    let mut out = Map::new();
    let p = &session.players.body;
    out.insert(
        "player",
        floats(
            &[
                p.pos.x,
                p.pos.y,
                p.pos.z,
                p.velocity.x,
                p.velocity.y,
                p.velocity.z,
            ]
            .map(|v| v as f64),
        ),
    );
    out.insert("health", Value::Float(session.player_health()));
    out.insert(
        "pending",
        Value::Array(
            session
                .gameplay
                .io
                .pending_events()
                .iter()
                .map(|e| {
                    Value::Array(vec![
                        Value::Float(e.fire_time),
                        s(&e.target_name),
                        s(&e.input_name),
                        s(&e.parameter),
                        s(&e.source_name),
                        s(&e.target_id),
                        s(&e.source_id),
                        s(&e.activator_id),
                    ])
                })
                .collect(),
        ),
    );
    let mut fired = Vec::new();
    let brushes = (0..world.brushes.records.len()).map(|r| {
        (
            ObjectRef::Brush(world.brushes.handle(r)),
            &world.brushes.records[r],
        )
    });
    let things = (0..world.things.props.len()).map(|r| {
        (
            ObjectRef::Thing(world.things.handle(r)),
            &world.things.props[r],
        )
    });
    for (o, p) in brushes.chain(things) {
        let Some(e) = index.lookup(o) else { continue };
        for (i, c) in index.connections(e).iter().enumerate() {
            if c.fired {
                fired.push(Value::Array(vec![
                    p.get("id").cloned().unwrap(),
                    Value::Int(i as i64),
                ]));
            }
        }
    }
    out.insert("fired", Value::Array(fired));
    let mut gates = Map::new();
    for (k, v) in &session.gameplay.io.gate_inputs {
        if !v.is_empty() {
            gates.insert(k.as_str(), Value::Array(v.iter().map(|x| s(x)).collect()));
        }
    }
    out.insert("gates", Value::Object(gates));
    out.insert("commands", Value::Array(commands.to_vec()));
    out.insert("levels", Value::Array(levels.to_vec()));
    let movers = &session.gameplay.state.movers;
    if let Some(ObjectRef::Brush(h)) = world.lookup_id("t") {
        if let Some(r) = movers.door_row(h) {
            let d = &movers.doors[r];
            if d.has_state {
                out.insert(
                    "door",
                    Value::Array(vec![
                        s(fio_sim::movers::door_state_name(d.code)),
                        Value::Float(d.progress),
                        Value::Float(d.open_timer),
                    ]),
                );
            }
        }
        if let Some(r) = movers.mover_row(h) {
            let m = &movers.movers[r];
            if m.has_state {
                out.insert(
                    "mover",
                    Value::Array(vec![Value::Float(m.progress), Value::Bool(m.forward)]),
                );
            }
        }
        if let Some(p) = movers.path_state(h) {
            out.insert(
                "path",
                Value::Array(vec![
                    s(&p.current_node),
                    Value::Float(p.lerp_t),
                    floats(&p.origin),
                    Value::Bool(p.waiting),
                    Value::Bool(p.stop_here),
                ]),
            );
        }
    }
    if let Some(c) = &session.cutscene.state {
        if let fio_sim::cutscene::Track::Path(t) = &c.track {
            out.insert(
                "camera",
                Value::Array(vec![
                    Value::Bool(c.paused),
                    Value::Float(t.speed),
                    s(&t.current_node),
                    Value::Float(t.lerp_t),
                    Value::Float(c.elapsed),
                    t.lookat_return_remaining.map_or(Value::Null, Value::Float),
                ]),
            );
        }
    }
    out
}

/// The input of a step's `t`th tick (1 is the first).
fn held(step: &Value, t: usize) -> TickInput {
    let Some(play) = step.get("play") else {
        return TickInput::default();
    };
    let on = |key: &str| t == 1 && play.get(key).is_some_and(Value::truthy);
    let mut keys = Keys::NONE;
    for k in play
        .get("keys")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
    {
        keys = keys
            | match k {
                'W' => Keys::W,
                'S' => Keys::S,
                'A' => Keys::A,
                'D' => Keys::D,
                _ => panic!("key {k}"),
            };
    }
    let mouse = play.get("mouse").map_or(&[][..], list);
    let by = |i: usize| mouse.get(i).and_then(num).unwrap_or(0.0);
    TickInput {
        keys,
        mouse: (by(0), by(1)),
        use_key: on("use"),
        shoot: on("shoot"),
        weapon_slots: Vec::new(),
    }
}

/// A Prop's inputs still to be carried out: kept beside the records here
/// (`GameState::drop_requested`, `bodies_woken`), on them in Python, where
/// they stay as long as nothing takes them.
fn beside_the_record(key: &str) -> bool {
    matches!(key, "_drop_requested" | "_physics_awake")
}

/// The outputs of a blow (Rust only: their value is who did it).
const BLOWS: [&str; 3] = ["OnDeath", "OnDamaged", "OnPlayerDeath"];

/// Rust's own (PARITY.md, "What rests on a brush that moves goes with it"): in
/// this session the body `bd` comes down on the mover `mv` in step
/// [`ABOARD`] and goes along; Python's stays behind at x = 600, falls when
/// the mover has gone from under it, and rests on the floor. Nothing else of
/// the session may differ.
const RIDDEN: &str = "playing/ridden";
const ABOARD: usize = 3;
/// The step in which the body is hidden, while the mover goes on.
const HIDDEN: usize = 19;

/// Why the body, at `at` after step `n` of `steps`, does not ride the mover,
/// which is at `mover` (their authored x is the same: 600).
fn left_behind(n: usize, steps: usize, at: [f64; 3], mover: [f64; 3]) -> Option<String> {
    // (The mover's top is at 72, the drum's origin at its bottom.)
    let (behind, high) = (mover[0] - at[0], at[1] - 72.0);
    let ok = if n < HIDDEN {
        // A tick behind, and what it went while the body came down.
        (0.0..=8.0).contains(&behind) && high.abs() <= 0.5
    } else {
        // (Hidden and switched off for some ticks: further back on it.)
        behind.abs() <= 48.0 && high.abs() <= 3.0
    };
    let ends = n + 1 < steps || (at[0] > 720.0 && high.abs() <= 0.01);
    (!(ok && ends) || (at[2] - 300.0).abs() > 0.01)
        .then(|| format!("bd does not ride: {at:?}, the mover at {mover:?}"))
}

/// Its `OnRest` comes sooner than Python's, on the mover and not on the floor:
/// `fired` with the ticks from there on told from that tick.
fn from_the_rest(fired: &[Value]) -> Vec<Value> {
    let row = |v: &Value| v.as_array().unwrap().to_vec();
    let rest = |v: &&Value| row(v)[1..3] == [s("Bd"), s("OnRest")];
    let Some(at) = fired.iter().find(rest).map(|v| num(&row(v)[0]).unwrap()) else {
        return fired.to_vec();
    };
    let told = |v: &Value| {
        let mut row = row(v);
        let t = num(&row[0]).unwrap();
        if t >= at {
            row[0] = Value::Str(format!("rest + {}", t - at));
        }
        Value::Array(row)
    };
    fired.iter().map(told).collect()
}

/// Every difference of one case up to the end of its first differing step.
fn play(case: &Value) -> Vec<String> {
    // Rust only: a spawner's `OnSpawn` has the new object's UUID as its
    // value; Python's has none, so its wires here are written as Python
    // passes them on. So are those of a blow, which tell who did it.
    let mut level =
        fio_json::dumps_compact(get(case, "level")).replace("OnSpawn:{value}", "OnSpawn:");
    for output in BLOWS {
        level = level.replace(&format!("{output}:{{value}}"), &format!("{output}:"));
    }
    let mut world = load_world_doc(&fio_json::parse(&level).unwrap()).unwrap();
    let root = workspace_root().join("..");
    let mut session = PlaySession::start_in(&mut world, &root).expect("a PlayerStart");
    session.gameplay.state.outputs = Some(Vec::new());
    let Some(ObjectRef::Thing(src)) = world.lookup_id("src") else {
        panic!("no SRC")
    };
    let mut frame = fio_sim::publish::Frame::default();
    let mut commands = Vec::new();
    let mut levels = Vec::new();
    let mut found = Vec::new();
    let mut theirs = snapshot(&world, &session).0;
    let mut py_extra: Option<&Value> = None;
    let known: Vec<String> = theirs
        .values()
        .filter_map(|p| p.get("name").and_then(Value::as_str).map(str::to_string))
        .collect();
    for (n, step) in list(get(case, "steps")).iter().enumerate() {
        let mut fired = Vec::new();
        let ticks = num(get(step, "ticks")).unwrap() as usize;
        for t in 0..=ticks {
            if t == 0 {
                if let Some(out) = get(step, "out").as_str() {
                    session.fire_thing_output(&mut world, src, out);
                }
            } else {
                session.step(&mut world, &held(step, t));
                PlaySession::publish(&world, Some(&session), &mut frame);
                session.step_monster_ai(&mut world);
            }
            let state = &mut session.gameplay.state;
            for (name, output, value) in state.outputs.as_mut().unwrap().drain(..) {
                let name = if known.contains(&name) {
                    name
                } else {
                    "*".into()
                };
                let who = |v: &String| output == "OnSpawn" && fio_logic::values::is_uuid(v);
                let by = |v: &String| {
                    BLOWS.contains(&&*output)
                        && (fio_logic::player_word(v).is_some() || world.lookup_id(v).is_some())
                };
                let value = value.filter(|v| !who(v) && !by(v));
                fired.push(Value::Array(vec![
                    Value::Int(t as i64),
                    s(&name),
                    s(&output),
                    value.map_or(Value::Null, |v| s(&v)),
                ]));
            }
            commands.extend(state.console_commands.drain(..).map(|c| s(&c)));
            if let Some(l) = state.level_change.take() {
                levels.push(Value::Array(vec![
                    s(l.target_map.as_deref().unwrap_or("")),
                    s(&l.destination_spawn),
                ]));
            }
        }
        let ridden = get(case, "name").as_str() == Some(RIDDEN) && n >= ABOARD;
        let mut want = list(get(step, "fired")).to_vec();
        if ridden && n + 1 == list(get(case, "steps")).len() {
            (fired, want) = (from_the_rest(&fired), from_the_rest(&want));
        }
        for i in 0..want.len().max(fired.len()) {
            if want.get(i) != fired.get(i) {
                let show = |v: Option<&Value>| v.map_or("nothing".into(), text);
                found.push(format!(
                    "output {i}: {}, Python {}",
                    show(fired.get(i)),
                    show(want.get(i))
                ));
                break;
            }
        }
        // Python's records now: what it had, and what this step changed.
        for (id, d) in get(step, "world").as_object().unwrap().iter() {
            let entry = theirs.entry(id.to_string()).or_default();
            for (k, v) in d.as_object().unwrap().iter() {
                if v.as_object()
                    .is_some_and(|m| m.len() == 1 && m.contains_key("-"))
                {
                    entry.remove(k.as_ref());
                } else {
                    entry.insert(k.to_string(), v.clone());
                }
            }
        }
        let (ours, new) = snapshot(&world, &session);
        if ridden {
            let Some(ObjectRef::Brush(mover)) = world.lookup_id("mv") else {
                panic!("no mover")
            };
            let mover = session.gameplay.state.movers.position_of(mover).unwrap();
            let at = ours["bd"]["*pos"].as_vec3().unwrap();
            found.extend(left_behind(n, list(get(case, "steps")).len(), at, mover));
        }
        for (id, want) in &theirs {
            let Some(have) = ours.get(id) else {
                found.push(format!("{id} is gone"));
                continue;
            };
            let keys: std::collections::BTreeSet<_> = want.keys().chain(have.keys()).collect();
            for k in keys {
                if beside_the_record(k) {
                    continue;
                }
                if ridden && id == "bd" && k == "*pos" {
                    continue; // (`left_behind` has seen to it.)
                }
                let (a, b) = (have.get(k), want.get(k));
                let ok = match (a, b) {
                    (Some(a), Some(b)) => same(a, b, 1e-9),
                    _ => false,
                };
                if !ok {
                    let show = |v: Option<&Value>| v.map_or("unset".into(), text);
                    found.push(format!("{id}.{k}: {}, Python {}", show(a), show(b)));
                }
            }
        }
        let want_new = step.get("new").map_or(&[][..], list);
        if new.len() != want_new.len() {
            found.push(format!("{} spawned, Python {}", new.len(), want_new.len()));
        }
        for (a, b) in new.iter().zip(want_new) {
            let (a, b) = (list(a), list(b));
            if !same(&a[1], &b[1], 1e-9) {
                found.push(format!(
                    "spawned at {}, Python {}",
                    text(&a[1]),
                    text(&b[1])
                ));
            }
            let (x, y) = (a[2].as_object().unwrap(), b[2].as_object().unwrap());
            for k in x.iter().map(|(k, _)| k).chain(y.iter().map(|(k, _)| k)) {
                // Where a Prop was placed is kept beside the records here;
                // a seed is made from the (random) id.
                if matches!(
                    k.as_ref(),
                    "_prop_home_pos" | "_prop_home_rotation" | "effect_seed"
                ) {
                    continue;
                }
                match (x.get(k), y.get(k)) {
                    (Some(p), Some(q)) if same(p, q, 1e-9) => {}
                    (p, q) => found.push(format!(
                        "spawned.{k}: {}, Python {}",
                        p.map_or("unset".into(), text),
                        q.map_or("unset".into(), text)
                    )),
                }
            }
        }
        py_extra = step.get("extra").or(py_extra);
        let have = beside(&world, &session, &commands, &levels);
        let want = py_extra.unwrap().as_object().unwrap();
        let keys: std::collections::BTreeSet<_> = have
            .iter()
            .map(|(k, _)| k)
            .chain(want.iter().map(|(k, _)| k))
            .collect();
        for k in keys {
            match (have.get(k), want.get(k)) {
                (Some(a), Some(b)) if same(a, b, 2e-9) => {}
                (a, b) => found.push(format!(
                    "*{k}: {}, Python {}",
                    a.map_or("none".into(), text),
                    b.map_or("none".into(), text)
                )),
            }
        }
        if !found.is_empty() {
            let at = format!(
                "{} step {n} {}({}): ",
                get(case, "name").as_str().unwrap(),
                get(step, "input").as_str().unwrap(),
                text(get(step, "param"))
            );
            found.iter_mut().for_each(|d| d.insert_str(0, &at));
            break;
        }
    }
    session.stop(&mut world);
    found
}

#[test]
fn every_input_of_every_class_as_python() {
    let dir = workspace_root().join("diff/fixtures/io_table");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no fixtures (run diff/python/emit_io_table_fixtures.py)");
        return;
    };
    let only = std::env::var("FIO_IO_TABLE").unwrap_or_default();
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    let (mut report, mut played, mut inputs) = (Vec::new(), 0, 0);
    for f in &files {
        let doc = fio_json::parse_bytes(&std::fs::read(f).unwrap()).unwrap();
        for case in list(get(&doc, "cases")) {
            if !get(case, "name").as_str().unwrap().starts_with(&only) {
                continue;
            }
            played += 1;
            inputs += list(get(case, "steps")).len();
            let found = play(case);
            if !found.is_empty() {
                report.push(found.join("\n"));
            }
        }
    }
    eprintln!("{played} sessions, {inputs} inputs");
    assert!(
        report.is_empty(),
        "{} of {played} sessions differ:\n{}",
        report.len(),
        report.join("\n")
    );
}
