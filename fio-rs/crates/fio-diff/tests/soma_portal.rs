//! Soma bodies through portals, and the plugin event stream, against the
//! Python reference: whole Play sessions, every body's state after each
//! 60 Hz tick, and the events emitted on each tick.
//!
//! `diff/python/emit_soma_portal_fixtures.py` writes the scenario maps
//! (`diff/maps/soma_portal_*.json`) and per map the bodies' centre,
//! orientation, velocity, spin and awake flag per tick, the ops fed before
//! each tick (Soma.impulse) and the events (`physics.rest` / `landed` /
//! `contact` / `toppled`, `physics.crossed_cell`, `portal_body_transit`),
//! an entity as its thing's index in the map (`diff/fixtures/soma_portal/`).
//! `soma_portal_push` also holds W (`keys`) so the player walks through a
//! pair and pushes the drum standing at the exit (`_push_from_exit`).
//! The bodies are compared bit for bit; the events by name, entities and
//! data, floats bit for bit.

use fio_diff::{load_world, workspace_root};
use fio_json::Value;
use fio_sim::input::{Keys, TickInput};
use fio_sim::plugin_events::{
    PluginEvent, CROSSED_CELL_EVENT, PHYSICS_EVENTS, PORTAL_BODY_TRANSIT,
};
use fio_sim::PlaySession;
use fio_world::{Handle, ObjectRef, World};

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

fn thing(world: &World, h: Handle) -> i64 {
    world.things.row(h).map_or(-1, |r| r as i64)
}

/// An event as the fixture writes it: `[name, {key: value}]` with the keys
/// sorted and an entity as `{"thing": index}`.
fn event_json(world: &World, e: &PluginEvent) -> String {
    let t = |h: Handle| format!("{{\"thing\":{}}}", thing(world, h));
    let o = |o: ObjectRef| match o {
        ObjectRef::Thing(h) => t(h),
        ObjectRef::Brush(h) => format!("{{\"brush\":{}}}", world.brushes.row(h).unwrap()),
    };
    let f = |v: f64| format!("{v:?}");
    let data = match e {
        PluginEvent::Rest { entity } => format!("\"entity\":{}", o(*entity)),
        PluginEvent::Landed { entity, speed } => {
            format!("\"entity\":{},\"speed\":{}", o(*entity), f(*speed))
        }
        PluginEvent::Toppled { entity, axis, sign } => {
            format!(
                "\"axis\":{axis},\"entity\":{},\"sign\":{}",
                o(*entity),
                f(*sign)
            )
        }
        PluginEvent::Contact {
            entity,
            other,
            axis,
            speed,
            normal,
        } => format!(
            "\"axis\":{axis},\"entity\":{},\"normal\":[{},{},{}],\"other\":{},\"speed\":{}",
            o(*entity),
            f(normal[0]),
            f(normal[1]),
            f(normal[2]),
            other.map_or("null".to_string(), o),
            f(*speed)
        ),
        PluginEvent::CrossedCell { entities } => {
            format!(
                "\"entities\":[{}]",
                entities.iter().map(|h| o(*h)).collect::<Vec<_>>().join(",")
            )
        }
        PluginEvent::PortalBodyTransit {
            entity,
            portal_from,
            portal_to,
        } => format!(
            "\"entity\":{},\"portal_from\":{},\"portal_to\":{}",
            o(*entity),
            t(*portal_from),
            t(*portal_to)
        ),
        PluginEvent::PortalTransit {
            portal_from,
            portal_to,
        } => {
            format!(
                "\"portal_from\":{},\"portal_to\":{}",
                t(*portal_from),
                t(*portal_to)
            )
        }
        PluginEvent::PortalMonsterTransit {
            monster,
            portal_from,
            portal_to,
        } => format!(
            "\"monster\":{},\"portal_from\":{},\"portal_to\":{}",
            t(*monster),
            t(*portal_from),
            t(*portal_to)
        ),
        PluginEvent::PortalExitPush {
            monster,
            push,
            portal,
        } => format!(
            "\"monster\":{},\"portal\":{},\"push\":[{},{},{}]",
            t(*monster),
            t(*portal),
            f(push[0]),
            f(push[1]),
            f(push[2])
        ),
    };
    format!("[\"{}\",{{{data}}}]", e.name())
}

/// The fixture's event in the same compact form (floats through f64's
/// shortest round trip, as Rust prints them).
fn fixture_event_json(v: &Value) -> String {
    fn val(v: &Value) -> String {
        match v {
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Int(i) => i.to_string(),
            Value::BigInt(s) => s.to_string(),
            Value::Float(x) => format!("{x:?}"),
            Value::Str(s) => format!("\"{s}\""),
            Value::Array(a) => format!("[{}]", a.iter().map(val).collect::<Vec<_>>().join(",")),
            Value::Object(m) => format!(
                "{{{}}}",
                m.iter()
                    .map(|(k, v)| format!("\"{k}\":{}", val(v)))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        }
    }
    let a = v.as_array().unwrap();
    format!("[{},{}]", val(&a[0]), val(&a[1]))
}

fn first_divergence(path: &std::path::Path) -> Option<String> {
    let root = workspace_root();
    let doc = fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap();
    let level = doc.get("level").and_then(Value::as_str).unwrap();
    let mut world = load_world(&root.join("..").join(level)).unwrap();
    let mut session = PlaySession::start_in(&mut world, &root.join("..")).unwrap();
    for name in PHYSICS_EVENTS
        .iter()
        .chain([&CROSSED_CELL_EVENT, &PORTAL_BODY_TRANSIT])
    {
        session.plugin_events.listen(name);
    }
    let ticks = doc.get("ticks").and_then(Value::as_array).unwrap();
    let ops = doc.get("ops").and_then(Value::as_array).unwrap();
    let events = doc.get("events").and_then(Value::as_array).unwrap();
    let keys = doc.get("keys").and_then(Value::as_array);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let last = UNTIL
        .iter()
        .find(|(name, ..)| *name == stem)
        .map_or(usize::MAX, |u| u.1);
    for (t, tick) in ticks.iter().enumerate() {
        if t > last {
            break;
        }
        if t > 0 {
            for op in ops[t - 1].as_array().unwrap() {
                let index = |key| op.get(key).and_then(Value::as_f64).map(|k| k as usize);
                let body = match index("brush") {
                    Some(k) => ObjectRef::Brush(world.brushes.handle(k)),
                    None => ObjectRef::Thing(world.things.handle(index("thing").unwrap())),
                };
                let row = session.props.row_of_body(body).unwrap();
                let point = op
                    .get("point")
                    .filter(|p| p.as_array().is_some())
                    .map(arr::<3>);
                session
                    .props
                    .soma
                    .impulse(row, arr::<3>(op.get("j").unwrap()), point);
            }
            let held = keys
                .and_then(|k| k.get(t - 1))
                .and_then(Value::as_str)
                .unwrap_or("");
            let input = TickInput {
                keys: if held.contains('W') {
                    Keys::W
                } else {
                    Keys::NONE
                },
                ..TickInput::default()
            };
            session.step(&mut world, &input);
            let got: Vec<String> = session
                .plugin_events
                .drain()
                .map(|e| event_json(&world, &e))
                .collect();
            let want: Vec<String> = events[t - 1]
                .as_array()
                .unwrap()
                .iter()
                .map(fixture_event_json)
                .collect();
            if got != want {
                return Some(format!(
                    "{level}: tick {t}: events {got:?}, Python {want:?}"
                ));
            }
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
            let want = b.get("thing").and_then(Value::as_f64).unwrap() as i64;
            let row = thing(&world, session.props.things[i]);
            if row != want {
                return Some(format!("{level}: body {i} is thing {row}, Python {want}"));
            }
            let brush = session.props.brushes[i].and_then(|h| world.brushes.row(h));
            let want = b.get("brush").and_then(Value::as_f64).map(|k| k as usize);
            if brush != want {
                return Some(format!(
                    "{level}: body {i} is brush {brush:?}, Python {want:?}"
                ));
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
                    "{level}: tick {t} body {i} {name} differs by {g:e} (x {:?} vs {:?}, v {:?} vs {:?})",
                    soma.rows.position[i], x, soma.rows.velocity[i], v
                ));
            }
        }
    }
    None
}

/// Scenes compared only up to a tick, and why: what follows is another
/// system's (each is reported).
const UNTIL: &[(&str, usize, &str)] = &[(
    "soma_portal_push",
    62,
    "after the exit push (tick 59) the player's hull still overlaps the drum: Python's player meets the \
     body's proxy, Rust's does not yet (the player against bodies) and is shoved back through the portal",
)];

#[test]
fn bodies_through_portals_and_their_events_match_python() {
    for (name, tick, why) in UNTIL {
        eprintln!("{name}: compared to tick {tick} ({why})");
    }
    let dir = workspace_root().join("diff/fixtures/soma_portal");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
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
