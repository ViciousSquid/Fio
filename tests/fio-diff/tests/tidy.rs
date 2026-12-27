//! Goals and receptacles in Play. The player's whole round of putting away
//! (turns, picks up, puts away; receptacles fill, refuse and are emptied; goals
//! count) is `tests/diff/plays/putting_away.json`, which `plays.rs` plays.

use fio_diff::{input_of, load_world_doc, workspace_root};
use fio_format::savegame as doc;
use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::PlaySession;
use fio_world::{Handle, World};

fn round() -> Value {
    let path = workspace_root().join("tests/diff/plays/putting_away.json");
    fio_json::parse_bytes(&std::fs::read(path).unwrap()).unwrap()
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

/// The round's first `ticks`: looking about, what is told to the shelf, and
/// the use key.
fn play_round(s: &mut PlaySession, world: &mut World, round: &Value, ticks: i64) {
    let mut input = TickInput::default();
    let rows = |key: &str| round.get(key).unwrap().as_array().unwrap().iter();
    let (mut looks, mut keys) = (rows("do").peekable(), rows("input").peekable());
    for t in 1..=ticks {
        let due = |row: &&Value| row.as_array().unwrap()[0].as_i64().unwrap() <= t;
        while let Some(look) = looks.next_if(due) {
            let look = look.as_array().unwrap();
            let text = |i: usize| look[i].as_str().unwrap();
            if text(1) == "input" {
                s.fire_input(world, text(2), text(3), text(4));
                continue;
            }
            assert_eq!(text(1), "look", "tick {t}");
            s.players.body.angle = look[2].as_f64().unwrap();
            s.players.body.pitch = look[3].as_f64().unwrap();
        }
        while let Some(held) = keys.next_if(due) {
            input = input_of(&held.as_array().unwrap()[1]);
        }
        s.step(world, &input);
    }
}

/// What is put away stays so through a save, into a new session too; when
/// Play stops, everything is as it was.
#[test]
fn what_is_put_away_is_in_a_saved_game() {
    let round = round();
    let level = round.get("level").unwrap();
    let load = || load_world_doc(level).unwrap();
    let mut world = load();
    let mut s = PlaySession::start(&mut world).unwrap();
    let home = {
        let book = find(&world, "book1");
        world.things.pos[world.things.row(book).unwrap()]
    };
    // The first book is in the shelf by then.
    play_round(&mut s, &mut world, &round, 200);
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
