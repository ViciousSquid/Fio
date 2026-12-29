//! A game written in Rust for each test: what it is told and when, and what
//! comes of what it asks for.

use std::sync::{Arc, Mutex};

use fio_format::savegame as doc;
use fio_game::{Event, Game, Hit, Host};
use fio_json::{Map, Value};
use fio_world::World;

use crate::input::TickInput;
use crate::session::{PlaySession, TICK_DT};
use crate::streaming::paging::PagingOptions;

type Said = Arc<Mutex<Vec<String>>>;

/// What it does is given: at the start, for each event, each tick (counted
/// from 1; the count is what it saves).
struct Script {
    said: Said,
    start: fn(&mut dyn Host, &Said),
    event: fn(&mut dyn Host, &Said, &Event),
    tick: fn(&mut dyn Host, &Said, u64),
    ticks: u64,
    breaks_at: u64,
    fault: Option<String>,
}

fn script() -> Script {
    Script {
        said: Said::default(),
        start: |_, _| (),
        event: |_, _, _| (),
        tick: |_, _, _| (),
        ticks: 0,
        breaks_at: u64::MAX,
        fault: None,
    }
}

impl Game for Script {
    fn start(&mut self, host: &mut dyn Host) {
        (self.start)(host, &self.said);
    }
    fn tick(&mut self, host: &mut dyn Host, dt: f64) {
        assert_eq!(dt, TICK_DT);
        self.ticks += 1;
        if self.ticks == self.breaks_at {
            self.fault = Some("unreachable".into());
            return;
        }
        (self.tick)(host, &self.said, self.ticks);
    }
    fn event(&mut self, host: &mut dyn Host, event: &Event) {
        (self.event)(host, &self.said, event);
    }
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        hit.damage
    }
    fn minds_hits(&self) -> bool {
        false
    }
    fn save(&mut self) -> Vec<u8> {
        self.ticks.to_le_bytes().to_vec()
    }
    fn load(&mut self, _: &mut dyn Host, state: &[u8]) {
        self.ticks = u64::from_le_bytes(state.try_into().unwrap());
        say(&self.said, format!("load {}", self.ticks));
    }
    fn take_fault(&mut self) -> Option<String> {
        self.fault.take()
    }
    fn running(&self) -> bool {
        self.ticks < self.breaks_at
    }
}

fn say(said: &Said, line: impl Into<String>) {
    said.lock().unwrap().push(line.into());
}

fn told(said: &Said) -> Vec<String> {
    std::mem::take(&mut *said.lock().unwrap())
}

fn tell(host: &mut dyn Host, said: &Said, e: &Event) {
    let at = (host.time() / TICK_DT).round();
    match e {
        Event::Output {
            source,
            output,
            value,
            activator,
        } => {
            say(
                said,
                format!("{at} {source}.{output}({value}) by {activator}"),
            );
        }
        Event::Key { player, key, down } => say(said, format!("{at} {player} {key} {down}")),
    }
}

fn wire(output: &str, target: &str, input: &str, parameter: &str) -> String {
    format!(
        r#"{{"output":"{output}","target":"{target}","input":"{input}","parameter":"{parameter}","delay":0.0,"fire_once":false}}"#
    )
}

/// A floor, a wall at x 500, a ramp, two monsters, a relay and a counter's
/// store, and `more` things.
pub(super) fn world(more: &str) -> World {
    let text = format!(
        r#"{{"version":5,"brushes":[
          {{"name":"floor","id":"b-floor","pos":[0,-8,0],"size":[4096,16,4096]}},
          {{"name":"wall","id":"b-wall","pos":[500,128,0],"size":[16,256,2048],"tint":[1,2,3]}}
        ],"things":[
          {{"type":"playerstart","pos":[0,40,0],"properties":{{"type":"playerstart","name":"start","id":"s-start","primary":true,"angle":0}},"io_connections":[{}]}},
          {{"type":"monster","pos":[300,96,0],"properties":{{"name":"near","id":"m-near","health":70,"disabled":true}}}},
          {{"type":"monster","pos":[800,96,0],"properties":{{"name":"far","id":"m-far","health":70,"disabled":true}}}},
          {{"type":"logic_relay","pos":[0,0,0],"properties":{{"type":"logic_relay","name":"relay","id":"r-relay"}},"io_connections":[{}]}},
          {{"type":"logic_relay","pos":[0,0,0],"properties":{{"type":"logic_relay","name":"again","id":"r-again"}}}},
          {{"type":"logic_state","pos":[0,0,0],"properties":{{"type":"logic_state","name":"notes","id":"s-notes","store_name":"game_notes"}}}}
          {more}
        ]}}"#,
        wire("OnPlayerSpawn", "notes", "SetValue", "spawned=here"),
        wire("OnTrigger", "again", "Trigger", ""),
    );
    World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
}

fn play(w: &mut World, game: Script) -> (PlaySession, Said) {
    let mut s = PlaySession::start(w).unwrap();
    let said = game.said.clone();
    s.game = Some(Box::new(game));
    (s, said)
}

pub(super) fn run(s: &mut PlaySession, w: &mut World, ticks: usize) {
    for _ in 0..ticks {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w);
    }
}

fn save(s: &mut PlaySession, w: &World) -> Map {
    s.capture_save(w, "m.json", "2026-12-23T10:00:00")
}

fn load(s: &mut PlaySession, w: &mut World, save: &Map) {
    // Through its file.
    let text = fio_json::dumps(&Value::Object(save.clone()), &doc::save_layout());
    let save = doc::read_text("test.fiosave", &text).unwrap();
    s.restore_save(w, doc::plan(save, None, "m.json", true).unwrap());
}

fn game_part(save: &Map) -> Option<&Value> {
    save.get("runtime")?.get("rust")?.get("game")
}

/// Two LogicStates of one store name: whichever is written to, the other has
/// it at once, and writes on from there.
#[test]
fn logic_states_of_one_name_stay_in_step() {
    let more = r#",{"type":"logic_state","pos":[0,0,0],"properties":{"type":"logic_state","name":"twin","id":"s-twin","store_name":"game_notes","initial_data":{}}}"#;
    let mut w = world(more);
    let mut s = PlaySession::start(&mut w).unwrap();
    let held = |s: &PlaySession, w: &World, id: &str| {
        let kept = s.kept_stores(w);
        let n = |key| kept.own[id].get(key).map(fio_logic::values::format_value);
        (n("a"), n("b"))
    };
    let both = |a: &str, b: &str| (Some(a.to_string()), Some(b.to_string()));
    s.fire_input(&mut w, "twin", "SetValue", "a=1");
    s.fire_input(&mut w, "notes", "SetValue", "b=2");
    s.fire_input(&mut w, "twin", "Increment", "b");
    s.fire_input(&mut w, "notes", "Increment", "a");
    for id in ["s-notes", "s-twin"] {
        assert_eq!(held(&s, &w, id), both("2", "3"), "{id}");
    }
    s.stop(&mut w);
}

/// The stores an earlier session left are there for the first output and as
/// the game's code starts; what another LogicState held is that one's.
#[test]
fn stores_kept_from_another_session_are_there_from_the_start() {
    let more = r#",{"type":"logic_state","pos":[0,0,0],"properties":{"type":"logic_state","name":"twin","id":"s-twin","store_name":"game_notes","initial_data":{"kills":9}}}"#;
    let mut w = world(more);
    let mut kept = crate::index::KeptStores::default();
    let mut notes = fio_logic::values::StateMap::new();
    notes.insert("kills", fio_logic::StateValue::Int(3));
    kept.registry.set("game_notes", notes.clone());
    kept.registry.set("elsewhere", notes);
    let start = |w: &mut World, kept: &crate::index::KeptStores| {
        PlaySession::start_with_stores(
            w,
            &crate::assets::default_project_root(),
            &mut Default::default(),
            None,
            kept,
        )
        .unwrap()
    };
    let mut s = start(&mut w, &kept);
    let game = Script {
        start: |h, said| {
            for (who, key) in [
                ("s-notes", "kills"),
                ("s-notes", "spawned"),
                ("s-twin", "kills"),
            ] {
                say(said, format!("{:?}", h.property(who, key)));
            }
        },
        ..script()
    };
    let said = game.said.clone();
    s.game = Some(Box::new(game));
    run(&mut s, &mut w, 1);
    assert_eq!(
        told(&said),
        [r#"Some("3")"#, r#"Some("here")"#, r#"Some("3")"#]
    );
    let left = s.kept_stores(&w);
    assert!(
        left.registry.contains("elsewhere"),
        "one no LogicState of this world shows"
    );
    assert_eq!(left.own["s-notes"].len(), 2);
    // One store of one name: what the one was given, the other has.
    assert_eq!(left.own["s-twin"].len(), 2);
    s.stop(&mut w);
    let s = start(&mut w, &left);
    assert_eq!(s.kept_stores(&w).own["s-twin"].len(), 2);
    s.stop(&mut w);
    let s = start(&mut w, &left.to_next_world());
    assert_eq!(s.kept_stores(&w).own["s-twin"].len(), 2);
}

#[test]
fn events_come_in_order_and_what_its_own_calls_raise_a_tick_later() {
    let mut w = world("");
    let (mut s, said) = play(
        &mut w,
        Script {
            start: |h, said| {
                // The map's start outputs have been.
                say(
                    said,
                    format!("start {:?} {}", h.property("s-notes", "spawned"), h.time()),
                );
                h.listen("r-relay", "ontrigger");
                h.listen("r-again", "");
            },
            event: |h, said, e| {
                tell(h, said, e);
                if matches!(e, Event::Key { .. }) {
                    assert!(h.input("r-relay", "Trigger", ""));
                    say(said, "asked");
                }
            },
            tick: |_, said, n| say(said, format!("tick {n}")),
            ..script()
        },
    );
    run(&mut s, &mut w, 1);
    assert_eq!(
        told(&said),
        ["start Some(\"here\") 0", "tick 1"],
        "once, before the first tick"
    );
    let key = |down| Event::Key {
        player: "!player".into(),
        key: "jump".into(),
        down,
    };
    s.game_events.extend([key(true), key(false)]);
    run(&mut s, &mut w, 1);
    assert_eq!(
        told(&said),
        [
            "2 !player jump true",
            "asked",
            "2 !player jump false",
            "asked",
            "tick 2"
        ]
    );
    s.game_events.push(key(true));
    run(&mut s, &mut w, 1);
    let heard = "3 r-relay.OnTrigger() by r-relay";
    let again = "3 r-again.OnTrigger() by r-relay";
    assert_eq!(
        told(&said),
        [
            heard,
            again,
            heard,
            again,
            "3 !player jump true",
            "asked",
            "tick 3"
        ],
        "in the order they were asked for, before what came later"
    );
    // An output nobody listens to is not kept.
    s.fire_input(&mut w, "notes", "SetValue", "a=1");
    run(&mut s, &mut w, 1);
    assert_eq!(told(&said).len(), 3);
}

#[test]
fn what_it_writes_lands_in_order_and_stop_takes_it_back() {
    let mut w = world("");
    let before = w.to_level();
    let (mut s, said) = play(
        &mut w,
        Script {
            tick: |h, said, n| {
                if n > 1 {
                    return;
                }
                let mut set = |who: &str, key: &str, value: &str| {
                    let done = h.set_property(who, key, value);
                    say(said, format!("{done} {:?}", h.property(who, key)));
                };
                set("m-near", "health", "40");
                set("m-near", "health", "41.5");
                set("m-near", "team", "red");
                set("m-near", "hidden", "true");
                set("m-near", "hidden", "0");
                set("b-wall", "tint", "[9, 8, 7]");
                set("b-wall", "tint", "[9, 8]");
                set("b-wall", "size", "wide");
                set("m-near", "id", "m-other");
                set("m-near", "_aggro_target", "1");
                set("nobody", "health", "1");
                set("!player", "health", "1");
            },
            ..script()
        },
    );
    run(&mut s, &mut w, 1);
    assert_eq!(
        told(&said),
        [
            r#"true Some("40")"#,
            r#"true Some("41.5")"#,
            r#"true Some("red")"#,
            r#"true Some("true")"#,
            r#"true Some("false")"#,
            r#"true Some("[9,8,7]")"#,
            r#"false Some("[9,8,7]")"#,
            r#"false Some("[16,256,2048]")"#,
            r#"false Some("m-near")"#,
            "false None",
            "false None",
            r#"false Some("100.0")"#,
        ]
    );
    let r = w.things.ids.iter().position(|i| &**i == "m-near").unwrap();
    assert_eq!(
        w.things.props[r].get("health"),
        Some(&Value::Float(41.5)),
        "a number stays one"
    );
    s.stop(&mut w);
    assert_eq!(w.to_level(), before);
}

#[test]
fn it_sees_what_is_there() {
    let mut w = world("");
    let (mut s, said) = play(
        &mut w,
        Script {
            start: |h, said| {
                say(said, h.find("monster").join(" "));
                say(said, h.find("logic_state").join(" "));
                say(said, h.find("player").join(" "));
                say(said, h.find("").len().to_string());
                say(
                    said,
                    format!("{:?} {:?}", h.position("m-far"), h.position("b-wall")),
                );
                say(
                    said,
                    format!("{:?} {:?}", h.position("!player9"), h.position("gone")),
                );
                say(said, format!("{:?}", h.value("m-near", "distance:m-far")));
                say(said, format!("{:?}", h.value("m-near", "sees:m-far")));
                say(
                    said,
                    format!(
                        "{:?} {:?}",
                        h.value("gone", "ground"),
                        h.value("m-near", "nearest:logic_relay")
                    ),
                );
                let mut ray = |from, to, ignore: &str| {
                    let hit = h.ray(from, to, ignore);
                    say(
                        said,
                        hit.map_or("clear".into(), |r| {
                            format!("{} {:.2} {:.1?}", r.what, r.distance, r.at)
                        }),
                    );
                };
                let eye = [100.0, 96.0, 0.0];
                ray(eye, [1000.0, 96.0, 0.0], "");
                ray(eye, [1000.0, 96.0, 0.0], "m-near");
                ray(eye, [1000.0, 96.0, 0.0], "b-wall");
                ray([600.0, 96.0, 0.0], [1000.0, 96.0, 0.0], "");
                ray([-200.0, 40.0, 0.0], [200.0, 40.0, 0.0], "");
                ray([-200.0, 40.0, 0.0], [100.0, 40.0, 0.0], "!player");
                ray([0.0, 300.0, 900.0], [0.0, -300.0, 900.0], "");
                ray(eye, eye, "");
                ray(eye, [f64::NAN, 0.0, 0.0], "");
                // One still to be made of walks.
                assert!(!h.walk("!player", 1.0, 0.0, 10.0) && !h.walk("b-wall", 1.0, 0.0, 10.0));
            },
            ..script()
        },
    );
    run(&mut s, &mut w, 1);
    let told = told(&said);
    assert_eq!(
        told[..9],
        [
            "m-near m-far",
            "s-notes",
            "!player",
            "8",
            "Some([800.0, 96.0, 0.0]) Some([500.0, 128.0, 0.0])",
            "None None",
            "Some(\"500.0\")",
            "Some(\"false\")",
            "None Some(\"r-relay\")",
        ]
    );
    let what: Vec<&str> = told[9..]
        .iter()
        .map(|l| l.split(' ').next().unwrap())
        .collect();
    assert_eq!(
        what,
        ["m-near", "b-wall", "m-near", "m-far", "!player", "clear", "b-floor", "clear", "clear"]
    );
    assert_eq!(told[10], "b-wall 392.00 [492.0, 96.0, 0.0]");
    assert_eq!(told[15], "b-floor 300.00 [0.0, 0.0, 900.0]");
}

#[test]
fn a_ray_meets_slopes_and_terrain_where_they_are() {
    use fio_game::Host as _;
    let mut w = world("");
    let mut s = PlaySession::start(&mut w).unwrap();
    let ground = fio_physics::inputs::FlatTerrain {
        height: 37.0,
        solid: true,
    };
    s.grid.set_terrain(Some(Arc::new(ground)));
    let mut h = super::Host {
        s: &mut s,
        world: &mut w,
    };
    let hit = h
        .ray([0.0, 337.0, 900.0], [400.0, -63.0, 900.0], "")
        .unwrap();
    assert_eq!(hit.what, "");
    assert!(
        (hit.at[0] - 300.0).abs() < 1e-3 && (hit.at[1] - 37.0).abs() < 1e-3,
        "{hit:?}"
    );
    // Under it, going up: the ground has one side.
    assert!(h.ray([0.0, 10.0, 900.0], [0.0, 90.0, 900.0], "").is_none());
    s.stop(&mut w);

    // A wedge: half of a cube, cut from edge to edge.
    let plane = |n: [i32; 3], d: f64| format!(r#"{{"n":[{},{},{}],"d":{d}}}"#, n[0], n[1], n[2]);
    let planes = [
        plane([-1, 0, 0], 64.0),
        plane([0, -1, 0], 64.0),
        plane([0, 0, 1], 64.0),
        plane([0, 0, -1], 64.0),
        format!(
            r#"{{"n":[{r},{r},0],"d":0.0}}"#,
            r = std::f64::consts::FRAC_1_SQRT_2
        ),
    ];
    let text = format!(
        r#"{{"version":5,"brushes":[{{"id":"wedge","pos":[0,64,0],"size":[128,128,128],"geometry":{{"planes":[{}]}}}}],
        "things":[{{"type":"playerstart","pos":[900,40,900],"properties":{{"primary":true}}}}]}}"#,
        planes.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    let mut h = super::Host {
        s: &mut s,
        world: &mut w,
    };
    let hit = h.ray([32.0, 300.0, 0.0], [32.0, -10.0, 0.0], "").unwrap();
    assert_eq!(hit.what, "wedge");
    assert!(
        (hit.at[1] - 32.0).abs() < 0.01,
        "on the slope, not on its box: {hit:?}"
    );
}

#[test]
fn it_walks_a_monster_by_its_own_body() {
    let mut w = world("");
    let (mut s, said) = play(
        &mut w,
        Script {
            tick: |h, said, n| {
                assert!(h.walk("m-near", 1.0, 0.0, 120.0));
                assert!(
                    !h.walk("m-near", f64::NAN, 0.0, 120.0) && !h.walk("m-near", 1.0, 0.0, -1.0)
                );
                if n == 1 || n == 60 {
                    say(said, format!("{:.0}", h.position("m-near").unwrap()[0]));
                }
            },
            ..script()
        },
    );
    run(&mut s, &mut w, 60);
    let at: Vec<f64> = told(&said).iter().map(|l| l.parse().unwrap()).collect();
    // The wall's near side is at 492, and it goes no further than its body.
    assert!(
        at[0] > 300.0 && at[0] < 310.0 && at[1] > 380.0 && at[1] < 492.0,
        "{at:?}"
    );
}

#[test]
fn a_command_goes_by_the_maps_gate() {
    let mut w = world("");
    let (mut s, said) = play(
        &mut w,
        Script {
            tick: |h, said, n| {
                if n == 1 {
                    for line in [
                        "give !player ammo 5",
                        " QUIT now",
                        "bind x quit",
                        "",
                        "message hello",
                    ] {
                        say(said, h.command(line).to_string());
                    }
                }
            },
            ..script()
        },
    );
    run(&mut s, &mut w, 2);
    assert_eq!(told(&said), ["true", "false", "false", "false", "true"]);
    assert_eq!(
        s.gameplay.state.console_commands,
        ["give !player ammo 5", "message hello"],
        "a LogicCommand's queue"
    );
}

/// With a game's code the monsters go on about their business while the only
/// player is dead, and leave the body alone; without, they wait.
#[test]
fn monsters_go_on_round_a_dead_player_in_a_game() {
    let one = |id: &str, z: i32, more: &str| {
        format!(
            r#",{{"type":"monster","pos":[-300,96,{z}],"properties":{{"name":"{id}","id":"{id}","health":100,"wake_on_sight":false{more}}}}}"#
        )
    };
    let more = one(
        "m-errand",
        600,
        r#","non_hostile":true,"walk_to":"-900 96 600""#,
    ) + &one("m-hunter", 0, r#","damage":1"#);
    let x = |w: &World, id: &str| {
        let row = (0..w.things.len())
            .find(|&r| &*w.things.ids[r] == id)
            .unwrap();
        w.things.pos[row].to_array()[0]
    };
    for game in [true, false] {
        let mut w = world(&more);
        let mut s = PlaySession::start(&mut w).unwrap();
        if game {
            s.game = Some(Box::new(script()));
        }
        s.players.vitals.health = 0.0;
        s.players.vitals.dead = true;
        run(&mut s, &mut w, 240);
        assert_eq!(x(&w, "m-errand") < -500.0, game);
        assert!(
            (x(&w, "m-hunter") + 300.0).abs() < 1.0,
            "{}",
            x(&w, "m-hunter")
        );
        assert!(s.players.vitals.dead && s.monsters.combat.projectiles.len() == 0);
    }
}

/// Whether a dead player is in pieces is as it was saved, not as it is when
/// the save is loaded.
#[test]
fn a_loaded_player_is_in_pieces_only_if_they_were() {
    let mut w = world("");
    let mut s = PlaySession::start(&mut w).unwrap();
    run(&mut s, &mut w, 1);
    let whole = save(&mut s, &w);
    s.players.vitals.health = 0.0;
    s.players.vitals.dead = true;
    assert!(s.gib_player(&mut w, 0));
    let pieces = save(&mut s, &w);
    load(&mut s, &mut w, &whole);
    assert!(!s.players.vitals.gibbed);
    load(&mut s, &mut w, &pieces);
    assert!(s.players.vitals.dead && s.players.vitals.gibbed);
}

#[test]
fn a_fault_is_told_once_and_the_world_goes_on() {
    let mut w = world("");
    let (mut s, said) = play(
        &mut w,
        Script {
            start: |h, _| {
                h.listen("", "");
                h.log("hello");
            },
            event: |h, said, e| tell(h, said, e),
            breaks_at: 2,
            ..script()
        },
    );
    run(&mut s, &mut w, 5);
    let log = s.take_game_log();
    assert_eq!(log[0], ("Game", "hello".to_string()));
    assert_eq!(log[1].0, "Error");
    assert!(
        log[1].1.contains("game/game.wasm") && log[1].1.contains("unreachable"),
        "{log:?}"
    );
    assert_eq!((log.len(), s.ticks), (2, 5));
    s.fire_input(&mut w, "relay", "Trigger", "");
    run(&mut s, &mut w, 1);
    assert!(told(&said).is_empty() && s.gameplay.state.heard.is_none() && s.game_events.is_empty());
    assert!(
        game_part(&save(&mut s, &w)).is_none(),
        "one that has stopped saves nothing"
    );
}

#[test]
fn a_flood_of_events_is_bounded() {
    let mut w = world("");
    let (mut s, said) = play(
        &mut w,
        Script {
            start: |h, _| h.listen("r-again", "OnTrigger"),
            event: |_, said, _| say(said, "e"),
            ..script()
        },
    );
    run(&mut s, &mut w, 1);
    for _ in 0..super::MOST_EVENTS + 10 {
        s.fire_input(&mut w, "again", "Trigger", "");
    }
    run(&mut s, &mut w, 1);
    assert_eq!(told(&said).len(), super::MOST_EVENTS);
    assert!(s.take_game_log()[0].1.contains("10 events were lost"));
}

#[test]
fn there_is_a_most_that_can_be_listened_to() {
    let mut w = world("");
    let start: fn(&mut dyn Host, &Said) = |h, _| {
        for i in 0..=super::MOST_LISTENS {
            h.listen("r-relay", &format!("o{i}"));
            h.listen("r-relay", &format!("O{i}"));
        }
        h.listen("r-relay", "o1");
    };
    let (mut s, _) = play(&mut w, Script { start, ..script() });
    run(&mut s, &mut w, 1);
    let log = s.take_game_log();
    assert_eq!(log.len(), 2, "the one too many, both times: {log:?}");
    assert!(log[0].0 == "Error" && log[0].1.contains("o16384"));
}

#[test]
fn it_is_called_while_the_level_is_over_too() {
    let mut w = world("");
    let (mut s, said) = play(
        &mut w,
        Script {
            tick: |_, said, n| say(said, n.to_string()),
            ..script()
        },
    );
    run(&mut s, &mut w, 1);
    let change = crate::io_host::LevelChange {
        target_map: None,
        destination_spawn: String::new(),
        generate: false,
        generator_params: None,
    };
    let over = crate::interact::LevelCompleteUi {
        change,
        title: "",
        button_text: "",
    };
    s.gameplay.state.level_complete_ui = Some(over);
    run(&mut s, &mut w, 2);
    assert_eq!(told(&said), ["1", "2", "3"]);
}

/// Walks through all it is given: random numbers, inputs, writes, rays.
fn busy() -> Script {
    Script {
        start: |h, _| h.listen("", "OnTrigger"),
        event: |h, said, e| tell(h, said, e),
        tick: |h, said, n| {
            let monsters = h.find("monster");
            let who = &monsters[(h.random() * monsters.len() as f64) as usize];
            h.set_property(who, "health", &n.to_string());
            if n % 3 == 0 {
                h.input("r-relay", "Trigger", "");
            }
            let from = h.position(who).unwrap();
            let hit = h.ray(from, [-300.0, 20.0 + n as f64, 40.0], who);
            say(
                said,
                format!(
                    "{n} {who} {hit:?} {:?} {}",
                    h.value(who, "sees:player"),
                    h.time()
                ),
            );
        },
        ..script()
    }
}

fn crowd() -> String {
    let one = |i: usize| {
        let (x, z) = (200 + 60 * (i % 20), 100 * (i / 20) as i64 - 900);
        format!(
            r#",{{"type":"monster","pos":[{x},96,{z}],"properties":{{"name":"c{i}","id":"c{i}","health":70}}}}"#
        )
    };
    (0..200).map(one).collect()
}

#[test]
fn a_save_gives_it_back_where_it_was() {
    let mut w = world("");
    let (mut s, said) = play(&mut w, busy());
    run(&mut s, &mut w, 6);
    // Raised after the last telling: the save has it too.
    s.fire_input(&mut w, "again", "Trigger", "");
    let kept = save(&mut s, &w);
    told(&said);
    run(&mut s, &mut w, 6);
    let on = told(&said);
    assert!(
        on.iter().any(|l| l.starts_with("7 r-again.OnTrigger")),
        "{on:?}"
    );

    // Into the same session, and into another.
    load(&mut s, &mut w, &kept);
    run(&mut s, &mut w, 6);
    let mut again = told(&said);
    assert_eq!(again.remove(0), "load 6");
    assert_eq!(again, on);
    let mut w = world("");
    let (mut s, said) = play(&mut w, busy());
    load(&mut s, &mut w, &kept);
    run(&mut s, &mut w, 6);
    let mut again = told(&said);
    assert_eq!(again.remove(0), "load 6", "and not started");
    assert_eq!(again, on);
}

#[test]
fn saves_load_with_and_without_a_game() {
    let mut w = world("");
    let (mut s, _) = play(&mut w, busy());
    run(&mut s, &mut w, 4);
    let with = save(&mut s, &w);
    s.stop(&mut w);
    let mut s = PlaySession::start(&mut w).unwrap();
    run(&mut s, &mut w, 4);
    let without = save(&mut s, &w);
    assert!(game_part(&with).is_some() && game_part(&without).is_none());
    // No game here: its part is kept, for the next save.
    load(&mut s, &mut w, &with);
    run(&mut s, &mut w, 2);
    assert_eq!(game_part(&save(&mut s, &w)), game_part(&with));
    // And for a game that comes.
    let game = busy();
    let said = game.said.clone();
    s.game = Some(Box::new(game));
    run(&mut s, &mut w, 1);
    assert_eq!(told(&said)[0], "load 4");
    // A save from before there was one: the game goes on.
    load(&mut s, &mut w, &without);
    run(&mut s, &mut w, 1);
    assert!(told(&said).last().unwrap().starts_with("6 "));
    s.stop(&mut w);
    let (mut s, said) = play(
        &mut w,
        Script {
            start: |_, said| say(said, "start"),
            ..script()
        },
    );
    load(&mut s, &mut w, &without);
    run(&mut s, &mut w, 1);
    assert_eq!(told(&said), ["start"]);
}

#[test]
fn the_same_whatever_the_core_count() {
    let play_it = || {
        let mut w = world(&crowd());
        let (mut s, said) = play(&mut w, busy());
        run(&mut s, &mut w, 60);
        (
            told(&said),
            fio_json::dumps_compact(&Value::Object(save(&mut s, &w))),
        )
    };
    let one = fio_par::with_threads(1, play_it);
    let many = fio_par::with_threads(4, play_it);
    assert!(one.0.len() > 60);
    assert_eq!(one.0, many.0);
    assert!(one.1 == many.1, "savegames");
}

#[test]
fn a_game_that_asks_for_nothing_changes_nothing() {
    let play_it = |game: bool| {
        let mut w = world(&crowd());
        let mut s = PlaySession::start(&mut w).unwrap();
        if game {
            s.game = Some(Box::new(Script {
                tick: |h, _, _| {
                    h.random();
                },
                ..script()
            }));
        }
        run(&mut s, &mut w, 60);
        let mut save = save(&mut s, &w);
        let rust = save
            .get_mut("runtime")
            .and_then(|r| r.as_object_mut()?.get_mut("rust")?.as_object_mut());
        assert_eq!(rust.unwrap().remove("game").is_some(), game);
        let sounds = format!("{:?} {:?}", s.take_sounds(), s.monsters.combat);
        (fio_json::dumps_compact(&Value::Object(save)), sounds)
    };
    assert!(play_it(false) == play_it(true));
}

#[test]
fn what_streaming_has_put_away_answers_as_if_it_were_here() {
    let far = |i: i64| {
        let props = format!(
            r#"{{"type":"monster","name":"f{i}","id":"f{i}","health":{}}}"#,
            50 + i
        );
        format!(
            r#",{{"type":"monster","pos":[{},96,0],"properties":{props}}}"#,
            6000 + 512 * i
        )
    };
    let more = format!(
        r#",{{"type":"BigWorld","pos":[0,0,0],"properties":{{"type":"BigWorld","name":"big","id":"big","activation_radius":1024.0,"deactivation_radius":1280.0}}}}{}"#,
        (0..12).map(far).collect::<String>()
    );
    let play_it = |disk: bool| {
        let mut w = world(&more);
        let (mut s, said) = play(
            &mut w,
            Script {
                tick: |h, said, n| {
                    if n != 40 {
                        return;
                    }
                    say(said, h.find("monster").join(" "));
                    say(said, format!("{:?}", h.position("f3")));
                    say(
                        said,
                        format!(
                            "{:?} {:?}",
                            h.property("f3", "health"),
                            h.property("f3", "hidden")
                        ),
                    );
                    say(said, format!("{:?}", h.value("f4", "distance:f5")));
                    say(
                        said,
                        format!(
                            "{} {:?}",
                            h.set_property("f6", "health", "7"),
                            h.property("f6", "health")
                        ),
                    );
                    say(
                        said,
                        format!(
                            "{} {:?}",
                            h.set_property("f6", "hidden", "true"),
                            h.property("f6", "hidden")
                        ),
                    );
                    say(said, h.input("f7", "Kill", "").to_string());
                },
                ..script()
            },
        );
        let options = PagingOptions {
            store: crate::streaming::page_store::StoreOptions {
                dir: std::env::temp_dir().join("fio-game-host-tests"),
                ..Default::default()
            },
            map: None,
        };
        assert!(!disk || s.stream_from_disk(&w, &options));
        run(&mut s, &mut w, 39);
        assert_eq!(w.away() > 0, disk);
        run(&mut s, &mut w, 60);
        s.whole_world(&mut w);
        let saved = fio_json::dumps_compact(save(&mut s, &w).get("level").unwrap());
        (told(&said), saved)
    };
    let (here, away) = (play_it(false), play_it(true));
    assert_eq!(
        here.0[2], r#"Some("53") None"#,
        "as the map has it, not as parked"
    );
    assert_eq!(here.0, away.0);
    assert!(here.1 == away.1);
}

/// Keeps all that a game may, and says how long the giving of it took.
struct Keeper(Vec<u8>, Said);

impl Game for Keeper {
    fn start(&mut self, _: &mut dyn Host) {}
    fn tick(&mut self, _: &mut dyn Host, _: f64) {}
    fn event(&mut self, _: &mut dyn Host, _: &Event) {}
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        hit.damage
    }
    fn minds_hits(&self) -> bool {
        false
    }
    fn save(&mut self) -> Vec<u8> {
        self.0.clone()
    }
    fn load(&mut self, _: &mut dyn Host, state: &[u8]) {
        assert!(self.0 == state, "{} bytes of {}", state.len(), self.0.len());
        say(&self.1, "whole");
    }
    fn take_fault(&mut self) -> Option<String> {
        None
    }
    fn running(&self) -> bool {
        true
    }
}

/// Through a file of each kind of save, as the application writes and reads
/// them: whole, and written once. The times are for the largest state.
fn kept_whole(bytes: usize) {
    let mut seed = 5u64;
    let state: Vec<u8> = (0..bytes)
        .map(|_| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 56) as u8
        })
        .collect();
    let mut w = world("");
    let mut base = w.to_level();
    doc::forget_runtime_data(&mut base);
    let mut s = PlaySession::start(&mut w).unwrap();
    let said = Said::default();
    s.game = Some(Box::new(Keeper(state, said.clone())));
    run(&mut s, &mut w, 2);
    let dir = std::env::temp_dir().join(format!("fio-game-saves-{bytes}-{}", std::process::id()));
    for mode in [
        doc::SAVE_MODE_FULL,
        doc::SAVE_MODE_DELTA,
        doc::SAVE_MODE_BOTH,
        doc::WORLD_MODE_BIGWORLD,
    ] {
        let ms = |t: std::time::Instant| format!("{:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        let path = dir.join(format!("{mode}.fiosave"));
        let big = mode == doc::WORLD_MODE_BIGWORLD;
        let t = std::time::Instant::now();
        let mut identity = None;
        let (full, changed) = if big {
            let ((full, base, id), kept) =
                s.capture_apart(|s| s.capture_cells(&w, "m.json", "2026-12-23T10:00:00"));
            identity = Some(id);
            ((full, kept), base)
        } else {
            (s.capture_apart(|s| save(s, &w)), Value::Null)
        };
        let captured = ms(t);
        let t = std::time::Instant::now();
        let (mut full, kept) = full;
        kept.put_in(&mut full);
        let encoded = ms(t);
        assert!(
            game_part(&full) == game_part(&save(&mut s, &w)),
            "as when it is not kept apart"
        );
        let t = std::time::Instant::now();
        let made = match &identity {
            Some(id) => doc::bigworld_save(full, &changed, id.clone()),
            None => doc::with_mode(full, mode, Some(&base)),
        };
        doc::write(&path, &made).unwrap();
        let written = ms(t);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text.matches(r#""state": ""#).count(),
            1,
            "{mode}: written once"
        );
        assert!(text.len() > bytes / 3 * 4 && text.len() < bytes / 3 * 4 + 200_000);
        let t = std::time::Instant::now();
        let read = doc::read(&path).unwrap();
        let plan = match &identity {
            Some(id) => doc::plan_bigworld(read, id, false),
            None => doc::plan(read, Some(&base), "m.json", false),
        };
        let plan = plan.unwrap();
        let planned = ms(t);
        let t = std::time::Instant::now();
        s.restore_save(&mut w, plan);
        println!("{mode}: captured {captured}, made text {encoded}, written {written}, read {planned}, restored {}", ms(t));
        assert_eq!(told(&said), ["whole"], "{mode}");
        run(&mut s, &mut w, 1);
    }
    assert_eq!(s.take_game_log(), []);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn every_kind_of_save_keeps_all_of_it_once() {
    kept_whole(1);
    kept_whole(300_001);
}

/// Some seconds unoptimised; `--ignored --nocapture` for the times.
#[test]
#[ignore = "large"]
fn sixteen_megabytes_are_kept() {
    kept_whole(16 << 20);
}

#[test]
fn a_damaged_part_of_a_save_is_said_and_the_world_goes_on() {
    let mut w = world("");
    let (mut s, said) = play(&mut w, busy());
    run(&mut s, &mut w, 3);
    let mut kept = save(&mut s, &w);
    let game = kept.get_mut("runtime").and_then(|r| {
        r.as_object_mut()?
            .get_mut("rust")?
            .as_object_mut()?
            .get_mut("game")
    });
    game.unwrap()
        .as_object_mut()
        .unwrap()
        .insert("state", Value::Str("%%%%".into()));
    told(&said);
    load(&mut s, &mut w, &kept);
    run(&mut s, &mut w, 1);
    assert!(s.take_game_log()[0].1.contains("damaged"));
    assert!(told(&said).iter().all(|l| !l.starts_with("load")));
}

/// Asked about hits, and one that sets some off itself: the session lends it
/// out for the one, and has it out for the other.
struct Judge {
    said: Said,
    fault_at: usize,
    asked: usize,
    fault: Option<String>,
}

impl Game for Judge {
    fn start(&mut self, h: &mut dyn Host) {
        h.listen("", "OnExploded");
        h.listen("m-awake", "");
    }
    fn tick(&mut self, h: &mut dyn Host, _: f64) {
        if (h.time() / TICK_DT).round() == 3.0 {
            say(
                &self.said,
                format!("own {}", h.input("p-own", "Explode", "")),
            );
            say(
                &self.said,
                format!("left {:?}", h.property("m-awake", "health")),
            );
        }
    }
    fn event(&mut self, _: &mut dyn Host, e: &Event) {
        if let Event::Output { source, output, .. } = e {
            say(&self.said, format!("{source}.{output}"));
        }
    }
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        self.asked += 1;
        if self.asked == self.fault_at {
            self.fault = Some("out of fuel".into());
        }
        say(&self.said, format!("asked {} {}", hit.victim, hit.kind));
        1.0
    }
    fn minds_hits(&self) -> bool {
        true
    }
    fn save(&mut self) -> Vec<u8> {
        Vec::new()
    }
    fn load(&mut self, _: &mut dyn Host, _: &[u8]) {}
    fn take_fault(&mut self) -> Option<String> {
        self.fault.take()
    }
    fn running(&self) -> bool {
        self.fault_at == 0 || self.asked < self.fault_at
    }
}

#[test]
fn it_is_asked_about_hits_but_not_about_those_of_its_own_calls() {
    let barrel = |id: &str, x: i32| {
        format!(
            r#",{{"type":"prop_physics","pos":[{x},40,60],"properties":{{"type":"prop_physics","name":"{id}","id":"{id}","explosive":true,"explosion_damage":30,"explosion_radius":200.0,"explosion_force":0.0,"burn_time":0.0,"debris":0,"scorch":false}}}}"#
        )
    };
    let more = barrel("p-own", 300)
        + r#",{"type":"monster","pos":[300,96,0],"properties":{"name":"awake","id":"m-awake","health":70,"wake_on_sight":false,"triggered":true}}"#;
    for fault_at in [0, 1] {
        let mut w = world(&more);
        let mut s = PlaySession::start(&mut w).unwrap();
        let said = Said::default();
        s.game = Some(Box::new(Judge {
            said: said.clone(),
            fault_at,
            asked: 0,
            fault: None,
        }));
        run(&mut s, &mut w, 2);
        told(&said);
        run(&mut s, &mut w, 2);
        let now = told(&said);
        assert_eq!(now[0], "own true");
        assert!(
            now[1].starts_with("left Some(") && now[1] != r#"left Some("70")"#,
            "it was hurt, {now:?}"
        );
        assert!(
            !now.iter().any(|l| l.starts_with("asked")),
            "in the middle of its own call: {now:?}"
        );
        assert!(s.game.is_some());
        // Another's blow, between ticks, by the same way.
        let near = w
            .things
            .handle(w.things.ids.iter().position(|i| &**i == "m-awake").unwrap());
        s.hurt_monster(
            &mut w,
            near,
            5,
            fio_ai::blow::Blow::new("command", fio_ai::blow::By::Nobody),
        );
        run(&mut s, &mut w, 2);
        let now = told(&said);
        assert_eq!(
            now.iter().filter(|l| *l == "asked m-awake command").count(),
            1,
            "{now:?}"
        );
        let game = s.game.as_ref().expect("given back");
        assert_eq!(game.running(), fault_at == 0);
        let log = s.take_game_log();
        assert_eq!(log.len(), fault_at, "told once: {log:?}");
        s.hurt_monster(
            &mut w,
            near,
            5,
            fio_ai::blow::Blow::new("command", fio_ai::blow::By::Nobody),
        );
        run(&mut s, &mut w, 2);
        assert_eq!(
            told(&said).is_empty(),
            fault_at == 1,
            "one that stopped is not asked"
        );
        assert!(s.take_game_log().is_empty());
    }
}

/// Long values are counted as well as many: what waits for the game to be
/// told stays small.
#[test]
fn events_with_long_values_are_bounded_too() {
    let mut game = script();
    game.start = |host, _| host.listen("", "OnLong");
    let mut w = world("");
    let (mut s, _) = play(&mut w, game);
    run(&mut s, &mut w, 1);
    let long = "x".repeat(60_000);
    let size = |s: &PlaySession| {
        let of = |e: &Event| match e {
            Event::Output { value, .. } => value.len(),
            Event::Key { .. } => 0,
        };
        s.game_events.iter().map(of).sum::<usize>()
    };
    // Over many tellings within the tick, as its own calls raise them.
    for _ in 0..4 {
        let heard = s.gameplay.state.heard.as_mut().unwrap();
        (0..500).for_each(|_| heard.push("notes", "onlong", Some(&long), String::new()));
        s.hear_outputs();
    }
    assert!(size(&s) > 1_000_000 && size(&s) <= 4 << 20, "{}", size(&s));
    let lost: String = s.take_game_log().into_iter().map(|(_, l)| l).collect();
    assert!(lost.contains("events were lost"), "{lost}");
    // Nor by a save made by hand.
    let save = save(&mut s, &w);
    let mut save = fio_json::dumps_compact(&Value::Object(save));
    let one = format!(r#"["notes","onlong","{long}",""]"#);
    assert!(save.contains(&one));
    save = save.replacen(&one, &vec![one.as_str(); 200].join(","), 1);
    load(
        &mut s,
        &mut w,
        fio_json::parse(&save).unwrap().as_object().unwrap(),
    );
    assert!(size(&s) > 1_000_000 && size(&s) <= 4 << 20, "{}", size(&s));
    // And they are told of again once those have been.
    run(&mut s, &mut w, 1);
    run(&mut s, &mut w, 1);
    s.gameplay
        .state
        .heard
        .as_mut()
        .unwrap()
        .push("notes", "onlong", Some("short"), String::new());
    s.hear_outputs();
    assert_eq!(s.game_events.len(), 1);
}

/// A clock written by hand stops nothing.
#[test]
fn a_clock_from_a_spoilt_save_goes_on() {
    let mut game = script();
    game.tick = |host, said, _| say(said, format!("{}", host.time() >= 0.0));
    let mut w = world("");
    let (mut s, said) = play(&mut w, game);
    run(&mut s, &mut w, 1);
    let save = fio_json::dumps_compact(&Value::Object(save(&mut s, &w)));
    let clock = r#""game":{"ticks":1,"#;
    assert!(save.contains(clock));
    for ticks in [
        "-1",
        "-9223372036854775808",
        "9223372036854775807",
        "1e300",
        "\"x\"",
    ] {
        let spoilt = save.replacen(clock, &format!(r#""game":{{"ticks":{ticks},"#), 1);
        load(
            &mut s,
            &mut w,
            fio_json::parse(&spoilt).unwrap().as_object().unwrap(),
        );
        told(&said);
        run(&mut s, &mut w, 1);
        run(&mut s, &mut w, 1);
        assert_eq!(told(&said), ["true", "true"], "{ticks}");
    }
}

/// No more objects are named than the game is given.
#[test]
fn a_list_of_everything_is_no_longer_than_it_may_be() {
    let mut w = world("");
    let extra = fio_game::limits::FOUND + 50;
    let one = w.things.ids[1].clone();
    let kind = w.things.kind[1].clone();
    w.things.ids.extend((0..extra).map(|_| one.clone()));
    w.things.kind.extend((0..extra).map(|_| kind.clone()));
    let (mut s, _) = play(&mut w, script());
    let kind = w.things.kinds[1];
    w.things.kinds.extend((0..extra).map(|_| kind));
    let mut host = crate::game_host::Host {
        s: &mut s,
        world: &mut w,
    };
    assert_eq!(host.find("").len(), fio_game::limits::FOUND);
    assert_eq!(host.find("monster").len(), fio_game::limits::FOUND);
}

/// What a list would hold, told before it is made.
#[test]
fn a_count_is_what_a_find_would_find() {
    let mut w = world("");
    let (mut s, _) = play(&mut w, script());
    let mut host = crate::game_host::Host {
        s: &mut s,
        world: &mut w,
    };
    for kind in [
        "",
        "_",
        "brush",
        "BRUSH",
        "monster",
        "Logic_State",
        "logicstate",
        "player",
        "nothing",
    ] {
        assert_eq!(host.count(kind), host.find(kind).len(), "{kind}");
    }
    assert!(host.count("") > 3);
}

/// What the engine keeps for itself, and where the project lies on this
/// computer, are not told.
#[test]
fn a_game_reads_neither_the_engines_own_keys_nor_the_projects_path() {
    let root = std::env::temp_dir().join(format!("fio-game-path-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let at = root.to_str().unwrap().replace('\\', "/");
    let more = format!(
        r#",{{"type":"light","pos":[0,0,0],"properties":{{"type":"light","name":"lamp","id":"l-lamp","_kept":"mine","icon":"{at}/assets/a.png","words":"see {at}/b","many":["{at}/c"],"plain":"assets/d.png"}}}}"#
    );
    let mut w = world(&more);
    let mut game = script();
    game.start = |host, said| {
        host.listen("notes", "OnTold");
        for key in ["_kept", "icon", "words", "many", "plain"] {
            say(said, format!("{key}: {:?}", host.property("l-lamp", key)));
            say(
                said,
                format!("{key}: {:?}", host.value("l-lamp", &format!("prop:{key}"))),
            );
        }
    };
    game.event = tell;
    let (mut s, said) = play(&mut w, game);
    s.root = root.clone();
    run(&mut s, &mut w, 1);
    let expected = [
        "_kept: None",
        "_kept: None",
        "icon: Some(\"assets/a.png\")",
        "icon: Some(\"assets/a.png\")",
        "words: Some(\"see b\")",
        "words: Some(\"see b\")",
        "many: Some(\"[\\\"c\\\"]\")",
        "many: None",
        "plain: Some(\"assets/d.png\")",
        "plain: Some(\"assets/d.png\")",
    ];
    assert_eq!(told(&said), expected);
    // Nor with what a wire brings.
    s.gameplay.state.heard.as_mut().unwrap().push(
        "notes",
        "ontold",
        Some(&format!("{at}/e.png")),
        String::new(),
    );
    run(&mut s, &mut w, 1);
    assert_eq!(told(&said), ["2 notes.ontold(e.png) by "]);
    std::fs::remove_dir_all(&root).unwrap();
}
