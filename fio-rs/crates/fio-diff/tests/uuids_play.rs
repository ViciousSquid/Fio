//! UUIDs in Play: what refers to an object finds that object, by its UUID,
//! whatever has come, gone or been put on the disk since.

use fio_json::{Map, Value};
use fio_logic::groups::GroupScene;
use fio_sim::index::EntityIndex;
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_sim::streaming::page_store::StoreOptions;
use fio_sim::streaming::paging::PagingOptions;
use fio_world::{ObjectRef, World};

const A: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const B: &str = "aaaaaaaa-0000-4000-8000-000000000002";
const FAR: &str = "aaaaaaaa-0000-4000-8000-00000000000f";
const ROOM: &str = "aaaaaaaa-0000-4000-8000-0000000000aa";

fn root() -> std::path::PathBuf {
    fio_diff::workspace_root().join("..")
}

fn play(text: &str) -> (World, PlaySession) {
    let mut w =
        fio_diff::load_world_doc(&fio_json::parse(text).expect("the map")).expect("it loads");
    let s = PlaySession::start_in(&mut w, &root()).expect("Play starts");
    (w, s)
}

fn thing(kind: &str, props: &str, wires: &str) -> String {
    format!(
        r#"{{"type": "{kind}", "pos": [0, 9, 0], "properties": {{{props}}}, "io_connections": [{wires}]}}"#
    )
}

fn wire(name: &str, id: &str, input: &str, value: &str, delay: f64) -> String {
    format!(
        r#"{{"output": "OnTrigger", "target": "{name}", "target_id": "{id}", "input": "{input}", "parameter": "{value}", "delay": {delay}}}"#
    )
}

fn map(brushes: &str, things: &[String], more: &str) -> String {
    let start = r#"{"type": "playerstart", "pos": [0, 99, 0], "properties": {"name": "start"}}"#
        .to_string();
    let things: Vec<String> = std::iter::once(start)
        .chain(things.iter().cloned())
        .collect();
    format!(
        r#"{{"version": 5, "brushes": [{brushes}], "things": [{}]{more}}}"#,
        things.join(",")
    )
}

fn by_id<'w>(w: &'w World, id: &str) -> &'w Map {
    match w.lookup_id(id).expect("it is in the map") {
        ObjectRef::Brush(h) => w.brushes.record(h).unwrap(),
        ObjectRef::Thing(h) => &w.things.props[w.things.row(h).unwrap()],
    }
}

fn is_on(w: &World, id: &str) -> bool {
    by_id(w, id).get("state").and_then(Value::as_str) == Some("on")
}

fn lamp(id: &str, name: &str) -> String {
    thing(
        "light",
        &format!(r#""id": "{id}", "name": "{name}", "state": "off""#),
        "",
    )
}

/// Python drops by name, so one relay's cancels another's. Rust only.
#[test]
fn a_relay_cancels_its_own_events_not_its_namesakes() {
    let relay = |id: &str, to: &str| {
        thing(
            "logicrelay",
            &format!(r#""id": "{id}", "name": "relay""#),
            &wire("", to, "TurnOn", "", 0.1),
        )
    };
    let (r1, r2) = (A.replace("aaaa", "bbbb"), B.replace("aaaa", "bbbb"));
    let go = thing(
        "logicrelay",
        r#""name": "go""#,
        &[
            wire("", &r1, "Trigger", "", 0.0),
            wire("", &r2, "Trigger", "", 0.0),
            wire("", &r1, "CancelPending", "", 0.0),
        ]
        .join(","),
    );
    let (mut w, mut s) = play(&map(
        "",
        &[lamp(A, "a"), lamp(B, "b"), relay(&r1, A), relay(&r2, B), go],
        "",
    ));
    s.fire_input(&mut w, "go", "Trigger", "");
    for _ in 0..30 {
        s.step(&mut w, &TickInput::default());
    }
    assert_eq!((is_on(&w, A), is_on(&w, B)), (false, true));
}

/// Two gates of one name, each with its own two wires: each opens at two.
/// (Python has each wait for all four.) Rust only.
#[test]
fn a_gate_waits_for_the_wires_that_reach_it() {
    let (g1, g2) = (A.replace("aaaa", "cccc"), B.replace("aaaa", "cccc"));
    let gate = |id: &str, to: &str| {
        thing(
            "logicgate",
            &format!(r#""id": "{id}", "name": "gate", "gate_type": "AND", "mode": "AND""#),
            &wire("", to, "TurnOn", "", 0.0),
        )
    };
    let key = |name: &str, to: &str| {
        thing(
            "logicrelay",
            &format!(r#""name": "{name}""#),
            &wire("gate", to, "Trigger", "", 0.0),
        )
    };
    let things = [
        lamp(A, "a"),
        lamp(B, "b"),
        gate(&g1, A),
        gate(&g2, B),
        key("k1", &g1),
        key("k2", &g1),
        key("k3", &g2),
        key("k4", &g2),
    ];
    let (mut w, mut s) = play(&map("", &things, ""));
    s.fire_input(&mut w, "k1", "Trigger", "");
    assert!(!is_on(&w, A), "one of two");
    s.fire_input(&mut w, "k2", "Trigger", "");
    assert!(is_on(&w, A), "both of its own");
    assert!(!is_on(&w, B), "the other has had none");
}

/// A LogicState a LogicSpawner makes holds values, as one of the map does.
#[test]
fn a_logic_state_made_in_play_works() {
    let spawner = thing(
        "logicspawner",
        r#""name": "spawner", "spawn_type": "LogicState", "spawn_properties": {"name": "score"}, "max_spawns": 0"#,
        "",
    );
    let (mut w, mut s) = play(&map("", &[spawner], ""));
    s.fire_input(&mut w, "spawner", "Spawn", "");
    s.fire_input(&mut w, "score", "SetValue", "kills=3");
    let r = (0..w.things.len())
        .find(|&r| &*w.things.kind[r] == "logicstate")
        .expect("spawned");
    assert!(
        fio_format::ids::is_official(&w.things.ids[r]),
        "with a UUID: {}",
        w.things.ids[r]
    );
    let id = w.things.ids[r].to_string();
    // The save has what it holds.
    s.changes_here(&mut w);
    let save = format!("{:?}", s.capture_save(&w, "m.json", "2026-12-22T10:00:00"));
    assert!(save.contains(&id) && save.contains("kills"), "{save}");
}

/// What a group's name or UUID means, against the port of Python's walk
/// over the whole map; and an index told of one new thing at a time against
/// one built anew.
#[test]
fn groups_and_new_things_are_found_as_by_a_walk() {
    let brush = |n: usize, id: &str, group: &str| {
        format!(
            r#"{{"id": "{id}", "name": "b{n}", "pos": [{}, 0, 0], "size": [8, 8, 8], "brush_group": "{group}"}}"#,
            n * 64
        )
    };
    let (b1, b2, b3) = (
        A.replace("aaaa", "dddd"),
        B.replace("aaaa", "dddd"),
        FAR.replace("aaaa", "dddd"),
    );
    let brushes = [
        brush(1, &b1, "Hall"),
        brush(2, &b2, ""),
        brush(3, &b3, " Room "),
    ]
    .join(",");
    let groups = format!(
        r#", "visgroups": [{{"id": "{ROOM}", "name": "Room", "ids": ["{B}", "{b2}", "{b1}", "{A}", "gone"]}}, {{"id": "{FAR}", "name": "Empty", "ids": []}}, {{"id": "{b3}x", "name": "Room", "ids": ["{b1}"]}}]"#
    );
    let (mut w, _s) = play(&map(&brushes, &[lamp(A, "a"), lamp(B, "b")], &groups));
    let mut index = EntityIndex::default();
    index.rebuild(&w);
    let index = &index;
    let (brushes, things) = (index.brush_list(&w), index.thing_list(&w));
    let walk = GroupScene {
        visgroups: &index.visgroups,
        brushes: &brushes,
        things: &things,
    };
    for (name, id) in [
        ("", ROOM),
        ("Room", ""),
        (" Room ", "no"),
        ("Hall", ""),
        ("", FAR),
        ("Empty", ""),
        ("None", ""),
        ("", ""),
        ("", A),
    ] {
        assert_eq!(
            index.find_group(&w, name, id),
            walk.resolve(name, id),
            "{name:?} {id:?}"
        );
    }
    assert_eq!(index.find_group(&w, "", ROOM).unwrap().len(), 4);

    let mut told = EntityIndex::default();
    told.rebuild(&w);
    for i in 0..4 {
        let kind = ["light", "pathnode", "monster", "logictimer"][i];
        let rec = fio_json::parse(&thing(
            kind,
            &format!(r#""name": "n{}""#, i % 3),
            &wire("a", A, "TurnOn", "", 0.0),
        ))
        .unwrap();
        let h = w.add_thing_record(rec.as_object().unwrap());
        told.added(&w, h);
    }
    let mut anew = EntityIndex::default();
    anew.rebuild(&w);
    assert_eq!(told.name_cache, anew.name_cache);
    assert_eq!(
        (&told.thing_order, told.epoch),
        (&anew.thing_order, anew.epoch)
    );
    assert_eq!(
        (&told.path_nodes, &told.monsters, &told.timer_things),
        (&anew.path_nodes, &anew.monsters, &anew.timer_things)
    );
    let e = |i: &EntityIndex, r: usize| i.lookup(ObjectRef::Thing(w.things.handle(r))).unwrap();
    for r in 0..w.things.len() {
        assert_eq!(
            told.connections(e(&told, r)).len(),
            anew.connections(e(&anew, r)).len()
        );
    }
}

/// Big World: far objects go to the disk and come back, a wire by UUID
/// reaches one far away, late; and every object has the UUID it had.
#[test]
fn streaming_keeps_every_uuid_and_wires_reach_what_is_far() {
    let text =
        fio_format::pack_maps::read(&root().join("maps/Office_1970s.json")).expect("the map");
    let mut doc = fio_json::parse_bytes(&text).expect("JSON");
    let far = fio_json::parse(&format!(
        r#"{{"type": "light", "pos": [9000, 64, 9000], "properties": {{"id": "{FAR}", "name": "far lamp", "state": "off"}}, "io_connections": []}}"#
    ));
    // By its UUID alone: the wire's name is nobody's.
    let relay = fio_json::parse(&thing(
        "logicrelay",
        r#""name": "go""#,
        &wire("nobody", FAR, "TurnOn", "", 1.0),
    ));
    let things = doc
        .as_object_mut()
        .unwrap()
        .get_mut("things")
        .and_then(Value::as_array_mut)
        .unwrap();
    things.extend([far.unwrap(), relay.unwrap()]);
    let mut w = fio_diff::load_world_doc(&doc).expect("it loads");
    let ids = |w: &World| -> Vec<Box<str>> {
        w.brushes.ids.iter().chain(&w.things.ids).cloned().collect()
    };
    let (before, nb, nt) = (ids(&w), w.brushes.len(), w.things.len());
    let unique: std::collections::HashSet<_> = before.iter().collect();
    assert_eq!(unique.len(), before.len(), "one each");
    let mut s = PlaySession::start_in(&mut w, &root()).expect("Play starts");
    let options = PagingOptions {
        store: StoreOptions {
            dir: std::env::temp_dir().join("fio-uuids-play"),
            ..Default::default()
        },
        map: None,
    };
    assert!(s.stream_from_disk(&w, &options));
    let mut away = 0;
    for t in 0..240 {
        let x = if t < 120 {
            t as f32 * 50.0
        } else {
            (240 - t) as f32 * 50.0
        };
        s.players.body.pos = [x, 260.0, x * 0.5].into();
        if t == 100 {
            s.fire_input(&mut w, "go", "Trigger", "");
        }
        s.step(&mut w, &TickInput::default());
        away = away.max(w.away());
        if t % 40 == 0 {
            assert!(
                ids(&w)[..nb] == before[..nb] && w.things.ids[..nt] == before[nb..],
                "tick {t}"
            );
            for (r, id) in w.brushes.ids.iter().enumerate() {
                assert_eq!(
                    w.lookup_id(id),
                    Some(ObjectRef::Brush(w.brushes.handle(r))),
                    "tick {t}"
                );
            }
        }
    }
    assert!(away > 2500, "{away} went to the disk");
    assert!(is_on(&w, FAR), "the wire found it by its UUID");
    s.stop(&mut w);
    assert_eq!(ids(&w), before);
    let records = w.brushes.records.iter().chain(&w.things.props);
    let written: Vec<Box<str>> = records
        .map(|r| r.get("id").and_then(Value::as_str).unwrap_or("").into())
        .collect();
    assert_eq!(written, before, "and the records say so too");
}
