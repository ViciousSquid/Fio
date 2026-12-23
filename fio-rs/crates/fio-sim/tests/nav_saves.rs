//! A save made at any time of a play by navigation goes on after a load as
//! the play itself did: on a large mesh, whose searches take several ticks
//! and which is made anew some ticks after its links were switched, with
//! monsters at doors, on lifts and in portals.

use fio_format::ids::SeqUuids;
use fio_json::{Map, Value};
use fio_nav::{Link, LinkKind, Navigation, P3};
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};
use std::sync::Arc;

/// Nodes along each side of the floor, and how far apart.
const SIDE: usize = 100;
const STEP: f64 = 40.0;
/// Where the first is.
const FROM: f64 = -1980.0;
const PEOPLE: usize = 48;

fn brush(id: &str, lo: P3, hi: P3, more: &str) -> String {
    let (c, s) = ([0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0), [0, 1, 2].map(|k| hi[k] - lo[k]));
    format!(r#"{{"id":"{id}","name":"{id}","pos":{c:?},"size":{s:?}{more}}}"#)
}

fn thing(kind: &str, id: &str, pos: P3, more: &str) -> String {
    format!(r#"{{"type":"{kind}","pos":{pos:?},"properties":{{"id":"{id}","name":"{id}"{more}}}}}"#)
}

/// A floor in two halves, a wall between them with a doorway and a pair of
/// portals, and a ledge in the one half with a lift to it; everyone walks
/// between places in both halves and on the ledge. The relays `r0`, `r1` ...
/// switch `wires`.
fn world(wires: &[String]) -> World {
    let mut b = vec![
        brush("floor", [-2048.0, -16.0, -2048.0], [2048.0, 0.0, 2048.0], ""),
        brush("w1", [-8.0, 0.0, -2048.0], [8.0, 512.0, 560.0], ""),
        brush("w2", [-8.0, 0.0, 640.0], [8.0, 512.0, 2048.0], ""),
        brush("door", [-4.0, 0.0, 560.0], [4.0, 200.0, 640.0], r#","is_door":true,"door_direction":"up","door_distance":220,"door_speed":200"#),
        brush("ledge", [1232.0, 0.0, -300.0], [2048.0, 200.0, 300.0], ""),
        brush("lift", [1100.0, -8.0, -64.0], [1228.0, 0.0, 64.0], r#","is_mover":true,"start_on":true,"direction":[0,1,0],"distance":200,"speed":64"#),
    ];
    for i in 0..40 {
        let (x, z) = (-1800.0 + 400.0 * f64::from(i % 10), -1400.0 + 800.0 * f64::from(i / 10));
        if !(900.0..2048.0).contains(&x) || z.abs() > 400.0 {
            b.push(brush(&format!("p{i}"), [x + 5.0, 0.0, z - 90.0], [x + 35.0, 256.0, z + 90.0], ""));
        }
    }
    let portal = |id: &str, to: &str, x: f64, yaw: f64| {
        thing("portal", id, [x, 100.0, -200.0], &format!(r#","type":"portal","portal_target":"{to}","width":200,"height":200,"rotation":[{yaw},0,0],"active":true,"portal_direction":"both""#))
    };
    let mut t = vec![thing("playerstart", "Start", [-2000.0, 96.0, 2000.0], r#","primary":true"#), portal("p", "q", -9.0, 270.0), portal("q", "p", 9.0, 90.0)];
    for i in 0..PEOPLE {
        let f = |k: usize, by: usize| (((i * 37 + k * 53) * by) % 97) as f64 / 97.0;
        let (a, b) = ([-1700.0 + 1500.0 * f(1, 11), -1700.0 + 3400.0 * f(2, 31)], [200.0 + 700.0 * f(3, 17), -1700.0 + 3400.0 * f(4, 29)]);
        let c = [1400.0 + 500.0 * f(5, 7), -200.0 + 400.0 * f(6, 13)];
        let stop = |n: &str, at: [f64; 2], y: f64, next: &str| thing("pathnode", &format!("{n}{i}"), [at[0], y + 32.0, at[1]], &format!(r#","next_node":"{next}{i}","radius":48,"wait_time":0"#));
        t.extend([stop("a", a, 0.0, "b"), stop("b", b, 0.0, "c"), stop("c", c, 200.0, "a")]);
        let (at, first) = if i % 2 == 0 { ([a[0], a[1] + 60.0], "b") } else { ([b[0], b[1] + 60.0], ["a", "c"][i / 2 % 2]) };
        let walks = format!(r#","monster_type":"human","sprite_width":64,"sprite_height":128,"health":100,"damage":0,"wake_on_sight":false,"non_hostile":true,"patrol":true,"patrol_target":"{first}{i}","patrol_mode":"loop""#);
        t.push(thing("monster", &format!("m{i}"), [at[0], 64.0, at[1]], &walks));
    }
    for (i, to) in wires.iter().enumerate() {
        t.push(format!(
            r#"{{"type":"logicrelay","pos":[0,900,0],"io_connections":[{{"output":"OnTrigger","target":"{to}","input":"Toggle","parameter":"","delay":0,"fire_once":false}}],"properties":{{"id":"r{i}","name":"r{i}"}}}}"#
        ));
    }
    World::from_level(&fio_json::parse(&format!(r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#, b.join(","), t.join(","))).unwrap()).unwrap()
}

/// Its mesh, and the UUIDs of links and nodes for wires to switch.
fn navigation() -> (Navigation, Vec<String>) {
    let (mut nav, mut ids) = (Navigation::default(), SeqUuids::default());
    let m = &mut nav.meshes[0];
    let place = |i: usize| FROM + STEP * i as f64;
    let ledge = |x: f64, z: f64| x > 1080.0 && z.abs() < 320.0;
    let mut floor = Vec::new();
    for i in 0..SIDE * SIDE {
        let (x, z) = (place(i % SIDE), place(i / SIDE));
        floor.push((!ledge(x, z)).then(|| m.add_node([x, 0.0, z], &mut ids)));
    }
    let mut links = Vec::new();
    for i in 0..SIDE * SIDE {
        for (j, last) in [(i + 1, i % SIDE + 1 == SIDE), (i + SIDE, i / SIDE + 1 == SIDE)] {
            if last || (j == i + 1 && place(i % SIDE) < 0.0 && place(j % SIDE) > 0.0) {
                continue;
            }
            if let (Some(a), Some(b)) = (&floor[i], &floor[j]) {
                links.push((a.clone(), b.clone(), LinkKind::Walk, ""));
            }
        }
    }
    let at = |x: f64, z: f64| floor[((z - FROM) / STEP).round() as usize * SIDE + ((x - FROM) / STEP).round() as usize].clone().unwrap();
    let up: Vec<String> = [[1290.0, 0.0], [1500.0, 0.0], [1500.0, -200.0], [1500.0, 200.0], [1850.0, 0.0]].map(|[x, z]| m.add_node([x, 200.0, z], &mut ids)).into();
    let (door, portal, stop) = ([at(-60.0, 600.0), at(60.0, 600.0)], [at(-60.0, -200.0), at(60.0, -200.0)], m.add_node([1060.0, 0.0, 0.0], &mut ids));
    links.push((door[0].clone(), door[1].clone(), LinkKind::Door, "door"));
    links.push((portal[0].clone(), portal[1].clone(), LinkKind::Portal, "p"));
    links.push((stop.clone(), at(1060.0, 20.0), LinkKind::Walk, ""));
    links.push((stop, up[0].clone(), LinkKind::Mover, "lift"));
    links.extend((1..5).map(|i| (up[i.min(1) * usize::from(i > 1)].clone(), up[i].clone(), LinkKind::Walk, "")));
    let mut wires = Vec::new();
    for (k, (a, b, kind, object)) in links.into_iter().enumerate() {
        let id = m.add_link(&a, &b, &mut ids).unwrap();
        *m.link_mut(&id).unwrap() = Link { kind, object: object.into(), ..m.link(&id).unwrap().clone() };
        if kind == LinkKind::Door || kind == LinkKind::Portal || k % 3001 == 1500 {
            wires.push(id);
        }
    }
    wires.push(at(-300.0, 620.0));
    (nav, wires)
}

fn at(w: &World, id: &str) -> Handle {
    let row = (0..w.things.len()).find(|&r| &*w.things.ids[r] == id);
    w.things.handle(row.expect(id))
}

/// One tick; a wire is pulled after some of them.
fn tick(s: &mut PlaySession, w: &mut World, t: usize, wires: usize) {
    s.step(w, &TickInput::default());
    s.step_monster_ai(w);
    if t % 7 == 3 {
        let relay = at(w, &format!("r{}", t / 7 % wires));
        s.fire_thing_output(w, relay, "OnTrigger");
    }
}

/// Everywhere they are, by bits, and all that their navigation goes by.
fn everything(s: &PlaySession, w: &World) -> (Vec<[u64; 3]>, Map, Map) {
    let ai = &s.monsters.ai;
    (w.things.pos.iter().map(|p| p.to_array().map(f64::to_bits)).collect(), ai.save_navigation(w, None), ai.save_ways(w))
}

#[test]
fn a_load_goes_on_in_the_middle_of_searches_and_changes() {
    let (nav, wires) = navigation();
    let nav = Arc::new(nav);
    assert!(nav.meshes[0].nodes.len() > 9000);
    let begin = || {
        let mut w = world(&wires);
        let mut s = PlaySession::start(&mut w).unwrap();
        s.players.vitals.god_mode = true;
        s.set_navigation(&w, Some(nav.clone()));
        (s, w)
    };
    let (mut s, mut w) = begin();
    // How many saves were made with work left over, a mesh yet to be made
    // anew, a wire not looked at, and in each part of the way.
    let mut met: std::collections::BTreeMap<String, usize> = Default::default();
    let mut loaded: Vec<(usize, PlaySession, World)> = Vec::new();
    for t in 0..900 {
        if t == 1 || t % 97 == 3 || t % 211 == 4 {
            let saved = Value::from(s.capture_save(&w, "maps/x.json", "now"));
            // As it is in a file.
            let saved = fio_json::parse(&fio_json::dumps_compact(&saved)).unwrap().as_object().unwrap().clone();
            let found = saved.get("runtime").and_then(|r| r.get(fio_sim::savegame::RUST_KEY)?.get("navigation")).and_then(Value::as_object).cloned();
            if let Some(n) = found {
                let mut meet = |what: &str, is: bool| *met.entry(what.into()).or_default() += usize::from(is);
                let all = n.get("following").and_then(Value::as_object).cloned().unwrap_or_default();
                let old = |g: &Value| g.as_object().and_then(|g| g.get("old")).is_some();
                meet("spent", all.get("spent").is_some_and(Value::truthy));
                meet("old", all.get("graphs").and_then(Value::as_array).is_some_and(|g| g.iter().any(old)));
                meet("asked", n.get("asked").is_some());
                for (_, leg) in n.get("on_the_way").and_then(Value::as_object).into_iter().flat_map(|l| l.iter()) {
                    meet(leg.get("phase").and_then(Value::as_str).unwrap(), true);
                }
            }
            let (mut s, mut w) = begin();
            s.restore_save(&mut w, fio_format::savegame::plan(saved, None, "maps/x.json", true).unwrap());
            loaded.push((t, s, w));
        }
        tick(&mut s, &mut w, t, wires.len());
        let was = everything(&s, &w);
        for (from, s, w) in &mut loaded {
            tick(s, w, t, wires.len());
            let is = everything(s, w);
            if is != was {
                let apart: Vec<_> = is.0.iter().zip(&was.0).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| w.things.ids[i].to_string()).collect();
                let keys: Vec<_> = was.2.iter().filter(|(k, v)| is.2.get(k) != Some(v)).map(|(k, _)| k.to_string()).collect();
                panic!("saved at {from}, another play at {t}: {apart:?}, {keys:?}, legs {}", is.1 == was.1);
            }
        }
        // (Each for a while: there is no time for all of them to the end.)
        loaded.retain(|l| t < l.0 + 120);
    }
    println!("{met:?}");
    for what in ["spent", "old", "asked", "wait", "ride", "portal"] {
        assert!(met.get(what).is_some_and(|n| *n > 0), "no save was made with '{what}': {met:?}");
    }
}
