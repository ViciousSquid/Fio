//! Goals and receptacles in Play: against Python's Tidy plugin, which they
//! began as (`fixtures/tidy.json`, recorded with it: the player turns, picks
//! up, and puts away; receptacles fill, refuse and are emptied; goals
//! count), and what is Fio 4's own.
//!
//! Every tick of the recording: the prompt, what is held, each Prop's place
//! and whether it can be carried, and every output fired with its value.
//! What is meant to differ (docs/PARITY.md, "Goals and receptacles"):
//! a Prop that can be picked up says so, where the goals' line would be;
//! `OnTidied` is `OnPutAway`; the line shows every goal, and one that is done
//! for six seconds; an emptied slot is filled before a new one is begun.

use fio_diff::{load_world_doc, workspace_root};
use fio_format::savegame as doc;
use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::PlaySession;
use fio_world::{Handle, World};

fn fixture() -> Value {
    fio_json::parse_bytes(
        &std::fs::read(workspace_root().join("tests/diff/fixtures/tidy.json")).unwrap(),
    )
    .unwrap()
}

fn find(world: &World, name: &str) -> Handle {
    let row = world
        .things
        .names
        .iter()
        .position(|n| &**n == name)
        .unwrap();
    world.things.handle(row)
}

fn prop(world: &World, name: &str, key: &str) -> Option<Value> {
    world.things.props[world.things.row(find(world, name)).unwrap()]
        .get(key)
        .cloned()
}

fn carried(world: &World, h: Handle) -> bool {
    world.things.props[world.things.row(h).unwrap()]
        .get("carry_enabled")
        .is_some_and(Value::truthy)
}

/// The frame's inputs and look, then its tick.
fn tick(s: &mut PlaySession, world: &mut World, frame: &Value) {
    for io in frame.get("io").unwrap().as_array().unwrap() {
        let io = io.as_array().unwrap();
        s.fire_input(world, io[0].as_str().unwrap(), io[1].as_str().unwrap(), "");
    }
    if let Some(look) = frame.get("look").and_then(Value::as_array) {
        (s.players.body.angle, s.players.body.pitch) =
            (look[0].as_f64().unwrap(), look[1].as_f64().unwrap());
    }
    let input = TickInput {
        use_key: frame.get("use").is_some_and(Value::truthy),
        ..Default::default()
    };
    s.step(world, &input);
}

/// The line of goals at tick `i` of the recording: "all", which Python
/// showed, and "books", which it had and did not show. None: within two
/// ticks of when one that is done leaves the screen.
fn goals_line(i: usize, pythons: &str) -> Option<String> {
    const SHOWN: usize = 360;
    let books = match i {
        ..166 => "Tidied: 0/2",
        166..472 => "Tidied: 1/2",
        _ => "Tidied: 2/2  — All done!",
    };
    let near = |done: usize| (done + SHOWN - 2..=done + SHOWN + 2).contains(&i);
    if near(472) || near(1121) {
        return None;
    }
    let mut lines = Vec::new();
    // ("all" is done at 1121, and off from 1137 to 1178.)
    match i {
        ..1121 => lines.push(pythons),
        1121..1137 | 1178.. if i < 1121 + SHOWN => lines.push("Tidied: 4/4  — All done!"),
        _ => {}
    }
    if i < 472 + SHOWN {
        lines.push(books);
    }
    Some(lines.join("   "))
}

#[test]
fn putting_away_is_pythons_tick_for_tick() {
    let fixture = fixture();
    let mut world = load_world_doc(fixture.get("level").unwrap()).unwrap();
    let before = fio_json::dumps_compact(&world.to_level());
    let mut s = PlaySession::start(&mut world).unwrap();
    s.gameplay.state.outputs = Some(Vec::new());
    let props = ["book1", "book2", "book3", "cup", "drum"].map(|n| find(&world, n));
    let mut furthest = 0.0f64;
    for (i, frame) in fixture
        .get("frames")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        tick(&mut s, &mut world, frame);
        let hud = frame
            .get("hud")
            .and_then(Value::as_str)
            .unwrap()
            .replace("[E]", "[RMB]");
        let hud = if hud.starts_with("Tidied: ") {
            goals_line(i, &hud)
        } else {
            Some(hud)
        };
        // (What can be picked up says so here, where Python has the goal.)
        let hud =
            hud.filter(|h| s.players.hud.hud_message != "[RMB] Pick up" || h.starts_with('['));
        if let Some(hud) = hud {
            assert_eq!(s.players.hud.hud_message, hud, "tick {i}");
        }
        let held = s
            .players
            .hands
            .held_thing()
            .map(|h| world.things.names[world.things.row(h).unwrap()].to_string());
        assert_eq!(
            held.as_deref(),
            frame.get("held").and_then(Value::as_str),
            "tick {i}"
        );
        let fired: Vec<Value> = std::mem::take(s.gameplay.state.outputs.as_mut().unwrap())
            .into_iter()
            // This port's alone (PARITY: OnRest of physics Props).
            .filter(|f| f.1 != "OnRest")
            .map(|(who, output, value)| {
                let output = if output == "OnPutAway" {
                    "OnTidied".into()
                } else {
                    output
                };
                Value::Array(vec![
                    Value::Str(who.into()),
                    Value::Str(output.into()),
                    value.map_or(Value::Null, |v| Value::Str(v.into())),
                ])
            })
            .collect();
        assert_eq!(
            &Value::Array(fired),
            frame.get("fired").unwrap(),
            "tick {i}"
        );
        for (n, (h, want)) in props
            .iter()
            .zip(frame.get("props").unwrap().as_array().unwrap())
            .enumerate()
        {
            let want = want.as_array().unwrap();
            assert_eq!(Value::Bool(carried(&world, *h)), want[1], "tick {i}");
            // Python puts the first book, taken out and put back, where the
            // second one is; here it has its own slot again.
            if n == 0 && (969..1137).contains(&i) {
                continue;
            }
            let at = world.things.pos[world.things.row(*h).unwrap()].to_array();
            for (a, b) in at.iter().zip(want[0].as_array().unwrap()) {
                furthest = furthest.max((a - b.as_f64().unwrap()).abs());
            }
        }
        assert!(
            furthest < 1e-6,
            "tick {i}: a Prop is {furthest} from Python's"
        );
        if i == 1000 {
            let at = |n: usize| world.things.pos[world.things.row(props[n]).unwrap()];
            assert!((at(0) - at(1)).length() > 20.0, "two books in one slot");
        }
    }
    s.stop(&mut world);
    // (As the map loads: `from_tidy` brought it up to date.)
    assert_eq!(fio_json::dumps_compact(&world.to_level()), before);
}

/// What is put away stays so through a save, into a new session too; when
/// Play stops, everything is as it was.
#[test]
fn what_is_put_away_is_in_a_saved_game() {
    let fixture = fixture();
    let level = fixture.get("level").unwrap();
    let load = || load_world_doc(level).unwrap();
    let mut world = load();
    let mut s = PlaySession::start(&mut world).unwrap();
    let home = {
        let book = find(&world, "book1");
        world.things.pos[world.things.row(book).unwrap()]
    };
    // The first book is in the shelf by then.
    for frame in &fixture.get("frames").unwrap().as_array().unwrap()[..200] {
        tick(&mut s, &mut world, frame);
    }
    let shown = |s: &PlaySession| s.players.hud.hud_message.clone();
    assert_eq!(shown(&s), "Tidied: 1/4   Tidied: 1/2");
    let book = find(&world, "book1");
    let slot = world.things.pos[world.things.row(book).unwrap()];
    let base = level.clone();
    let save = s.capture_save(&world, "tidy.json", "2026-01-01T00:00:00");
    let load_save = |s: &mut PlaySession, world: &mut World| {
        let plan = doc::plan(save.clone(), Some(&base), "tidy.json", false).expect("accepted");
        s.restore_save(world, plan);
        s.step(world, &Default::default());
    };

    let mut world = load();
    let mut s = PlaySession::start(&mut world).unwrap();
    load_save(&mut s, &mut world);
    assert_eq!(shown(&s), "Tidied: 1/4   Tidied: 1/2");
    let book = find(&world, "book1");
    assert_eq!(world.things.pos[world.things.row(book).unwrap()], slot);
    assert!(!carried(&world, book));
    s.fire_input(&mut world, "shelf", "Reset", "");
    s.step(&mut world, &Default::default());
    s.step(&mut world, &Default::default());
    assert_eq!(shown(&s), "Tidied: 0/4   Tidied: 0/2");
    assert!((world.things.pos[world.things.row(book).unwrap()] - home).length() < 2.0);
    assert!(carried(&world, book));

    load_save(&mut s, &mut world);
    let book = find(&world, "book1");
    assert!(!carried(&world, book));
    s.stop(&mut world);
    let book = find(&world, "book1");
    assert!(carried(&world, book));
}

/// A room with these things, playing.
fn play(things: &str) -> (World, PlaySession) {
    let level = format!(
        r#"{{"version": 3, "brushes": [{{"id": "floor", "pos": [0, -8, 0], "size": [2000, 16, 2000]}}], "things": [
            {{"type": "playerstart", "pos": [0, 40, 0], "properties": {{"name": "start", "id": "id-start", "angle": 180}}}}, {things}]}}"#
    );
    let mut world = load_world_doc(&fio_json::parse(&level).unwrap()).unwrap();
    let s = PlaySession::start(&mut world).unwrap();
    (world, s)
}

fn thing(kind: &str, name: &str, props: &str, wires: &str) -> String {
    format!(
        r#"{{"type": "{kind}", "pos": [900, 8, 900], "properties": {{"name": "{name}", "id": "id-{name}"{props}}}, "io_connections": [{wires}]}}"#
    )
}

fn wire(output: &str, target: &str, input: &str, param: &str) -> String {
    format!(
        r#"{{"output": "{output}", "target": "{target}", "target_id": "", "input": "{input}", "parameter": "{param}", "delay": 0.0, "fire_once": false}}"#
    )
}

/// A goal counts whatever its inputs are told: here a relay's wire. It is
/// done once, gives its achievement then, and `Reset` begins it again.
#[test]
fn a_goal_counts_its_inputs() {
    let relay = thing(
        "logicrelay",
        "lamp_lit",
        "",
        &wire("OnTrigger", "lamps", "Add", ""),
    );
    let goal = thing(
        "goal",
        "lamps",
        r#", "target": 3, "label": "Lamps", "achievement": "  Lamp\nlighter ", "achievement_text": "All three.""#,
        &wire("OnComplete", "after", "SetValue", "1"),
    );
    let (mut w, mut s) = play(&format!(
        "{relay}, {goal}, {}",
        thing("logicstate", "after", "", "")
    ));
    s.gameplay.state.outputs = Some(Vec::new());
    let send = |s: &mut PlaySession, w: &mut World, who: &str, input: &str, param: &str| {
        s.fire_input(w, who, input, param);
        s.step(w, &Default::default());
        s.step(w, &Default::default());
        let fired: Vec<(String, String)> =
            std::mem::take(s.gameplay.state.outputs.as_mut().unwrap())
                .into_iter()
                .filter(|f| f.0 == "lamps")
                .map(|f| {
                    (
                        f.1.to_string(),
                        f.2.map(|v| v.to_string()).unwrap_or_default(),
                    )
                })
                .collect();
        (fired, s.players.hud.hud_message.clone())
    };
    let progress = |v: &str| ("OnProgress".to_string(), v.to_string());
    assert_eq!(
        send(&mut s, &mut w, "lamp_lit", "Trigger", ""),
        (vec![progress("1/3")], "Lamps: 1/3".into())
    );
    assert_eq!(
        send(&mut s, &mut w, "lamps", "Subtract", "5"),
        (vec![progress("0/3")], "Lamps: 0/3".into())
    );
    assert_eq!(
        send(&mut s, &mut w, "lamps", "Subtract", ""),
        (vec![], "Lamps: 0/3".into())
    );
    assert_eq!(
        send(&mut s, &mut w, "lamps", "SetTarget", "4"),
        (vec![progress("0/4")], "Lamps: 0/4".into())
    );
    assert_eq!(
        send(&mut s, &mut w, "lamps", "Add", "2"),
        (vec![progress("2/4")], "Lamps: 2/4".into())
    );
    // Off, it neither counts nor shows.
    assert_eq!(
        send(&mut s, &mut w, "lamps", "Disable", ""),
        (vec![], String::new())
    );
    assert_eq!(
        send(&mut s, &mut w, "lamps", "Add", "2"),
        (vec![], String::new())
    );
    assert_eq!(
        send(&mut s, &mut w, "lamps", "Enable", ""),
        (vec![], "Lamps: 2/4".into())
    );
    assert!(s.gameplay.state.achievements.is_empty());

    let done = send(&mut s, &mut w, "lamps", "SetCount", "4");
    assert_eq!(
        done,
        (
            vec![progress("4/4"), ("OnComplete".into(), String::new())],
            "Lamps: 4/4  — All done!".into()
        )
    );
    let given = std::mem::take(&mut s.gameplay.state.achievements);
    assert_eq!(
        given
            .iter()
            .map(|a| (&*a.name, &*a.text))
            .collect::<Vec<_>>(),
        [("Lamp lighter", "All three.")]
    );
    // Done, it takes no more, and its line leaves.
    assert_eq!(send(&mut s, &mut w, "lamps", "Subtract", "").0, []);
    for _ in 0..370 {
        s.step(&mut w, &Default::default());
    }
    assert_eq!(s.players.hud.hud_message, "");
    assert_eq!(
        send(&mut s, &mut w, "lamps", "Reset", ""),
        (vec![progress("0/4")], "Lamps: 0/4".into())
    );
    let again = send(&mut s, &mut w, "lamps", "Add", "9").0;
    assert_eq!(again.last().unwrap().0, "OnComplete");
    assert_eq!(s.gameplay.state.achievements.len(), 1);
    // What it had counted is no part of the map.
    s.stop(&mut w);
    assert!(
        prop(&w, "lamps", "_goal_count").is_none() && prop(&w, "lamps", "_goal_done").is_none()
    );
}

/// A saved game has what a goal had counted and whether it was done: one
/// that was gives nothing twice.
#[test]
fn a_saved_game_has_the_count() {
    let things = format!(
        "{}, {}",
        thing("goal", "half", r#", "target": "2""#, ""),
        thing(
            "goal",
            "whole",
            r#", "target": "1", "achievement": "One", "label": "Whole""#,
            ""
        )
    );
    let (mut w, mut s) = play(&things);
    let level = w.to_level();
    for name in ["half", "whole"] {
        s.fire_input(&mut w, name, "Add", "");
        s.step(&mut w, &Default::default());
    }
    assert_eq!(s.gameplay.state.achievements.len(), 1);
    let save = s.capture_save(&w, "m.json", "2026-01-01T00:00:00");
    let (mut w, mut s) = play(&things);
    s.restore_save(
        &mut w,
        doc::plan(save, Some(&level), "m.json", false).expect("accepted"),
    );
    s.step(&mut w, &Default::default());
    assert_eq!(s.players.hud.hud_message, "Goal: 1/2");
    s.fire_input(&mut w, "whole", "Add", "");
    s.fire_input(&mut w, "half", "Add", "");
    s.step(&mut w, &Default::default());
    assert!(s.gameplay.state.achievements.is_empty());
    assert_eq!(s.players.hud.hud_message, "Goal: 2/2  — All done!");
}

/// The hard rule: a tick in which nothing is put away or told to a goal
/// reads no goal, and makes no line.
#[test]
fn goals_cost_nothing_while_nothing_changes() {
    let goals: Vec<String> = (0..50)
        .map(|i| thing("goal", &format!("g{i}"), "", ""))
        .collect();
    let (mut w, mut s) = play(&goals.join(", "));
    s.step(&mut w, &Default::default());
    let made = s.pickups.goals.made;
    for _ in 0..600 {
        s.step(&mut w, &Default::default());
    }
    assert_eq!(s.pickups.goals.made, made);
    s.fire_input(&mut w, "g7", "Add", "");
    for _ in 0..10 {
        s.step(&mut w, &Default::default());
    }
    assert_eq!(s.pickups.goals.made, made + 1);
}

/// A receptacle that is turned has its slots turned with it, and what is put
/// in them; and any Prop can be told to go home.
#[test]
fn a_turned_receptacle_turns_what_it_holds() {
    let at = |kind: &str, name: &str, pos: &str, props: &str| {
        thing(kind, name, props, "").replace("[900, 8, 900]", pos)
    };
    let things = [
        at(
            "prop_physics",
            "a",
            "[0, 60, 60]",
            r#", "category": "book", "carry_enabled": true, "gravity": false"#,
        ),
        at(
            "prop_physics",
            "b",
            "[0, 60, 60]",
            r#", "category": "book", "carry_enabled": true, "gravity": false"#,
        ),
        at(
            "receptacle",
            "shelf",
            "[0, 60, 100]",
            r#", "slot_cols": 2, "slot_spacing": [30, 40, 0], "rotation": [0, 90, 0], "reach": 400"#,
        ),
        at("prop_physics", "vase", "[300, 300, 300]", ""),
    ];
    let (mut w, mut s) = play(&things.join(", "));
    let home = at_of(&w, "a");
    // Look at it and press use: up with a book, and in with it.
    let press = |s: &mut PlaySession, w: &mut World, name: &str| {
        for use_key in [false, true, false] {
            let (to, body) = (at_of(w, name), &mut s.players.body);
            let d = [
                to[0] - body.pos.x as f64,
                to[1] - body.pos.y as f64 - body.view_height(),
                to[2] - body.pos.z as f64,
            ];
            (body.angle, body.pitch) = (d[0].atan2(d[2]), d[1].atan2(d[0].hypot(d[2])));
            s.step(
                w,
                &TickInput {
                    use_key,
                    ..Default::default()
                },
            );
        }
    };
    for name in ["a", "b"] {
        press(&mut s, &mut w, name);
        assert_eq!(s.players.hands.held_thing(), Some(find(&w, name)));
        press(&mut s, &mut w, "shelf");
        assert_eq!(s.players.hands.held_thing(), None);
    }
    let (a, b) = (at_of(&w, "a"), at_of(&w, "b"));
    // Two slots 30 apart, across: turned a quarter, across is along z.
    assert!(
        (a[0] - b[0]).abs() < 1e-6 && ((a[2] - b[2]).abs() - 30.0).abs() < 1e-6,
        "{a:?} {b:?}"
    );
    let turned = prop(&w, "a", "rotation").unwrap();
    assert_eq!(turned.as_array().unwrap()[1].as_f64(), Some(90.0));
    s.fire_input(&mut w, "a", "Reset", "");
    s.step(&mut w, &Default::default());
    assert_eq!(at_of(&w, "a"), home);
    assert!(carried(&w, find(&w, "a")) && !carried(&w, find(&w, "b")));
    // (One that is in no receptacle, and fell, too.)
    for _ in 0..120 {
        s.step(&mut w, &Default::default());
    }
    assert!(at_of(&w, "vase")[1] < 100.0);
    s.fire_input(&mut w, "vase", "Reset", "");
    s.step(&mut w, &Default::default());
    assert!((at_of(&w, "vase")[1] - 300.0).abs() < 1.0);
}

fn at_of(w: &World, name: &str) -> [f64; 3] {
    w.things.pos[w.things.row(find(w, name)).unwrap()].to_array()
}
