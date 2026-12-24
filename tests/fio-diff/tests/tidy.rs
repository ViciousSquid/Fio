//! Tidy in Play against the Python plugin
//! (`diff/python/emit_tidy_fixtures.py`): the player turns, picks up, and
//! puts away; receptacles fill, refuse and are emptied; goals count. Every
//! tick the prompt, what is held, each Prop's place and whether it can be
//! carried, and every output fired with its value.

use fio_diff::{load_world_doc, workspace_root};
use fio_format::savegame as doc;
use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::PlaySession;
use fio_world::{Handle, World};

fn fixture() -> Value {
    fio_json::parse_bytes(&std::fs::read(workspace_root().join("tests/diff/fixtures/tidy.json")).unwrap()).unwrap()
}

fn find(world: &World, name: &str) -> Handle {
    let row = world.things.names.iter().position(|n| &**n == name).unwrap();
    world.things.handle(row)
}

fn carried(world: &World, h: Handle) -> bool {
    world.things.props[world.things.row(h).unwrap()].get("carry_enabled").is_some_and(Value::truthy)
}

/// The frame's inputs and look, then its tick.
fn tick(s: &mut PlaySession, world: &mut World, frame: &Value) {
    for io in frame.get("io").unwrap().as_array().unwrap() {
        let io = io.as_array().unwrap();
        s.fire_input(world, io[0].as_str().unwrap(), io[1].as_str().unwrap(), "");
    }
    if let Some(look) = frame.get("look").and_then(Value::as_array) {
        (s.players.body.angle, s.players.body.pitch) = (look[0].as_f64().unwrap(), look[1].as_f64().unwrap());
    }
    let input = TickInput { use_key: frame.get("use").is_some_and(Value::truthy), ..Default::default() };
    s.step(world, &input);
}

#[test]
fn putting_away_is_pythons_tick_for_tick() {
    let fixture = fixture();
    let mut world = load_world_doc(fixture.get("level").unwrap()).unwrap();
    let before = fio_json::dumps_compact(&world.to_level());
    let mut s = PlaySession::start(&mut world).unwrap();
    s.set_tidy(&mut world, true);
    s.gameplay.state.outputs = Some(Vec::new());
    let props = ["book1", "book2", "book3", "cup", "drum"].map(|n| find(&world, n));
    let mut furthest = 0.0f64;
    for (i, frame) in fixture.get("frames").unwrap().as_array().unwrap().iter().enumerate() {
        tick(&mut s, &mut world, frame);
        let hud = frame.get("hud").and_then(Value::as_str).unwrap().replace("[E]", "[RMB]");
        assert_eq!(s.players.hud.hud_message, hud, "tick {i}");
        let held = s.players.hands.held_thing().map(|h| world.things.names[world.things.row(h).unwrap()].to_string());
        assert_eq!(held.as_deref(), frame.get("held").and_then(Value::as_str), "tick {i}");
        let fired: Vec<Value> = std::mem::take(s.gameplay.state.outputs.as_mut().unwrap())
            .into_iter()
            // This port's alone (PARITY: OnRest of physics Props).
            .filter(|f| f.1 != "OnRest")
            .map(|(who, output, value)| {
                Value::Array(vec![Value::Str(who.into()), Value::Str(output.into()), value.map_or(Value::Null, |v| Value::Str(v.into()))])
            })
            .collect();
        assert_eq!(&Value::Array(fired), frame.get("fired").unwrap(), "tick {i}");
        for (h, want) in props.iter().zip(frame.get("props").unwrap().as_array().unwrap()) {
            let want = want.as_array().unwrap();
            assert_eq!(Value::Bool(carried(&world, *h)), want[1], "tick {i}");
            let at = world.things.pos[world.things.row(*h).unwrap()].to_array();
            for (a, b) in at.iter().zip(want[0].as_array().unwrap()) {
                furthest = furthest.max((a - b.as_f64().unwrap()).abs());
            }
        }
        assert!(furthest < 1e-6, "tick {i}: a Prop is {furthest} from Python's");
    }
    s.stop(&mut world);
    assert_eq!(fio_json::dumps_compact(&world.to_level()), before);
}

/// What is put away stays so through a save, into a new session too; off,
/// Tidy leaves everything as it was.
#[test]
fn what_is_put_away_is_in_a_saved_game() {
    let fixture = fixture();
    let level = fixture.get("level").unwrap();
    let load = || load_world_doc(level).unwrap();
    let mut world = load();
    let mut s = PlaySession::start(&mut world).unwrap();
    s.set_tidy(&mut world, true);
    let home = {
        let book = find(&world, "book1");
        world.things.pos[world.things.row(book).unwrap()]
    };
    // The first book is in the shelf by then.
    for frame in &fixture.get("frames").unwrap().as_array().unwrap()[..200] {
        tick(&mut s, &mut world, frame);
    }
    let shown = |s: &PlaySession, w: &World| s.pickups.tidy_line(w, &s.players[0], false);
    assert_eq!(shown(&s, &world).as_deref(), Some("Tidied: 1/4"));
    let book = find(&world, "book1");
    let slot = world.things.pos[world.things.row(book).unwrap()];
    let base = level.clone();
    let save = s.capture_save(&world, "tidy.json", "2026-01-01T00:00:00");
    let load_save = |s: &mut PlaySession, world: &mut World| {
        let plan = doc::plan(save.clone(), Some(&base), "tidy.json", false).expect("accepted");
        s.restore_save(world, plan);
    };

    let mut world = load();
    let mut s = PlaySession::start(&mut world).unwrap();
    s.set_tidy(&mut world, true);
    load_save(&mut s, &mut world);
    assert_eq!(shown(&s, &world).as_deref(), Some("Tidied: 1/4"));
    let book = find(&world, "book1");
    assert_eq!(world.things.pos[world.things.row(book).unwrap()], slot);
    assert!(!carried(&world, book));
    s.fire_input(&mut world, "shelf", "Reset", "");
    s.step(&mut world, &Default::default());
    assert_eq!(shown(&s, &world).as_deref(), Some("Tidied: 0/4"));
    assert!((world.things.pos[world.things.row(book).unwrap()] - home).length() < 2.0);
    assert!(carried(&world, book));

    load_save(&mut s, &mut world);
    let book = find(&world, "book1");
    assert!(!carried(&world, book));
    s.set_tidy(&mut world, false);
    assert!(carried(&world, book));
    assert_eq!(shown(&s, &world), None);
}
