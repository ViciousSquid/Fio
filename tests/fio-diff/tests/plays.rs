//! Scripted plays, each written down as it goes: `tests/diff/plays/<name>.json`
//! says what is played and what the player does, `<name>.txt` what came of it.
//! A tick in which something happens has a line: outputs fired, sounds, what
//! the HUD says, what is held, aimed at and shot with, shots in the air, who is
//! hurt, who goes through a portal. Once a second it says where everything is that moved.
//!
//! After an intended change, `FIO_DIFF_BLESS=1 cargo test -p fio-diff --test
//! plays` writes the `.txt` files anew: read what changed in them, and commit
//! them with the change. `FIO_PLAY=<name>` plays that one alone.

use std::collections::BTreeMap;
use std::fmt::Write;

use fio_diff::{input_of, load_world, load_world_doc, workspace_root};
use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::plugin_events::{self, PluginEvent};
use fio_sim::sounds::{Owner, SoundRequest};
use fio_sim::PlaySession;
use fio_world::{Handle, ObjectRef, World};

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map_or(&[], |a| a)
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("no number: {v:?}"))
}

fn vec3(v: &Value) -> [f64; 3] {
    let a = v.as_array().expect("three numbers");
    std::array::from_fn(|k| num(&a[k]))
}

/// The value in force from a tick on, in `[[tick, value], ...]`.
fn at_tick(changes: &[Value], t: u64) -> Option<&Value> {
    let from = |c: &&Value| num(&c.as_array().unwrap()[0]) as u64 <= t;
    let last = changes.iter().take_while(from).last()?;
    Some(&last.as_array().unwrap()[1])
}

/// One of the play's doings: `[tick, what, ...]`.
fn act(s: &mut PlaySession, w: &mut World, a: &[Value]) {
    let text = |i: usize| a[i].as_str().unwrap_or("");
    let named = |w: &World, name: &str| {
        let row = w.things.names.iter().position(|n| &**n == name);
        w.things
            .handle(row.unwrap_or_else(|| panic!("nothing is called {name}")))
    };
    match text(1) {
        "input" => s.fire_input(w, text(2), text(3), text(4)),
        "look" => {
            s.players.body.angle = num(&a[2]);
            s.players.body.pitch = num(&a[3]);
        }
        "heal" => s.players.vitals.health = num(&a[2]),
        "set" => {
            let o = ObjectRef::Thing(named(w, text(2)));
            s.write_log_mut().begin(w, o, false);
            w.set_thing_property(named(w, text(2)), text(3), a[4].clone());
            s.write_log_mut().flush_one(w, o);
        }
        "knock" => {
            let h = named(w, text(2));
            (s.monsters.ai).knock_back(h, num(&a[3]), num(&a[4]), num(&a[5]));
        }
        "shot" => {
            let (at, way) = (vec3(&a[2]), vec3(&a[3]));
            let shots = &mut s.monsters.combat.projectiles;
            shots.add(at, way, num(&a[4]) as i64, num(&a[5]), num(&a[6]));
        }
        other => panic!("what is {other}?"),
    }
}

fn name(w: &World, h: Handle) -> String {
    let row = w.things.row(h);
    row.map_or("(gone)".into(), |r| w.things.names[r].to_string())
}

fn name_of(w: &World, o: ObjectRef) -> String {
    match o {
        ObjectRef::Thing(h) => name(w, h),
        ObjectRef::Brush(h) => {
            let named = w.brushes.record(h).and_then(|r| r.get("name"));
            named.and_then(Value::as_str).unwrap_or("?").to_string()
        }
    }
}

/// To a tenth, and no `-0`.
fn at(p: [f64; 3]) -> String {
    let p = p.map(|v| (v * 10.0).round() / 10.0 + 0.0);
    format!("({:.1} {:.1} {:.1})", p[0], p[1], p[2])
}

fn sound(w: &World, r: &SoundRequest) -> String {
    let of = r.owner().map_or(String::new(), |o| match o {
        Owner::Thing(h) => format!(" of {}", name(w, h)),
        Owner::Fire(h) => format!(" of {}'s fire", name(w, h)),
    });
    match r {
        SoundRequest::Play(p) => {
            let more = if p.looping { ", on and on" } else { "" };
            let far = p.radius.map_or(String::new(), |r| format!(", {r:.0} far"));
            format!("sound {}{of} at {:.2}{far}{more}", p.file, p.volume)
        }
        SoundRequest::Stop(_) => format!("the sound{of} stops"),
        SoundRequest::Move(..) => format!("the sound{of} moves"),
    }
}

fn event(w: &World, e: &PluginEvent) -> String {
    match e {
        PluginEvent::PortalTransit {
            portal_from,
            portal_to,
        } => format!(
            "the player goes from {} to {}",
            name(w, *portal_from),
            name(w, *portal_to)
        ),
        PluginEvent::PortalBodyTransit {
            entity,
            portal_from,
            portal_to,
        } => format!(
            "{} goes from {} to {}",
            name_of(w, *entity),
            name(w, *portal_from),
            name(w, *portal_to)
        ),
        PluginEvent::PortalMonsterTransit {
            monster,
            portal_from,
            portal_to,
        } => format!(
            "{} walks from {} to {}",
            name(w, *monster),
            name(w, *portal_from),
            name(w, *portal_to)
        ),
        PluginEvent::PortalExitPush { monster, push, .. } => {
            format!(
                "{} is pushed out of the way by {}",
                name(w, *monster),
                at(*push)
            )
        }
        other => other.name().to_string(),
    }
}

/// What is told of when it is not what it was.
fn state(s: &PlaySession, w: &World) -> Vec<(String, String)> {
    let (p, arms) = (&s.players, &s.players.arms);
    let mut out = vec![
        ("hud".to_string(), format!("{:?}", p.hud.hud_message)),
        (
            "held".into(),
            p.hands
                .held_thing()
                .map_or("nothing".into(), |h| name(w, h)),
        ),
        (
            "in hand".into(),
            arms.active_id().map_or("nothing".into(), |id| {
                format!("{id}, {} left", arms.shots_left())
            }),
        ),
        ("health".into(), format!("{:.1}", s.player_health())),
    ];
    let focus = s.gui_focus().map_or("no screen".into(), |f| {
        let on = f
            .hit
            .map_or(String::new(), |h| format!(", {} {}", h.0, h.1));
        let down = if f.pressed { ", pressed" } else { "" };
        format!("{}'s {}{on}{down}", name_of(w, f.carrier), f.face)
    });
    out.push(("aimed at".into(), focus));
    let camera = s.cutscene.state.as_ref().map(|c| c.fov.is_some());
    out.push((
        "camera".into(),
        if camera.is_some() {
            "a cutscene's"
        } else {
            "the player's"
        }
        .into(),
    ));
    for r in 0..w.things.len() {
        let who = w.things.names[r].to_string();
        match &*w.things.kind[r] {
            "monster" => {
                let health = w.things.props[r].get("health").and_then(Value::as_f64);
                out.push((
                    format!("{who}'s health"),
                    format!("{:.1}", health.unwrap_or(0.0)),
                ));
                let dead = w.things.live_value(r, "dead").is_some_and(Value::truthy);
                out.push((who, if dead { "dead" } else { "alive" }.into()));
            }
            "portal" => {
                let open = w.things.live_value(r, "active").is_some_and(Value::truthy);
                out.push((who, if open { "open" } else { "shut" }.into()));
            }
            _ => {}
        }
    }
    out
}

/// Where everything is.
fn places(s: &PlaySession, w: &World) -> Vec<(String, String)> {
    let p = &s.players.body;
    let view = format!(
        "{} looking {:.0} {:.0}",
        at([p.pos.x, p.pos.y, p.pos.z].map(f64::from)),
        p.angle,
        p.pitch
    );
    let mut out = vec![("the player".to_string(), view)];
    let movers = &s.gameplay.state.movers;
    for r in 0..w.brushes.len() {
        let h = w.brushes.handle(r);
        if let Some(pos) = movers.position_of(h) {
            out.push((
                format!("{} ({r})", name_of(w, ObjectRef::Brush(h))),
                at(pos),
            ));
        }
    }
    for r in 0..w.things.len() {
        out.push((
            format!("{} [{r}]", w.things.names[r]),
            at(w.things.pos[r].to_array()),
        ));
    }
    out
}

/// The lines of what differs from `was`, which then is `now`.
fn changes(was: &mut BTreeMap<String, String>, now: Vec<(String, String)>) -> Vec<String> {
    let mut out = Vec::new();
    for (k, v) in now {
        if was.get(&k) != Some(&v) {
            out.push(format!("{k}: {v}"));
            was.insert(k, v);
        }
    }
    out
}

/// The shots that are not on the way of one of `before`: new ones, and those
/// that came out of a portal. `before` then has where they all are.
fn shots(s: &PlaySession, before: &mut Vec<[f32; 3]>) -> Vec<String> {
    let store = &s.monsters.combat.projectiles;
    let far = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
    let mut out = Vec::new();
    for (&p, v) in store.pos.iter().zip(&store.vel) {
        let reach = far(*v, [0.0; 3]) / 30.0 + 1.0;
        if !before.iter().any(|&b| far(p, b) < reach) {
            out.push(format!("a shot at {}", at(p.map(f64::from))));
        }
    }
    before.clone_from(&store.pos);
    out
}

fn play(script: &Value) -> String {
    let mut w = match script.get("level") {
        Some(level) => load_world_doc(level),
        None => {
            load_world(&workspace_root().join(script.get("map").and_then(Value::as_str).unwrap()))
        }
    }
    .unwrap();
    let before = w.to_level();
    let mut s = PlaySession::start(&mut w).expect("a player's start");
    s.gameplay.state.outputs = Some(Vec::new());
    for e in [
        plugin_events::PORTAL_TRANSIT,
        plugin_events::PORTAL_BODY_TRANSIT,
        plugin_events::PORTAL_MONSTER_TRANSIT,
        plugin_events::PORTAL_EXIT_PUSH,
    ] {
        s.plugin_events.listen(e);
    }
    if let Some(p) = script.get("player") {
        s.players.body.pos = fio_math::Vec3::from_array(vec3(p).map(|v| v as f32));
        s.players.body.velocity = fio_math::Vec3::ZERO;
    }
    let ticks = num(script.get("ticks").unwrap()) as u64;
    let mut frame = fio_sim::publish::Frame::default();
    let mut out = String::new();
    let mut in_the_air = Vec::new();
    let (mut told, mut stood) = (BTreeMap::new(), BTreeMap::new());
    changes(&mut told, state(&s, &w));
    changes(&mut stood, places(&s, &w));
    let mut doings = list(script, "do")
        .iter()
        .map(|a| a.as_array().unwrap())
        .peekable();
    for t in 1..=ticks {
        while let Some(a) = doings.next_if(|a| num(&a[0]) as u64 <= t) {
            act(&mut s, &mut w, a);
        }
        let held = at_tick(list(script, "input"), t);
        s.step(&mut w, &held.map_or(TickInput::default(), input_of));
        PlaySession::publish(&w, Some(&s), &mut frame);
        s.step_monster_ai(&mut w);

        let mut lines = Vec::new();
        for (who, output, value) in s.gameplay.state.outputs.as_mut().unwrap().drain(..) {
            // (A new thing's UUID is another each time.)
            let value =
                value.map(
                    |v| match fio_logic::values::is_uuid(&v) && w.lookup_id(&v).is_none() {
                        true => "a UUID".into(),
                        false => v,
                    },
                );
            lines.push(format!("{who}.{output}({})", value.unwrap_or_default()));
        }
        lines.extend(s.take_sounds().iter().map(|r| sound(&w, r)));
        let events: Vec<PluginEvent> = s.plugin_events.drain().collect();
        lines.extend(events.iter().map(|e| event(&w, e)));
        lines.extend(shots(&s, &mut in_the_air));
        lines.extend(changes(&mut told, state(&s, &w)));
        if !lines.is_empty() {
            writeln!(out, "{t}: {}", lines.join("; ")).unwrap();
        }
        if t % 60 == 0 || t == ticks {
            for line in changes(&mut stood, places(&s, &w)) {
                writeln!(out, "    {line}").unwrap();
            }
        }
    }
    s.stop(&mut w);
    if let Some(d) = differ("", &before, &w.to_level()) {
        panic!(
            "{}: Stop left {d}",
            script.get("about").and_then(Value::as_str).unwrap_or("?")
        );
    }
    out
}

/// The first place two maps differ.
fn differ(at: &str, a: &Value, b: &Value) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys = x.keys().chain(y.keys().filter(|k| !x.contains_key(k)));
            keys.into_iter().find_map(|k| match (x.get(k), y.get(k)) {
                (Some(p), Some(q)) => differ(&format!("{at}.{k}"), p, q),
                (p, _) => Some(format!(
                    "{at}.{k} {}",
                    if p.is_some() { "out" } else { "over" }
                )),
            })
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            let each = x.iter().zip(y).enumerate();
            each.into_iter()
                .find_map(|(i, (p, q))| differ(&format!("{at}[{i}]"), p, q))
        }
        _ => (a != b).then(|| format!("{at}: {b:?}, which was {a:?}")),
    }
}

#[test]
fn plays_go_as_they_are_written_down() {
    let dir = workspace_root().join("tests/diff/plays");
    let only = std::env::var("FIO_PLAY").ok();
    let bless = std::env::var_os("FIO_DIFF_BLESS").is_some();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter(|p| {
            only.as_deref()
                .is_none_or(|o| p.file_stem().is_some_and(|s| s == o))
        })
        .collect();
    files.sort();
    assert!(!files.is_empty());
    let went = fio_par::map(&files, 2, |file| {
        play(&fio_json::parse_bytes(&std::fs::read(file).unwrap()).unwrap())
    });
    let mut wrong = Vec::new();
    for (file, now) in files.iter().zip(went) {
        let written = file.with_extension("txt");
        if bless {
            std::fs::write(&written, now).unwrap();
            continue;
        }
        let was = std::fs::read_to_string(&written)
            .unwrap_or_default()
            .replace('\r', "");
        let (mut a, mut b) = (was.lines(), now.lines());
        let first = std::iter::from_fn(|| match (a.next(), b.next()) {
            (None, None) => None,
            pair => Some(pair),
        })
        .find(|(a, b)| a != b);
        if let Some((a, b)) = first {
            wrong.push(format!(
                "{}:\n    was: {}\n    now: {}",
                file.file_stem().unwrap().to_string_lossy(),
                a.unwrap_or("(the end)"),
                b.unwrap_or("(the end)")
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "these go another way than they are written down (tests/diff/plays):\n{}",
        wrong.join("\n")
    );
}
