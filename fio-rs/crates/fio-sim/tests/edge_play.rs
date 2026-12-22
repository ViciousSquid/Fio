//! Edge cases that freeze Play.

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_format::ids::SeqUuids;
use fio_json::Value;
use fio_sim::input::{Keys, TickInput};
use fio_sim::PlaySession;
use fio_world::World;
use std::sync::mpsc::channel;
use std::time::Duration;

fn registry() -> Registry {
    let root = fio_sim::assets::default_project_root();
    let mut r = Registry::core(EntityEnv::from_project_root(&root));
    fio_entities::plugins::register_shipped_plugins(&mut r).unwrap();
    r
}

fn load(doc: &str) -> World {
    let doc = fio_json::parse(doc).unwrap();
    let (cx, ids) = (
        &mut EntityContext::deterministic(),
        &mut SeqUuids { next: 1 },
    );
    fio_world::load::load_map(&doc, &registry(), cx, ids, || "now".into())
        .unwrap()
        .0
}

/// Whether `work` ends within `secs`.
fn ends(secs: u64, work: impl FnOnce() + Send + 'static) -> bool {
    let (done, wait) = channel();
    std::thread::spawn(move || {
        work();
        let _ = done.send(());
    });
    wait.recv_timeout(Duration::from_secs(secs)).is_ok()
}

const ROOM: &str = r#"{"version": 5, "mass_unit": "kg",
  "brushes": [{"id": "floor", "name": "floor", "pos": [0, -8, 0], "size": [4096, 16, 4096]}],
  "things": [
    {"type": "playerstart", "pos": [0, 40, 0], "properties": {"name": "start", "id": "start"}},
    {"type": "bigworldsettings", "pos": [0, 40, 60], "properties": {"name": "big", "id": "big", "enabled": true}},
    {"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "id": "lamp", "radius": RADIUS}}]}"#;

#[test]
fn a_light_of_any_radius_lets_a_big_world_start() {
    let start = |radius: &str| {
        let doc = ROOM.replace("RADIUS", radius);
        move || {
            let mut world = load(&doc);
            PlaySession::start(&mut world)
                .expect("a start")
                .stop(&mut world);
        }
    };
    assert!(ends(20, start("1000.0")), "an ordinary light");
    assert!(
        ends(5, start("1000000.0")),
        "an over-large radius to light everything"
    );
}

#[test]
fn a_save_with_an_absurd_speed_does_not_freeze_play() {
    let run = |speed: f64| {
        move || {
            let mut world = load(
                &ROOM
                    .replace("RADIUS", "400.0")
                    .replace("\"enabled\": true", "\"enabled\": false"),
            );
            let base = world.to_level();
            let mut s = PlaySession::start(&mut world).expect("a start");
            let mut save = s.capture_save(&world, "maps/x.json", "now");
            let player = save
                .get_mut("player")
                .and_then(Value::as_object_mut)
                .unwrap();
            player.insert("velocity", Value::vec3([speed, 0.0, 0.0]));
            let text = fio_json::dumps_compact(&Value::Object(save));
            let read = fio_format::savegame::read_text("x.fiosave", &text)
                .expect("it is taken as a good save");
            let plan = fio_format::savegame::plan(read, Some(&base), "maps/x.json", false).unwrap();
            s.restore_save(&mut world, plan);
            s.step(
                &mut world,
                &TickInput {
                    keys: Keys::NONE,
                    ..Default::default()
                },
            );
        }
    };
    assert!(ends(20, run(500.0)), "an ordinary speed");
    assert!(ends(5, run(1e15)), "the save was taken as good");
}

#[test]
fn a_save_with_an_absurd_place_leaves_the_player_where_the_map_puts_him() {
    let mut world = load(&ROOM.replace("RADIUS", "400.0"));
    let base = world.to_level();
    let mut s = PlaySession::start(&mut world).expect("a start");
    let start = s.players.body.pos;
    let mut save = s.capture_save(&world, "maps/x.json", "now");
    let player = save
        .get_mut("player")
        .and_then(Value::as_object_mut)
        .unwrap();
    player.insert("pos", Value::vec3([1e300, 0.0, 0.0]));
    let text = fio_json::dumps_compact(&Value::Object(save));
    let read = fio_format::savegame::read_text("x.fiosave", &text).unwrap();
    let plan = fio_format::savegame::plan(read, Some(&base), "maps/x.json", false).unwrap();
    s.restore_save(&mut world, plan);
    s.step(&mut world, &TickInput::default());
    assert!(
        (s.players.body.pos - start).length() < 100.0,
        "{:?}",
        s.players.body.pos
    );
}
