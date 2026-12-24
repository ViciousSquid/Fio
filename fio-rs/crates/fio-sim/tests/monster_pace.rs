//! Monsters by the tier the streaming gives them (`fio_ai::pace`): near ones
//! step every AI step, active and distant ones now and then with the time
//! they are owed, parked ones not at all. Walkers on a floor, the player at
//! the origin and then a little further off.

use fio_json::Value;
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};

/// Where the walkers start, along z: near, active, distant once the player
/// has moved, parked.
const WALKERS: [(&str, i32); 4] = [
    ("near", -500),
    ("active", -1500),
    ("distant", -2040),
    ("parked", -9000),
];

fn play(streams: bool) -> (World, PlaySession) {
    let mut things = vec![
        r#"{"type":"playerstart","pos":[0,48,0],"properties":{"id":"start","primary":true}}"#
            .to_string(),
    ];
    things.push(format!(
        r#"{{"type":"bigworldsettings","pos":[0,32,0],"properties":{{"id":"bw","enabled":{streams},"activation_radius":2048.0,"deactivation_radius":3072.0,"sim_near_radius":1024.0}}}}"#
    ));
    for (name, z) in WALKERS {
        things.push(format!(r#"{{"type":"path_node","pos":[4000,96,{z}],"properties":{{"id":"n{name}","name":"N{name}"}}}}"#));
        things.push(format!(
            r#"{{"type":"monster","pos":[0,96,{z}],"properties":{{"id":"{name}","name":"{name}","wake_on_sight":false,"non_hostile":true,"patrol":true,"patrol_target":"N{name}","sprite_width":128,"sprite_height":192}}}}"#
        ));
    }
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","pos":[0,-8,0],"size":[32768,16,32768]}}],"things":[{}]}}"#,
        things.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    // Off a little, so that the third walker's cell is let go of slowly.
    for _ in 0..10 {
        s.players[0].body.pos.z = 900.0;
        s.tick_on(&mut w);
    }
    (w, s)
}

fn walker(w: &World, name: &str) -> Handle {
    let id = |r: &usize| w.things.props[*r].get("id").and_then(Value::as_str) == Some(name);
    w.things.handle((0..w.things.len()).find(id).unwrap())
}

/// Ten seconds: how far each walked, in how many steps, and its tier.
fn walk(streams: bool) -> Vec<(f64, usize, i64)> {
    let (mut w, mut s) = play(streams);
    let of = WALKERS.map(|(name, _)| walker(&w, name));
    let x = |w: &World, h| w.things.pos[w.things.row(h).unwrap()].x;
    let from = of.map(|h| x(&w, h));
    let (mut last, mut steps) = (from, [0; 4]);
    for _ in 0..600 {
        s.tick_on(&mut w);
        for (i, &h) in of.iter().enumerate() {
            let now = x(&w, h);
            steps[i] += usize::from(now != last[i]);
            last[i] = now;
        }
    }
    let tier = |h| {
        w.things.props[w.things.row(h).unwrap()]
            .get("_sim_tier")
            .and_then(Value::as_i64)
            .unwrap_or(0)
    };
    (0..4)
        .map(|i| (last[i] - from[i], steps[i], tier(of[i])))
        .collect()
}

#[test]
fn far_monsters_step_less_often_and_walk_as_far() {
    let (whole, streamed) = (walk(false), walk(true));
    println!("{whole:?}\n{streamed:?}");
    assert!(
        whole.iter().all(|m| m.1 == 300 && m.2 == 0 && m.0 > 800.0),
        "{whole:?}"
    );
    assert_eq!(
        streamed.iter().map(|m| m.2).collect::<Vec<_>>(),
        [0, 1, 2, 3],
        "their tiers"
    );
    assert_eq!(
        streamed.iter().map(|m| m.1).collect::<Vec<_>>(),
        [300, 150, 50, 0],
        "their steps"
    );
    assert_eq!(streamed[0].0, whole[0].0, "near: just as without tiers");
    for i in [1, 2] {
        // At most one long step between them: a fifth of a second's walk.
        assert!(
            (streamed[i].0 - whole[i].0).abs() <= 18.1,
            "{:?} {:?}",
            streamed[i],
            whole[i]
        );
    }
}

#[test]
fn a_parked_monster_is_not_written_to_and_walks_on_when_it_is_near() {
    let (mut w, mut s) = play(true);
    let h = walker(&w, "parked");
    let (row, at) = (w.things.row(h).unwrap(), -9000.0);
    let before = (w.things.revision[row], w.things.pos[row]);
    for _ in 0..300 {
        s.tick_on(&mut w);
    }
    assert_eq!(before, (w.things.revision[row], w.things.pos[row]));
    for _ in 0..60 {
        s.players[0].body.pos.z = at + 300.0;
        s.tick_on(&mut w);
    }
    // (Not the six seconds it was parked for, at one go.)
    let walked = w.things.pos[row].x;
    assert!(walked > 50.0 && walked < 100.0, "{walked}");
}

/// A walker pushes a drum along while parked monsters are written to, as the
/// streaming does when it parks them or puts them on the disk: that is nothing
/// to the walker or to the drum.
#[test]
fn parked_monsters_do_not_stop_a_near_one_from_pushing() {
    let push = |written: bool| {
        let doc = r#"{"version":5,"mass_unit":"kg","brushes":[{"id":"floor","pos":[0,-8,0],"size":[65536,16,65536]}],"things":[
            {"type":"playerstart","pos":[0,48,0],"properties":{"id":"start","primary":true}},
            {"type":"bigworldsettings","pos":[0,32,0],"properties":{"id":"bw","enabled":true,"activation_radius":2048.0,"deactivation_radius":3072.0,"sim_near_radius":1024.0}},
            {"type":"path_node","pos":[4000,96,-500],"properties":{"id":"n","name":"N"}},
            {"type":"prop_physics","pos":[260,30,-500],"properties":{"id":"drum","name":"drum","type":"prop_physics","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","physics_enabled":true,"no_collision":false,"mass":20.0,"gravity":true}},
            {"type":"monster","pos":[0,96,-500],"properties":{"id":"walker","name":"walker","wake_on_sight":false,"non_hostile":true,"patrol":true,"patrol_target":"N","sprite_width":128,"sprite_height":192}},
            {"type":"monster","pos":[0,96,-20000],"properties":{"id":"parked","name":"parked"}}]}"#;
        let mut w = World::from_level(&fio_json::parse(doc).unwrap()).unwrap();
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
        let mut s = PlaySession::start_in(&mut w, std::path::Path::new(root)).unwrap();
        let of = ["walker", "drum", "parked"].map(|name| walker(&w, name));
        for t in 0..240 {
            if written && t % 4 == 0 {
                w.set_thing_property(of[2], "note", Value::Int(t));
            }
            s.tick_on(&mut w);
        }
        let x = |h| w.things.pos[w.things.row(h).unwrap()].x;
        (x(of[0]), x(of[1]))
    };
    let alone = push(false);
    assert!(alone.1 > 300.0, "the drum is pushed: {alone:?}");
    assert_eq!(push(true), alone);
}

/// With `notarget` on, monsters still see each other.
#[test]
fn monsters_fight_each_other_with_notarget_on() {
    let doc = r#"{"version":5,"brushes":[{"id":"floor","pos":[0,-8,0],"size":[32768,16,32768]}],"things":[
        {"type":"playerstart","pos":[0,48,0],"properties":{"id":"start","primary":true}},
        {"type":"monster","pos":[5000,96,0],"properties":{"id":"a","name":"a","team":"red","wake_on_sight":true,"sprite_width":128,"sprite_height":192}},
        {"type":"monster","pos":[5400,96,0],"properties":{"id":"b","name":"b","team":"blue","wake_on_sight":true,"sprite_width":128,"sprite_height":192}}]}"#;
    for notarget in [false, true] {
        let mut w = World::from_level(&fio_json::parse(doc).unwrap()).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        s.players[0].vitals.notarget = notarget;
        for _ in 0..60 {
            s.tick_on(&mut w);
        }
        for name in ["a", "b"] {
            let awake = w.things.props[w.things.row(walker(&w, name)).unwrap()].get("awake");
            assert!(
                awake.is_some_and(Value::truthy),
                "notarget {notarget}: {name}"
            );
        }
    }
}
