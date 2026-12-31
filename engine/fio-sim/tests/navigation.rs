//! Monsters going by the map's navigation, and a walk recorded into it
//! (Rust only).

use fio_format::ids::SeqUuids;
use fio_json::Value;
use fio_nav::{Link, LinkKind, Navigation, P3};
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};
use std::sync::Arc;

/// A brush: its UUID, its low and high corners, and more properties.
fn brush(id: &str, lo: P3, hi: P3, more: &str) -> String {
    let (c, s) = ([0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0), [0, 1, 2].map(|k| hi[k] - lo[k]));
    format!(r#"{{"id":"{id}","name":"{id}","pos":{c:?},"size":{s:?}{more}}}"#)
}

fn thing(kind: &str, id: &str, pos: P3, more: &str) -> String {
    format!(r#"{{"type":"{kind}","pos":{pos:?},"properties":{{"id":"{id}","name":"{id}"{more}}}}}"#)
}

/// A person of the usual size with its feet at `at`.
fn person(id: &str, at: P3, more: &str) -> String {
    thing("monster", id, [at[0], at[1] + 96.0, at[2]], &format!(r#","monster_type":"human","sprite_width":128,"sprite_height":192,"health":100,"damage":0,"wake_on_sight":false{more}"#))
}

fn world(player: P3, brushes: &[String], things: &[String]) -> World {
    let floor = brush("floor", [-2048.0, -16.0, -2048.0], [2048.0, 0.0, 2048.0], "");
    let start = thing("playerstart", "Start", player, r#","primary":true,"angle":0"#);
    let brushes = [&[floor], brushes].concat().join(",");
    let things = [&[start], things].concat().join(",");
    World::from_level(&fio_json::parse(&format!(r#"{{"version":5,"brushes":[{brushes}],"things":[{things}]}}"#)).unwrap()).unwrap()
}

/// The Walkers mesh with these nodes, joined as told.
fn mesh(nodes: &[P3], links: &[(usize, usize, LinkKind, &str)]) -> Navigation {
    let (mut nav, mut ids) = (Navigation::default(), SeqUuids::default());
    let m = &mut nav.meshes[0];
    let n: Vec<String> = nodes.iter().map(|p| m.add_node(*p, &mut ids)).collect();
    for &(a, b, kind, object) in links {
        let id = m.add_link(&n[a], &n[b], &mut ids).unwrap();
        *m.link_mut(&id).unwrap() = Link { kind, object: object.into(), ..m.link(&id).unwrap().clone() };
    }
    nav
}

/// Play with the player out of everything.
fn play(w: &mut World, nav: Option<&Navigation>) -> PlaySession {
    let mut s = PlaySession::start(w).unwrap();
    s.players.vitals.god_mode = true;
    s.set_navigation(w, nav.map(|n| Arc::new(n.clone())));
    s
}

fn run(s: &mut PlaySession, w: &mut World, seconds: f64) {
    for _ in 0..(seconds * 60.0) as usize {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w);
    }
}

fn at(w: &World, id: &str) -> Handle {
    let row = (0..w.things.len()).find(|&r| &*w.things.ids[r] == id);
    w.things.handle(row.expect(id))
}

/// Where its feet are.
fn feet(w: &World, id: &str) -> P3 {
    let p = w.things.pos[w.things.row(at(w, id)).unwrap()].to_array();
    [p[0], p[1] - 96.0, p[2]]
}

fn near(a: P3, b: P3, by: f64) -> bool {
    (a[0] - b[0]).hypot(a[2] - b[2]) <= by && (a[1] - b[1]).abs() <= 24.0
}

/// Its `OnTrigger` goes to `target`.
fn relay(target: &str, input: &str) -> String {
    format!(r#"{{"type":"logicrelay","pos":[0,900,0],"io_connections":[{{"output":"OnTrigger","target":"{target}","input":"{input}","parameter":"","delay":0,"fire_once":false}}],"properties":{{"id":"relay","name":"relay"}}}}"#)
}

const FAR: P3 = [1900.0, 0.0, 1900.0];

/// A wall across x = 0 with a gap 80 wide at z = 600.
fn wall() -> Vec<String> {
    vec![brush("w1", [-8.0, 0.0, -2048.0], [8.0, 256.0, 560.0], ""), brush("w2", [-8.0, 0.0, 640.0], [8.0, 256.0, 2048.0], "")]
}

fn round_the_wall() -> Navigation {
    use LinkKind::Walk as W;
    mesh(&[[-300.0, 0.0, 0.0], [-100.0, 0.0, 600.0], [100.0, 0.0, 600.0], [300.0, 0.0, 0.0]], &[(0, 1, W, ""), (1, 2, W, ""), (2, 3, W, "")])
}

const TO: &str = r#","non_hostile":true,"walk_to":"400 0 0""#;

#[test]
fn it_goes_round_a_wall_only_by_a_mesh() {
    let go = |nav: Option<&Navigation>, seconds| {
        let mut w = world(FAR, &wall(), &[person("m", [-400.0, 0.0, 0.0], TO)]);
        let mut s = play(&mut w, nav);
        run(&mut s, &mut w, seconds);
        (feet(&w, "m"), s.take_nav().stuck)
    };
    let (without, stuck) = go(None, 30.0);
    assert!(without[0] < 0.0 && stuck.is_empty(), "{without:?}");
    // Nothing in the file is no file at all.
    assert_eq!(go(Some(&Navigation::default()), 30.0).0, without);
    let (with, stuck) = go(Some(&round_the_wall()), 30.0);
    assert!(near(with, [400.0, 0.0, 0.0], 40.0), "{with:?}");
    assert!(stuck.is_empty(), "{stuck:?}");
}

#[test]
fn a_clear_way_is_walked_straight() {
    let mut w = world(FAR, &[], &[person("m", [-400.0, 0.0, 0.0], TO)]);
    let mut s = play(&mut w, Some(&round_the_wall()));
    for _ in 0..10 {
        run(&mut s, &mut w, 0.5);
        assert!(feet(&w, "m")[2].abs() < 1.0);
    }
    run(&mut s, &mut w, 5.0);
    assert!(near(feet(&w, "m"), [400.0, 0.0, 0.0], 40.0));
}

/// A flyer whose head is in a thin ceiling comes down from it: it is not put
/// on top.
#[test]
fn a_flyer_stays_below_a_ceiling() {
    let mut nav = mesh(&[[-400.0, 160.0, 0.0], [400.0, 16.0, 0.0]], &[(0, 1, LinkKind::Walk, "")]);
    nav.meshes[0].used_by = fio_nav::Users::Flying;
    let ceiling = brush("ceiling", [-2048.0, 256.0, -2048.0], [2048.0, 272.0, 2048.0], "");
    let more = r#","monster_type":"flying","sprite_width":160,"sprite_height":160,"non_hostile":true,"walk_to":"400 96 0""#;
    let mut w = world(FAR, &[ceiling], &[person("m", [-400.0, 144.0, 0.0], more)]);
    let mut s = play(&mut w, Some(&nav));
    for _ in 0..24 {
        run(&mut s, &mut w, 0.5);
        assert!(feet(&w, "m")[1] < 160.0, "{:?}", feet(&w, "m"));
    }
    assert!(near(feet(&w, "m"), [400.0, 0.0, 0.0], 40.0), "{:?}", feet(&w, "m"));
}

/// A flyer whose feet are in a block (put there, or taken there by a fight)
/// comes up out of it and goes its way; under a low ceiling it gets out at the
/// side.
#[test]
fn a_flyer_gets_out_of_what_it_stands_in() {
    let mut nav = mesh(&[[-200.0, 16.0, 0.0], [400.0, 16.0, 0.0]], &[(0, 1, LinkKind::Walk, "")]);
    nav.meshes[0].used_by = fio_nav::Users::Flying;
    let more = r#","monster_type":"flying","sprite_width":160,"sprite_height":160,"non_hostile":true,"walk_to":"400 96 0""#;
    for low in [false, true] {
        let mut brushes = vec![brush("block", [-600.0, 0.0, -300.0], [-360.0, 64.0, 60.0], "")];
        if low {
            brushes.push(brush("ceiling", [-600.0, 112.0, -300.0], [-360.0, 128.0, 60.0], ""));
        }
        // (Its feet 44 down in the block.)
        let mut w = world(FAR, &brushes, &[person("m", [-400.0, 4.0, 0.0], more)]);
        let mut s = play(&mut w, Some(&nav));
        run(&mut s, &mut w, 12.0);
        assert!(near(feet(&w, "m"), [400.0, 0.0, 0.0], 40.0), "{low}: {:?}", feet(&w, "m"));
    }
}

/// The same in a ramp: over its slope there is nothing but the rest of its
/// box. In a volume with a gravity of its own as well, whichever way it goes.
#[test]
fn a_flyer_gets_out_of_a_ramp() {
    let mut nav = mesh(&[[-200.0, 16.0, 0.0], [400.0, 16.0, 0.0]], &[(0, 1, LinkKind::Walk, "")]);
    nav.meshes[0].used_by = fio_nav::Users::Flying;
    let more = r#","monster_type":"flying","sprite_width":160,"sprite_height":160,"non_hostile":true,"walk_to":"400 96 0""#;
    // Down to the east, 256 in 400: at x = -400 it is 128 high.
    let plane = |n: P3, d: f64| format!(r#"{{"n":{n:?},"d":{d},"texture":"default.png"}}"#);
    let far = 256.0f64.hypot(400.0);
    let planes = [plane([256.0 / far, 400.0 / far, 0.0], 0.0), plane([0.0, -1.0, 0.0], 128.0), plane([-1.0, 0.0, 0.0], 200.0), plane([0.0, 0.0, 1.0], 300.0), plane([0.0, 0.0, -1.0], 300.0)];
    let ramp = brush("ramp", [-600.0, 0.0, -300.0], [-200.0, 256.0, 300.0], &format!(r#","geometry":{{"planes":[{}]}}"#, planes.join(",")));
    // (Its feet 14 and 46 down in the slope, its middle in the ramp's box.)
    for way in ["", "down", "up"] {
        let mut brushes = vec![ramp.clone()];
        if !way.is_empty() {
            let more = format!(r#","is_gravity_volume":true,"gravity_direction":"{way}""#);
            brushes.push(brush("volume", [-1000.0, 0.0, -1000.0], [1000.0, 1000.0, 1000.0], &more));
        }
        for deep in [14.0, 46.0] {
            let at = [-400.0, 128.0 - deep - 16.0, 0.0];
            let mut w = world(FAR, &brushes, &[person("m", at, more)]);
            let mut s = play(&mut w, Some(&nav));
            run(&mut s, &mut w, 12.0);
            assert!(near(feet(&w, "m"), [400.0, 0.0, 0.0], 40.0), "{way} {deep}: {:?}", feet(&w, "m"));
        }
    }
}

/// A route is something to stay near for one that strays: it goes ways of its
/// own, gets there all the same, and round the wall too; and without a mesh
/// it does as ever.
#[test]
fn one_that_strays_wanders_off_and_comes_back() {
    let go = |walls: &[String], strays: i32, z: f64| {
        let more = format!(r#"{TO},"strays":{strays}"#);
        let mut w = world(FAR, walls, &[person("m", [-900.0, 0.0, z], &more)]);
        let mut s = play(&mut w, Some(&round_the_wall()));
        let (mut off, mut took) = (0.0f64, 60.0);
        for tenth in 0..600 {
            run(&mut s, &mut w, 0.1);
            let f = feet(&w, "m");
            // (Off the straight line from where it began.)
            off = off.max((f[2] - z * (400.0 - f[0]) / 1300.0).abs());
            if near(f, [400.0, 0.0, 0.0], 40.0) {
                took = f64::from(tenth) / 10.0;
                break;
            }
        }
        (off, took)
    };
    let (straight, quick) = go(&[], 0, 0.0);
    assert!(straight < 1.0 && quick < 60.0);
    let all: Vec<(f64, f64)> = (0..6).map(|i| go(&[], 80, f64::from(i) * 20.0)).collect();
    assert!(all.iter().filter(|a| a.0 > 80.0).count() >= 5, "{all:?}");
    assert!(all.iter().all(|a| a.1 < quick * 2.0), "{quick} {all:?}");
    for z in [0.0, 200.0, -300.0] {
        let (_, took) = go(&wall(), 80, z);
        assert!(took < 60.0, "from {z}");
    }
}

/// Dropped off a ledge it stands close under it, and sees no node for the
/// wall it is in. The nearest one is up there: held on its way to that one, it
/// goes to the next, and does not try the same one for ever.
#[test]
fn one_at_the_foot_of_a_ledge_does_not_try_for_the_top_for_ever() {
    use LinkKind::Walk as W;
    let nav = mesh(&[[-90.0, 160.0, -60.0], [-130.0, 0.0, 190.0], [900.0, 0.0, 600.0]], &[(0, 2, W, ""), (1, 2, W, "")]);
    let ledge = brush("ledge", [-600.0, 0.0, -600.0], [0.0, 160.0, 60.0], "");
    let more = r#","non_hostile":true,"walk_to":"900 0 600""#;
    let mut w = world(FAR, &[ledge], &[person("m", [6.0, 0.0, 0.0], more)]);
    let mut s = play(&mut w, Some(&nav));
    run(&mut s, &mut w, 20.0);
    assert!(near(feet(&w, "m"), [900.0, 0.0, 600.0], 40.0), "{:?}", feet(&w, "m"));
}

/// The same with steps up the ledge, and the way over its top: by the links up
/// there it goes on, though it was held on its way to those nodes from below,
/// and leaves them alone for a while yet.
#[test]
fn a_node_it_was_held_on_its_way_to_is_as_good_as_any_by_a_link() {
    use LinkKind::Walk as W;
    let nodes = [[-130.0, 108.0, 30.0], [-130.0, 108.0, -160.0], [-130.0, 0.0, 350.0], [-500.0, 108.0, -160.0]];
    let nav = mesh(&nodes, &[(2, 0, W, ""), (0, 1, W, ""), (1, 3, W, "")]);
    let mut all = vec![
        brush("ledge", [-600.0, 0.0, -600.0], [0.0, 108.0, 60.0], ""),
        brush("block", [-350.0, 108.0, -60.0], [-230.0, 300.0, 60.0], ""),
    ];
    for i in 0..5 {
        let (high, out) = (90.0 - 18.0 * f64::from(i), 100.0 + 40.0 * f64::from(i));
        all.push(brush(&format!("step{i}"), [-260.0, 0.0, out - 40.0], [0.0, high, out], ""));
    }
    let more = r#","non_hostile":true,"walk_to":"-500 108 -160""#;
    let mut w = world(FAR, &all, &[person("m", [6.0, 0.0, 0.0], more)]);
    let mut s = play(&mut w, Some(&nav));
    run(&mut s, &mut w, 30.0);
    assert!(near(feet(&w, "m"), nodes[3], 40.0), "{:?}", feet(&w, "m"));
}

#[test]
fn one_that_strays_keeps_to_where_the_mesh_is() {
    // A long wall with one node each side of its end, and open floor that no
    // node sees behind the monster.
    let mut furthest = 0.0f64;
    for i in 0..4 {
        let more = format!(r#"{TO},"strays":100"#);
        let z = f64::from(i) * 60.0;
        let mut w = world(FAR, &wall(), &[person("m", [-900.0, 0.0, z], &more)]);
        let mut s = play(&mut w, Some(&round_the_wall()));
        let (scene, nav) = (fio_nav::Scene::of(&w, None), round_the_wall());
        let m = &nav.meshes[0];
        let mut there = false;
        for _ in 0..600 {
            run(&mut s, &mut w, 0.1);
            let f = feet(&w, "m");
            let seen = m.nodes.iter().any(|n| fio_nav::distance(n.pos, f) < 400.0 || scene.fits(m, f, n.pos));
            assert!(seen, "{f:?}");
            furthest = furthest.max(f[2].abs());
            there |= near(f, [400.0, 0.0, 0.0], 40.0);
            if there {
                break;
            }
        }
        assert!(there, "from {z}");
    }
    assert!(furthest > 100.0);
}

/// A wall with two gaps, the way by the one a fifth longer than by the other.
fn two_gaps() -> (Vec<String>, Navigation) {
    use LinkKind::Walk as W;
    let walls = [("w1", -2048.0, -940.0), ("w2", -860.0, 460.0), ("w3", 540.0, 2048.0)].map(|(id, a, b)| brush(id, [-8.0, 0.0, a], [8.0, 256.0, b], ""));
    let nodes = [[-1200.0, 0.0, 0.0], [-100.0, 0.0, 500.0], [100.0, 0.0, 500.0], [-100.0, 0.0, -900.0], [100.0, 0.0, -900.0], [1200.0, 0.0, 0.0]];
    (walls.to_vec(), mesh(&nodes, &[(0, 1, W, ""), (1, 2, W, ""), (2, 5, W, ""), (0, 3, W, ""), (3, 4, W, ""), (4, 5, W, "")]))
}

/// Eight walkers by [`two_gaps`], some way from each other.
fn eight(detours: u8, round: usize) -> (World, PlaySession, Navigation) {
    let (walls, nav) = two_gaps();
    let more = format!(r#","non_hostile":true,"walk_to":"1200 0 0","detours":{detours}"#);
    let all: Vec<String> = (0..8).map(|i| person(&format!("m{i}"), [-1200.0 - 7.0 * round as f64, 0.0, 200.0 * i as f64 - 700.0], &more)).collect();
    let mut w = world(FAR, &walls, &all);
    let s = play(&mut w, Some(&nav));
    (w, s, nav)
}

/// It takes the longer way now and then, all of it, and only where there is
/// one.
#[test]
fn one_that_makes_detours_takes_one_way_or_the_other() {
    let go = |detours: u8, rounds: usize| {
        let (mut short, mut long) = (0, 0);
        for round in 0..rounds {
            let (mut w, mut s, _) = eight(detours, round);
            let mut by = [[false; 2]; 8];
            for _ in 0..60 {
                run(&mut s, &mut w, 0.5);
                for (i, by) in by.iter_mut().enumerate() {
                    let [x, _, z] = feet(&w, &format!("m{i}"));
                    by[0] |= x.abs() < 300.0 && z > 300.0;
                    by[1] |= x.abs() < 300.0 && z < -600.0;
                }
            }
            for (i, by) in by.iter().enumerate() {
                assert!(feet(&w, &format!("m{i}"))[0] > 700.0, "{round}, {i}: {:?}", feet(&w, &format!("m{i}")));
                assert!(by[0] != by[1], "{round}, {i}: {by:?}");
                short += usize::from(by[0]);
                long += usize::from(by[1]);
            }
        }
        (short, long)
    };
    // (Those who begin near the other gap have the shorter way there.)
    let (short, long) = go(0, 1);
    let drawn = go(40, 4);
    println!("{short}:{long}, {drawn:?}");
    assert!(short >= 5 && long == 8 - short);
    assert!(drawn.1 > long * 4 && drawn.0 > 32 / 3, "{drawn:?}");
}

/// Sent somewhere else for a moment, it goes on by the way it had drawn; and
/// so it does after a load, to the bit.
#[test]
fn a_detour_is_kept_for_the_trip_and_in_a_save() {
    let (mut w, mut s, nav) = eight(40, 1);
    let ways = |s: &PlaySession, w: &World| -> Vec<String> {
        let all = s.monsters.ai.save_ways(w);
        let of = |i: usize| all.get("ways")?.as_object()?.get(&format!("m{i}"))?.as_object()?.get("tours")?.as_array()?.first()?.as_array()?.get(1).map(fio_json::dumps_compact);
        (0..8).map(|i| of(i).unwrap_or_default()).collect()
    };
    run(&mut s, &mut w, 0.5);
    let drawn = ways(&s, &w);
    assert!(drawn.iter().any(|d| !d.is_empty() && d != "null"), "{drawn:?}");
    let send = |w: &mut World, to: &str| {
        for i in 0..8 {
            let who = at(w, &format!("m{i}"));
            w.set_thing_property(who, "walk_to", Value::from(to));
        }
    };
    send(&mut w, "-1900 0 0");
    run(&mut s, &mut w, 0.5);
    send(&mut w, "1200 0 0");
    run(&mut s, &mut w, 0.5);
    assert_eq!(ways(&s, &w).iter().map(|d| d == "null").collect::<Vec<_>>(), drawn.iter().map(|d| d == "null").collect::<Vec<_>>());
    let saved = Value::from(s.capture_save(&w, "maps/x.json", "now"));
    let saved = fio_json::parse(&fio_json::dumps_compact(&saved)).unwrap().as_object().unwrap().clone();
    let (mut w2, mut s2, _) = eight(40, 1);
    s2.set_navigation(&w2, Some(Arc::new(nav)));
    s2.restore_save(&mut w2, fio_format::savegame::plan(saved, None, "maps/x.json", true).unwrap());
    for _ in 0..100 {
        run(&mut s, &mut w, 0.1);
        run(&mut s2, &mut w2, 0.1);
        assert_eq!(s.monsters.ai.save_ways(&w), s2.monsters.ai.save_ways(&w2));
        for i in 0..8 {
            assert_eq!(feet(&w, &format!("m{i}")), feet(&w2, &format!("m{i}")));
        }
    }
}

#[test]
fn whose_row_says_none_goes_without() {
    let none = r#","non_hostile":true,"walk_to":"400 0 0","navigation":"none""#;
    let mut w = world(FAR, &wall(), &[person("m", [-400.0, 0.0, 0.0], none)]);
    let mut s = play(&mut w, Some(&round_the_wall()));
    run(&mut s, &mut w, 30.0);
    assert!(feet(&w, "m")[0] < 0.0);
}

/// Many at once: the same on any number of threads.
#[test]
fn the_threads_make_no_difference() {
    let all = |threads| {
        fio_par::with_threads(threads, || {
            let people: Vec<String> = (0..60).map(|i| person(&format!("m{i}"), [-1500.0 + 40.0 * f64::from(i % 20), 0.0, 220.0 * f64::from(i / 20) - 200.0], TO)).collect();
            let mut w = world(FAR, &wall(), &people);
            let mut s = play(&mut w, Some(&round_the_wall()));
            run(&mut s, &mut w, 25.0);
            let routes = s.monsters.ai.nav.as_ref().unwrap().worked_out;
            ((0..60).map(|i| feet(&w, &format!("m{i}"))).collect::<Vec<_>>(), routes)
        })
    };
    let (one, routes) = all(1);
    assert_eq!((one.clone(), routes), all(4));
    assert!(one.iter().filter(|p| p[0] > 0.0).count() > 40, "{one:?}");
    // They go to one place: its routes are shared.
    assert!(routes <= 4, "{routes}");
}

#[test]
fn a_patrol_keeps_its_stops() {
    let stop = |id: &str, x: f64, next: &str| thing("pathnode", id, [x, 32.0, 0.0], &format!(r#","next_node":"{next}","radius":48,"wait_time":1"#));
    let walks = r#","non_hostile":true,"patrol":true,"patrol_target":"A","patrol_mode":"loop""#;
    let mut w = world(FAR, &wall(), &[person("m", [-500.0, 0.0, 0.0], walks), stop("A", -400.0, "B"), stop("B", 400.0, "C"), stop("C", 400.0, "")]);
    let row = w.things.row(at(&w, "C")).unwrap();
    let c = w.things.handle(row);
    w.set_thing_pos(c, fio_math::DVec3::new(400.0, 32.0, 300.0));
    let mut s = play(&mut w, Some(&round_the_wall()));
    s.gameplay.state.outputs = Some(Vec::new());
    run(&mut s, &mut w, 75.0);
    let arrived: Vec<String> = s.gameplay.state.outputs.take().unwrap().into_iter().filter(|o| o.1 == "OnMonsterArrived").map(|o| o.0).collect();
    assert!(arrived.len() >= 5, "{arrived:?} at {:?}", feet(&w, "m"));
    let order = ["A", "B", "C"];
    assert!(arrived.iter().enumerate().all(|(i, a)| a == order[i % 3]), "{arrived:?}");
}

/// It is after the player, who stands behind the wall.
#[test]
fn a_chase_goes_round_too() {
    let go = |nav: Option<&Navigation>| {
        let mut w = world([300.0, 0.0, 300.0], &wall(), &[person("m", [-300.0, 0.0, 300.0], r#","awake":true"#)]);
        let mut s = play(&mut w, nav);
        run(&mut s, &mut w, 15.0);
        feet(&w, "m")
    };
    assert!(go(None)[0] < 0.0);
    let there = go(Some(&round_the_wall()));
    assert!(there[0] > 100.0, "{there:?}");
}

/// The gap has a door in it.
fn with_door(more: &str) -> Vec<String> {
    let mut all = wall();
    all.push(brush("door", [-4.0, 0.0, 560.0], [4.0, 200.0, 640.0], &format!(r#","is_door":true,"door_direction":"up","door_distance":220,"door_speed":200{more}"#)));
    all
}

fn by_the_door() -> Navigation {
    use LinkKind::{Door, Walk};
    mesh(&[[-300.0, 0.0, 0.0], [-100.0, 0.0, 600.0], [100.0, 0.0, 600.0], [300.0, 0.0, 0.0]], &[(0, 1, Walk, ""), (1, 2, Door, "door"), (2, 3, Walk, "")])
}

#[test]
fn doors_are_opened_and_keys_asked_for() {
    let go = |door: &str, monster: &str| {
        let mut w = world(FAR, &with_door(door), &[person("m", [-400.0, 0.0, 0.0], &format!("{TO}{monster}"))]);
        let mut s = play(&mut w, Some(&by_the_door()));
        run(&mut s, &mut w, 35.0);
        feet(&w, "m")
    };
    let there = |p: P3| near(p, [400.0, 0.0, 0.0], 40.0);
    let p = go("", "");
    assert!(there(p), "{p:?}");
    let locked = go(r#","door_locked":true"#, "");
    assert!(locked[0] < 0.0 && locked[2] < 400.0, "it does not even go there: {locked:?}");
    let red = r#","door_needs_key":true,"door_key_name":"red_key""#;
    assert!(go(red, "")[0] < 0.0);
    let p = go(red, r#","inventory_enabled":true,"inventory":{"red_key":1}"#);
    assert!(there(p), "{p:?}");
}

/// A ledge 200 up at x > 100, and a lift to it that goes up and down.
/// Things on both sides poke into the way, so that no node is in sight from
/// there: it goes on along its link, not back to the nearest node.
#[test]
fn what_pokes_into_the_way_does_not_send_it_back() {
    let brushes = [brush("shelf", [-150.0, 0.0, 400.0], [150.0, 100.0, 575.0], ""), brush("crate", [-150.0, 0.0, 625.0], [150.0, 100.0, 800.0], "")];
    let nav = mesh(&[[-100.0, 0.0, 600.0], [300.0, 0.0, 600.0]], &[(0, 1, LinkKind::Walk, "")]);
    let mut w = world(FAR, &brushes, &[person("m", [-100.0, 0.0, 600.0], TO)]);
    let mut s = play(&mut w, Some(&nav));
    run(&mut s, &mut w, 30.0);
    let p = feet(&w, "m");
    assert!(near(p, [400.0, 0.0, 0.0], 40.0), "{p:?}");
}

fn ledge() -> Vec<String> {
    vec![
        brush("ledge", [100.0, 0.0, -300.0], [900.0, 200.0, 300.0], ""),
        brush("lift", [-32.0, -8.0, -64.0], [96.0, 0.0, 64.0], r#","is_mover":true,"start_on":true,"direction":[0,1,0],"distance":200,"speed":64"#),
        brush("side", [-32.0, 0.0, 200.0], [100.0, 200.0, 216.0], ""),
    ]
}

fn by_the_lift() -> Navigation {
    use LinkKind::{Mover, Walk};
    mesh(&[[-300.0, 0.0, 0.0], [-96.0, 0.0, 0.0], [160.0, 200.0, 0.0], [500.0, 200.0, 0.0]], &[(0, 1, Walk, ""), (1, 2, Mover, "lift"), (2, 3, Walk, "")])
}

const UP: &str = r#","non_hostile":true,"walk_to":"600 200 0""#;

#[test]
fn it_waits_for_a_lift_rides_and_gets_off() {
    let mut w = world(FAR, &ledge(), &[person("m", [-400.0, 0.0, 0.0], UP)]);
    let mut s = play(&mut w, Some(&by_the_lift()));
    let mut heights = Vec::new();
    for _ in 0..50 {
        run(&mut s, &mut w, 0.5);
        heights.push(feet(&w, "m"));
    }
    assert!(near(feet(&w, "m"), [600.0, 200.0, 0.0], 40.0), "{heights:?}");
    assert!(heights.iter().any(|p| p[1] > 20.0 && p[1] < 180.0), "it was carried up: {heights:?}");
    assert!(s.take_nav().stuck.is_empty());
}

/// Put somewhere else while it waits for the lift or rides it (a bot that dies
/// starts anew), it looks for its way from there. It does not push on through
/// the walls towards the lift.
#[test]
fn it_looks_anew_from_where_it_was_put() {
    use LinkKind::{Mover, Walk};
    let nodes = [[-300.0, 0.0, 0.0], [-96.0, 0.0, 0.0], [160.0, 200.0, 0.0], [500.0, 200.0, 0.0], [-700.0, 0.0, -900.0], [-96.0, 0.0, -900.0]];
    let nav = mesh(&nodes, &[(0, 1, Walk, ""), (1, 2, Mover, "lift"), (2, 3, Walk, ""), (4, 5, Walk, ""), (5, 1, Walk, "")]);
    let mut all = ledge();
    all.push(brush("wall", [-2000.0, 0.0, -508.0], [-160.0, 256.0, -500.0], ""));
    for rides in [false, true] {
        let mut w = world(FAR, &all, &[person("m", [-400.0, 0.0, 0.0], UP)]);
        let mut s = play(&mut w, Some(&nav));
        while !(if rides { feet(&w, "m")[1] > 60.0 } else { feet(&w, "m")[0] > -110.0 }) {
            run(&mut s, &mut w, 0.1);
            assert!(s.ticks < 3000, "it gets there");
        }
        let m = at(&w, "m");
        s.write_log_mut().set_thing_pos(&mut w, m, fio_math::DVec3::new(-700.0, 96.0, -1000.0), false);
        run(&mut s, &mut w, 5.0);
        let p = feet(&w, "m");
        assert!(p[0] > -450.0 && p[2] < -700.0, "{rides}: along the wall, not up to it: {p:?}");
        run(&mut s, &mut w, 40.0);
        assert!(near(feet(&w, "m"), [600.0, 200.0, 0.0], 40.0), "{rides}: {:?}", feet(&w, "m"));
    }
}

/// Saved while it rides, and put back into a new session: it goes on.
#[test]
fn a_save_keeps_a_ride() {
    let nav = by_the_lift();
    let mut w = world(FAR, &ledge(), &[person("m", [-400.0, 0.0, 0.0], UP)]);
    let mut s = play(&mut w, Some(&nav));
    while !(40.0..160.0).contains(&feet(&w, "m")[1]) {
        run(&mut s, &mut w, 0.1);
        assert!(s.ticks < 3000, "it rides some time");
    }
    let (at_save, saved) = (feet(&w, "m"), s.capture_save(&w, "maps/x.json", "now"));
    let mut w = world(FAR, &ledge(), &[person("m", [-400.0, 0.0, 0.0], UP)]);
    let mut s = play(&mut w, Some(&nav));
    s.restore_save(&mut w, fio_format::savegame::plan(saved, None, "maps/x.json", true).unwrap());
    assert_eq!(feet(&w, "m"), at_save);
    let mut before = at_save[1];
    for _ in 0..200 {
        run(&mut s, &mut w, 0.1);
        let y = feet(&w, "m")[1];
        assert!(y > before - 60.0, "it does not fall: {before} {y}");
        before = y;
    }
    assert!(near(feet(&w, "m"), [600.0, 200.0, 0.0], 40.0), "{:?}", feet(&w, "m"));
}

#[test]
fn a_stopped_lift_is_no_way() {
    let mut brushes = ledge();
    brushes[1] = brushes[1].replace(r#""start_on":true"#, r#""start_on":false"#);
    let mut w = world(FAR, &brushes, &[person("m", [-400.0, 0.0, 200.0], UP), relay("lift", "Enable")]);
    let mut s = play(&mut w, Some(&by_the_lift()));
    run(&mut s, &mut w, 8.0);
    assert!(feet(&w, "m")[1] < 1.0);
    // A wire starts it.
    let relay = at(&w, "relay");
    s.fire_thing_output(&mut w, relay, "OnTrigger");
    run(&mut s, &mut w, 40.0);
    assert!(near(feet(&w, "m"), [600.0, 200.0, 0.0], 40.0), "{:?}", feet(&w, "m"));
}

/// A platform on a path goes sideways over a gap, and waits at each end.
#[test]
fn it_is_carried_across() {
    let stop = |id: &str, x: f64, next: &str| thing("pathnode", id, [x, 392.0, 0.0], &format!(r#","next_node":"{next}","wait_time":3"#));
    let brushes = [
        brush("one", [-900.0, 0.0, -300.0], [-300.0, 400.0, 300.0], ""),
        brush("two", [300.0, 0.0, -300.0], [900.0, 400.0, 300.0], ""),
        brush("raft", [-290.0, 384.0, -64.0], [-162.0, 400.0, 64.0], r#","is_mover":true,"start_on":true,"path_target":"P","speed":100"#),
    ];
    use LinkKind::{Mover, Walk};
    let nav = mesh(&[[-600.0, 400.0, 0.0], [-350.0, 400.0, 0.0], [350.0, 400.0, 0.0], [600.0, 400.0, 0.0]], &[(0, 1, Walk, ""), (1, 2, Mover, "raft"), (2, 3, Walk, "")]);
    let mut w = world(FAR, &brushes, &[person("m", [-700.0, 400.0, 0.0], r#","non_hostile":true,"walk_to":"700 400 0""#), stop("P", -226.0, "Q"), stop("Q", 226.0, "P")]);
    let mut s = play(&mut w, Some(&nav));
    let mut way = Vec::new();
    for _ in 0..80 {
        run(&mut s, &mut w, 0.5);
        way.push(feet(&w, "m"));
    }
    assert!(near(feet(&w, "m"), [700.0, 400.0, 0.0], 40.0), "{way:?}");
    assert!(way.iter().all(|p| p[1] > 390.0), "it never fell: {way:?}");
}

#[test]
fn it_drops_from_a_ledge() {
    let mut nav = mesh(&[[500.0, 200.0, 0.0], [160.0, 200.0, 0.0], [-100.0, 0.0, 0.0]], &[(0, 1, LinkKind::Walk, ""), (1, 2, LinkKind::Drop, "")]);
    nav.meshes[0].links[1].one_way = true;
    let down = r#","non_hostile":true,"walk_to":"-400 0 0""#;
    let mut w = world(FAR, &ledge()[..1], &[person("m", [600.0, 200.0, 0.0], down)]);
    let mut s = play(&mut w, Some(&nav));
    run(&mut s, &mut w, 20.0);
    assert!(near(feet(&w, "m"), [-400.0, 0.0, 0.0], 40.0), "{:?}", feet(&w, "m"));
}

#[test]
fn it_steps_through_a_portal() {
    let whole = vec![brush("w", [-8.0, 0.0, -2048.0], [8.0, 512.0, 2048.0], "")];
    let portal = |id: &str, to: &str, x: f64, yaw: f64| {
        thing("portal", id, [x, 100.0, -200.0], &format!(r#","type":"portal","portal_target":"{to}","width":200,"height":200,"rotation":[{yaw},0,0],"active":true,"portal_direction":"both""#))
    };
    let nav = mesh(&[[-300.0, 0.0, 0.0], [-60.0, 0.0, -200.0], [60.0, 0.0, -200.0], [300.0, 0.0, 0.0]], &[(0, 1, LinkKind::Walk, ""), (1, 2, LinkKind::Portal, "p"), (2, 3, LinkKind::Walk, "")]);
    let go = |on: &str| {
        let p = portal("p", "q", -9.0, 270.0).replace(r#""active":true"#, on);
        let mut w = world(FAR, &whole, &[person("m", [-400.0, 0.0, 0.0], TO), p, portal("q", "p", 9.0, 90.0)]);
        let mut s = play(&mut w, Some(&nav));
        run(&mut s, &mut w, 25.0);
        feet(&w, "m")
    };
    let p = go(r#""active":true"#);
    assert!(near(p, [400.0, 0.0, 0.0], 40.0), "{p:?}");
    let p = go(r#""active":false"#);
    assert!(p[0] < 0.0, "{p:?}");
}

/// A wall that is turned stands in nobody's way with the corners of its box.
#[test]
fn it_steps_through_a_portal_in_a_turned_wall() {
    // Two walls, each turned by 22.5 degrees, a portal on each.
    let (c, s) = (22.5f64.to_radians().cos(), 22.5f64.to_radians().sin());
    let turned = |id: &str, at: [f64; 3], yaw: f64| {
        let (n, r) = ([yaw.to_radians().sin(), yaw.to_radians().cos()], [yaw.to_radians().cos(), -yaw.to_radians().sin()]);
        let plane = |x: f64, y: f64, z: f64, d: f64| format!(r#"{{"n":[{x},{y},{z}],"d":{d},"texture":"default.png"}}"#);
        let planes = [plane(0.0, 1.0, 0.0, 256.0), plane(0.0, -1.0, 0.0, 256.0), plane(n[0], 0.0, n[1], 16.0), plane(-n[0], 0.0, -n[1], 16.0), plane(r[0], 0.0, r[1], 300.0), plane(-r[0], 0.0, -r[1], 300.0)];
        let (x, z) = (300.0 * c + 16.0 * s, 300.0 * s + 16.0 * c);
        brush(id, [at[0] - x, at[1] - 256.0, at[2] - z], [at[0] + x, at[1] + 256.0, at[2] + z], &format!(r#","geometry":{{"planes":[{}]}}"#, planes.join(",")))
    };
    // (And one between them: there is no other way.)
    let between = brush("w3", [992.0, 0.0, -2048.0], [1008.0, 512.0, 4096.0], "");
    let walls = [turned("w1", [0.0, 256.0, 1000.0], 157.5), turned("w2", [2000.0, 256.0, 1000.0], 202.5), between];
    let out = |x: f64, yaw: f64, d: f64| [x + yaw.to_radians().sin() * d, 0.0, 1000.0 + yaw.to_radians().cos() * d];
    let portal = |id: &str, to: &str, x: f64, yaw: f64| {
        let p = out(x, yaw, 17.0);
        thing("portal", id, [p[0], 144.0, p[2]], &format!(r#","type":"portal","portal_target":"{to}","width":240,"height":288,"rotation":[{yaw},0,0],"active":true,"portal_direction":"both""#))
    };
    let nav = mesh(
        &[out(0.0, 157.5, 300.0), out(0.0, 157.5, 76.0), out(2000.0, 202.5, 76.0), out(2000.0, 202.5, 300.0)],
        &[(0, 1, LinkKind::Walk, ""), (1, 2, LinkKind::Portal, "p"), (2, 3, LinkKind::Walk, "")],
    );
    let (from, to) = (out(0.0, 157.5, 400.0), out(2000.0, 202.5, 400.0));
    let walk = format!(r#","non_hostile":true,"walk_to":"{} 0 {}""#, to[0], to[2]);
    let mut w = world(FAR, &walls, &[person("m", from, &walk), portal("p", "q", 0.0, 157.5), portal("q", "p", 2000.0, 202.5)]);
    let mut s = play(&mut w, Some(&nav));
    run(&mut s, &mut w, 20.0);
    assert!(near(feet(&w, "m"), to, 60.0), "{:?} instead of {to:?}", feet(&w, "m"));
}

/// Stairs as steep as people build them: 16 up for every 16 on. And a wall
/// lower than half a body is still a wall.
#[test]
fn it_climbs_steep_stairs_but_no_low_wall() {
    let mut all: Vec<String> = (0..6).map(|k| {
        let k = f64::from(k);
        brush(&format!("s{k}"), [k * 16.0, 0.0, -200.0], [96.0, 16.0 + k * 16.0, 200.0], "")
    }).collect();
    all.push(brush("top", [96.0, 0.0, -200.0], [600.0, 96.0, 200.0], ""));
    let nav = mesh(&[[-300.0, 0.0, 0.0], [300.0, 96.0, 0.0]], &[(0, 1, LinkKind::Walk, "")]);
    let up = r#","non_hostile":true,"walk_to":"400 96 0""#;
    let mut w = world(FAR, &all, &[person("m", [-400.0, 0.0, 0.0], up)]);
    let mut s = play(&mut w, Some(&nav));
    run(&mut s, &mut w, 15.0);
    assert!(near(feet(&w, "m"), [400.0, 96.0, 0.0], 40.0), "{:?}", feet(&w, "m"));

    let low = [brush("low", [0.0, 0.0, -2048.0], [16.0, 30.0, 2048.0], "")];
    let mut w = world(FAR, &low, &[person("m", [-400.0, 0.0, 0.0], TO)]);
    let mut s = play(&mut w, Some(&nav));
    run(&mut s, &mut w, 15.0);
    assert!(feet(&w, "m")[0] < 0.0, "{:?}", feet(&w, "m"));
}

/// Stairs steeper than that, between walls, and it comes at them aslant.
#[test]
fn it_climbs_the_steepest_stairs() {
    for on in [14.0, 12.0] {
        let mut all: Vec<String> = (0..6).map(|k| {
            let k = f64::from(k);
            brush(&format!("s{k}"), [k * on, 0.0, -200.0], [6.0 * on, 16.0 + k * 16.0, 200.0], "")
        }).collect();
        all.push(brush("top", [6.0 * on, 0.0, -200.0], [600.0, 96.0, 200.0], ""));
        let nav = mesh(&[[-100.0, 0.0, -100.0], [300.0, 96.0, 100.0]], &[(0, 1, LinkKind::Walk, "")]);
        let up = r#","non_hostile":true,"walk_to":"400 96 100""#;
        let mut w = world(FAR, &all, &[person("m", [-200.0, 0.0, -150.0], up)]);
        let mut s = play(&mut w, Some(&nav));
        run(&mut s, &mut w, 15.0);
        assert!(near(feet(&w, "m"), [400.0, 96.0, 100.0], 40.0), "{on}: {:?}", feet(&w, "m"));
    }
}

/// A gap it falls into, too wide for its middle, is no clear way, though its
/// shoulders reach over it: it goes round by the nodes.
#[test]
fn it_goes_round_a_crack_it_would_fall_into() {
    use LinkKind::Walk as W;
    let all = [
        brush("near", [-600.0, 0.0, -600.0], [0.0, 60.0, 600.0], ""),
        brush("far", [36.0, 0.0, -600.0], [600.0, 60.0, 600.0], ""),
        brush("over", [0.0, 0.0, 400.0], [36.0, 60.0, 600.0], ""),
        brush("end", [0.0, 0.0, -600.0], [36.0, 200.0, -580.0], ""),
    ];
    let nav = mesh(&[[-200.0, 60.0, 0.0], [-60.0, 60.0, 500.0], [90.0, 60.0, 500.0], [300.0, 60.0, 0.0]], &[(0, 1, W, ""), (1, 2, W, ""), (2, 3, W, "")]);
    let to = r#","non_hostile":true,"walk_to":"400 60 0""#;
    let mut w = world(FAR, &all, &[person("m", [-300.0, 60.0, 0.0], to)]);
    let mut s = play(&mut w, Some(&nav));
    for _ in 0..60 {
        run(&mut s, &mut w, 0.25);
        assert!(feet(&w, "m")[1] > 40.0, "it fell in: {:?}", feet(&w, "m"));
    }
    assert!(near(feet(&w, "m"), [400.0, 60.0, 0.0], 40.0), "{:?}", feet(&w, "m"));
}

/// On a ramp it stands on the slope, not on the ramp's box: a tall ramp's
/// is over its head, and it would float above a low one.
#[test]
fn it_walks_up_a_ramp_on_its_slope() {
    // 256 up in 512.
    let n = 1.25f64.sqrt();
    let plane = |x: f64, y: f64, z: f64, d: f64| format!(r#"{{"n":[{x},{y},{z}],"d":{d},"texture":"default.png"}}"#);
    let planes = [plane(-0.5 / n, 1.0 / n, 0.0, 0.0), plane(0.0, -1.0, 0.0, 128.0), plane(1.0, 0.0, 0.0, 256.0), plane(0.0, 0.0, 1.0, 200.0), plane(0.0, 0.0, -1.0, 200.0)];
    let ramp = brush("ramp", [0.0, 0.0, -200.0], [512.0, 256.0, 200.0], &format!(r#","geometry":{{"planes":[{}]}}"#, planes.join(",")));
    let all = [ramp, brush("top", [512.0, 0.0, -200.0], [1200.0, 256.0, 200.0], "")];
    let nav = mesh(&[[-300.0, 0.0, 0.0], [700.0, 256.0, 0.0]], &[(0, 1, LinkKind::Walk, "")]);
    let mut w = world(FAR, &all, &[person("m", [-400.0, 0.0, 0.0], r#","non_hostile":true,"walk_to":"900 256 0""#)]);
    let mut s = play(&mut w, Some(&nav));
    let mut seen = 0;
    for _ in 0..90 {
        run(&mut s, &mut w, 0.2);
        let at = feet(&w, "m");
        if (20.0..490.0).contains(&at[0]) {
            assert!((at[1] - at[0] / 2.0).abs() < 8.0, "{at:?} is not on the slope");
            seen += 1;
        }
    }
    assert!(seen > 3 && near(feet(&w, "m"), [900.0, 256.0, 0.0], 40.0), "{seen} {:?}", feet(&w, "m"));
}

/// A wire that names a link by its UUID.
#[test]
fn wires_switch_links() {
    let mut nav = round_the_wall();
    let link = nav.meshes[0].links[1].id.clone();
    nav.meshes[0].links[1].on = false;
    let mut w = world(FAR, &wall(), &[person("m", [-400.0, 0.0, 0.0], TO), relay(&link, "Enable")]);
    let mut s = play(&mut w, Some(&nav));
    s.gameplay.state.log = Some(Vec::new());
    run(&mut s, &mut w, 10.0);
    assert!(feet(&w, "m")[2] < 400.0);
    assert!(s.monsters.ai.save_navigation(&w, Some(&nav)).is_empty(), "nothing was switched");
    let relay = at(&w, "relay");
    s.fire_thing_output(&mut w, relay, "OnTrigger");
    run(&mut s, &mut w, 30.0);
    assert!(near(feet(&w, "m"), [400.0, 0.0, 0.0], 40.0), "{:?} {:?}", feet(&w, "m"), s.gameplay.state.log);
    let saved = s.monsters.ai.save_navigation(&w, Some(&nav));
    assert_eq!(saved.get("switched").and_then(|m| m.get(&link)), Some(&Value::Bool(true)), "a save has what is");
}

/// What they do after a load is what they did after the save: on the same
/// way, and looking for it again in the same tick.
#[test]
fn a_load_goes_on_by_the_same_ways() {
    let nav = round_the_wall();
    // (Every other one strays.)
    let ways = [TO.to_string(), format!(r#"{TO},"strays":60"#)];
    let people: Vec<String> = (0..12).map(|i| person(&format!("m{i}"), [-900.0 + 70.0 * f64::from(i % 6), 0.0, 90.0 * f64::from(i)], &ways[i as usize % 2])).collect();
    let begin = || {
        let mut w = world(FAR, &wall(), &people);
        (play(&mut w, Some(&nav)), w)
    };
    let tick = |s: &mut PlaySession, w: &mut World| {
        run(s, w, 1.01 / 60.0);
        w.things.pos.iter().map(|p| p.to_array().map(f64::to_bits)).collect::<Vec<_>>()
    };
    let (mut s, mut w) = begin();
    let mut loaded = Vec::new();
    for t in 0..900 {
        if [1, 77, 250, 500].contains(&t) {
            let saved = s.capture_save(&w, "maps/x.json", "now");
            let (mut s, mut w) = begin();
            s.restore_save(&mut w, fio_format::savegame::plan(saved, None, "maps/x.json", true).unwrap());
            loaded.push((t, s, w));
        }
        let was = tick(&mut s, &mut w);
        for (from, s, w) in &mut loaded {
            assert!(tick(s, w) == was, "saved at {from}, another way at {t}");
        }
    }
}

#[test]
fn where_it_sticks_is_counted() {
    // The gap is walled up; the mesh does not know.
    let mut brushes = wall();
    brushes.push(brush("new", [-8.0, 0.0, 540.0], [8.0, 200.0, 660.0], ""));
    let mut w = world(FAR, &brushes, &[person("m", [-400.0, 0.0, 0.0], TO)]);
    let nav = round_the_wall();
    let mut s = play(&mut w, Some(&nav));
    run(&mut s, &mut w, 30.0);
    let found = s.take_nav().stuck;
    assert!(found.iter().any(|f| f.mesh == nav.meshes[0].id && f.pos[2] > 500.0), "{found:?}");
}

#[test]
fn a_mesh_that_is_not_there_is_told_once() {
    let lost = r#","navigation":"3a0c6a1e-0000-4000-8000-000000000001""#;
    let mut w = world(FAR, &wall(), &[person("m", [-400.0, 0.0, 0.0], &format!("{TO}{lost}"))]);
    let mut s = play(&mut w, Some(&round_the_wall()));
    s.gameplay.state.log = Some(Vec::new());
    run(&mut s, &mut w, 3.0);
    let log = s.gameplay.state.log.take().unwrap();
    assert_eq!(log.iter().filter(|l| l.0 == "Navigation").count(), 1, "{log:?}");
}

#[test]
fn a_walk_is_recorded() {
    let mut w = world([0.0, 40.0, -600.0], &[], &[]);
    let mut s = play(&mut w, None);
    assert!(s.nav_record(Some("Nobody")).is_err());
    s.nav_record(Some("walkers")).unwrap();
    let walk = |s: &mut PlaySession, w: &mut World, turn: f64, seconds: f64| {
        s.players.body.angle += turn;
        for _ in 0..(seconds * 60.0) as usize {
            s.step(w, &TickInput { keys: fio_sim::input::Keys::W, ..Default::default() });
        }
    };
    for turn in [0.0, 90.0, 90.0, 90.0] {
        walk(&mut s, &mut w, turn, 2.0);
    }
    walk(&mut s, &mut w, 0.0, 0.3);
    let told = s.nav_recorder().unwrap().told.clone();
    let (nodes, links) = s.nav_recorded_now();
    let nav = s.take_nav().recorded.expect("something");
    let m = &nav.meshes[0];
    assert!(nodes >= 4 && links >= nodes, "a square, closed: {:?} {told:?}", m.nodes.iter().map(|n| n.pos).collect::<Vec<_>>());
    assert!(told.is_some_and(|t| t.text.contains("loop")));
    assert!(m.nodes.iter().all(|n| n.pos[1].abs() < 2.0), "on the floor: {:?}", m.nodes);
    assert!(s.take_nav().recorded.is_none());
}

/// The whole of it: somebody walks from one side of a wall to the other, and a
/// monster that is sent there goes the way they went.
#[test]
fn a_monster_goes_by_a_way_that_was_walked() {
    let mut w = world([400.0, 40.0, 0.0], &wall(), &[]);
    let mut s = play(&mut w, None);
    s.nav_record(None).unwrap();
    for [x, z] in [[300.0, 600.0], [-300.0, 600.0], [-400.0, 0.0]] {
        for tick in 0.. {
            assert!(tick < 1200, "on the way to {x}, {z}: {:?}", s.players.body.pos);
            let [px, _, pz] = s.players.body.pos.to_array().map(f64::from);
            if (x - px).hypot(z - pz) < 24.0 {
                break;
            }
            s.players.body.angle = (x - px).atan2(z - pz);
            s.step(&mut w, &TickInput { keys: fio_sim::input::Keys::W, ..Default::default() });
        }
    }
    let nav = s.take_nav().recorded.expect("a way was walked");
    let mut w = world(FAR, &wall(), &[person("m", [-400.0, 0.0, 0.0], TO)]);
    let mut s = play(&mut w, Some(&nav));
    run(&mut s, &mut w, 30.0);
    assert!(near(feet(&w, "m"), [400.0, 0.0, 0.0], 40.0), "{:?}", feet(&w, "m"));
    assert!(s.take_nav().stuck.is_empty());
}

fn learning() -> Navigation {
    let mut nav = round_the_wall();
    nav.meshes[0].learns = true;
    nav
}

fn heats(nav: &Navigation) -> Vec<u32> {
    nav.meshes[0].links.iter().map(|l| l.heat).collect()
}

#[test]
fn a_mesh_that_learns_keeps_count_of_the_ways_that_are_walked() {
    let mut w = world(FAR, &wall(), &[person("m", [-400.0, 0.0, 0.0], TO)]);
    let mut s = play(&mut w, Some(&learning()));
    run(&mut s, &mut w, 20.0);
    let hot = s.nav_heat().unwrap().busiest([0.0; 3], 1, None).expect("a way was gone");
    assert!(learning().meshes[0].nodes.iter().any(|n| n.pos == hot));
    let nav = s.take_nav().heat.expect("something was learned");
    assert!(heats(&nav).iter().any(|h| *h > 0) && heats(&nav).iter().all(|h| *h <= 1), "one walk: {:?}", heats(&nav));
    // Nobody is anywhere else for it, and a mesh that does not learn keeps
    // nothing.
    let walk = |nav: &Navigation| {
        let mut w = world(FAR, &wall(), &[person("m", [-400.0, 0.0, 0.0], TO)]);
        let mut s = play(&mut w, Some(nav));
        run(&mut s, &mut w, 20.0);
        (feet(&w, "m"), s.take_nav().heat.is_some())
    };
    assert_eq!(walk(&round_the_wall()), (feet(&w, "m"), false));
    // The next play begins with it.
    assert_eq!(walk(&nav).0, feet(&w, "m"));
}

#[test]
fn a_player_s_walk_counts_too() {
    let mut w = world([0.0, 40.0, -600.0], &[], &[]);
    let mut nav = mesh(&[[0.0, 0.0, -600.0], [-200.0, 0.0, -600.0], [-400.0, 0.0, -600.0], [600.0, 0.0, -600.0]], &[(0, 1, LinkKind::Walk, ""), (1, 2, LinkKind::Walk, ""), (0, 3, LinkKind::Walk, "")]);
    nav.meshes[0].learns = true;
    let mut s = play(&mut w, Some(&nav));
    for _ in 0..240 {
        s.step(&mut w, &TickInput { keys: fio_sim::input::Keys::W, ..Default::default() });
        s.step_monster_ai(&mut w);
    }
    assert_eq!(heats(&s.take_nav().heat.unwrap()), [1, 1, 0]);
}

/// Whoever wakes, shoots or stands where, a save taken at any time goes on
/// with the heat and with where everyone was last at.
#[test]
fn a_load_goes_on_with_the_same_heat() {
    let nav = learning();
    let people: Vec<String> = (0..8).map(|i| person(&format!("m{i}"), [-900.0 + 70.0 * f64::from(i % 6), 0.0, 90.0 * f64::from(i)], TO)).collect();
    let begin = || {
        let mut w = world(FAR, &wall(), &people);
        (play(&mut w, Some(&nav)), w)
    };
    let (mut s, mut w) = begin();
    let mut loaded = Vec::new();
    for t in 0..90 {
        if [1, 17, 40].contains(&t) {
            let saved = s.capture_save(&w, "maps/x.json", "now");
            let (mut s, mut w) = begin();
            s.restore_save(&mut w, fio_format::savegame::plan(saved, None, "maps/x.json", true).unwrap());
            loaded.push((t, s, w));
        }
        run(&mut s, &mut w, 0.2);
        for (from, s2, w2) in &mut loaded {
            run(s2, w2, 0.2);
            assert_eq!(s2.nav_heat(), s.nav_heat(), "saved at {from}, another at {t}");
        }
    }
    assert!(heats(&s.take_nav().heat.unwrap()).iter().any(|h| *h > 4));
}

/// Navigation goes round what is solid and stays where it is: not round what
/// physics moves, a mover carries, or turns, nor what is only seen.
#[test]
fn furniture_is_what_stays_where_it_is() {
    let drum = |kind: &str, id: &str, x: f64, more: &str| thing(kind, id, [x, 60.0, 0.0], &format!(r#","model_path":"assets/models/Oil_Drum.obj"{more}"#));
    let lift = brush("lift", [900.0, 0.0, 0.0], [964.0, 16.0, 64.0], r#","is_mover":true,"brush_group":"Car""#);
    let things = [
        drum("prop", "drum", 100.0, ""),
        drum("prop", "sized", 200.0, r#","collision_size":[40,80,20]"#),
        drum("prop", "pieces", 300.0, r#","collision_shape":"simple""#),
        drum("prop", "seen", 400.0, r#","no_collision":true"#),
        drum("prop", "carried", 500.0, r#","brush_group":"Car""#),
        drum("prop", "turning", 600.0, r#","rotate_enabled":true"#),
        drum("prop_physics", "loose", 700.0, ""),
        drum("prop_physics", "fixed", 800.0, r#","physics_enabled":false"#),
    ];
    let w = world(FAR, &[lift], &things);
    let mut assets = fio_sim::assets::Assets::new(&fio_sim::assets::default_project_root());
    let all = fio_sim::model_collision::furniture(&w, &mut assets);
    let mut ids: Vec<&str> = all.iter().map(|f| f.id.as_str()).collect();
    ids.dedup();
    assert_eq!(ids, ["drum", "sized", "pieces", "fixed"]);
    let of = |id: &str| all.iter().find(|f| f.id == id).unwrap();
    assert_eq!((of("sized").lo, of("sized").hi), ([180.0, 20.0, -10.0], [220.0, 100.0, 10.0]));
    let drum = of("drum");
    assert!(drum.lo[0] < 100.0 && drum.hi[0] > 100.0 && drum.hi[1] > drum.lo[1], "{drum:?}");
    let mut scene = fio_nav::Scene::of(&w, None);
    assert!(scene.stands([200.0, 0.0, 0.0], 64.0, 96.0, 18.0));
    scene.furnish(all.clone());
    assert!(!scene.stands([200.0, 0.0, 0.0], 64.0, 96.0, 18.0));
}

/// Posts in a hall that its look takes for passed, going in strides and to
/// the side as it likes, and its steps do not get by. It stood there for good,
/// for the same look found the same again; now it goes round by the nodes. A
/// load in the middle of it changes nothing.
#[test]
fn what_looks_clear_and_is_not_is_left_alone() {
    // Each: where it starts, and the posts (x, z, wide, long, high).
    let halls = [
        (-8.0, [[132.0, -128.0, 36.0, 64.0, 256.0], [220.0, 128.0, 48.0, 56.0, 256.0], [100.0, -172.0, 72.0, 152.0, 256.0]]),
        (4.0, [[268.0, -192.0, 76.0, 36.0, 256.0], [280.0, -96.0, 52.0, 92.0, 256.0], [228.0, -152.0, 28.0, 160.0, 40.0]]),
        (-16.0, [[132.0, 180.0, 52.0, 52.0, 256.0], [196.0, 8.0, 72.0, 136.0, 256.0], [136.0, 120.0, 52.0, 136.0, 24.0]]),
    ];
    let nodes = [[-40.0, 0.0, 0.0], [-40.0, 0.0, -400.0], [500.0, 0.0, -400.0], [600.0, 0.0, 0.0]];
    let nav = mesh(&nodes, &[0, 1, 2].map(|i| (i, i + 1, LinkKind::Walk, "")));
    let to = r#","non_hostile":true,"walk_to":"600 0 0""#;
    for (z, posts) in halls {
        let mut walls = vec![
            brush("n", [60.0, 0.0, 200.0], [400.0, 256.0, 210.0], ""),
            brush("s", [60.0, 0.0, -210.0], [400.0, 256.0, -200.0], ""),
        ];
        for (k, [x, z, wide, long, high]) in posts.into_iter().enumerate() {
            walls.push(brush(&format!("p{k}"), [x, 0.0, z], [x + wide, high, z + long], ""));
        }
        let mut w = world(FAR, &walls, &[person("m", [0.0, 0.0, z], to)]);
        let mut s = play(&mut w, Some(&nav));
        run(&mut s, &mut w, 8.0);
        let ways = s.monsters.ai.save_ways(&w);
        s.monsters.ai.restore_ways(&w, &ways);
        assert_eq!(s.monsters.ai.save_ways(&w), ways);
        run(&mut s, &mut w, 52.0);
        assert!(near(feet(&w, "m"), [600.0, 0.0, 0.0], 40.0), "{z}: {:?}", feet(&w, "m"));
    }
}

/// A flyer goes for what lies so low that its middle does not come down to it.
#[test]
fn a_flyer_goes_over_what_lies_low() {
    let mut nav = mesh(&[[-300.0, 16.0, 400.0], [300.0, 16.0, 400.0]], &[(0, 1, LinkKind::Walk, "")]);
    nav.meshes[0].used_by = fio_nav::Users::Flying;
    let block = brush("block", [-8.0, 0.0, -2048.0], [8.0, 3000.0, 200.0], "");
    let more = r#","monster_type":"flying","sprite_width":160,"sprite_height":160,"non_hostile":true,"walk_to":"400 60 0""#;
    let mut w = world(FAR, &[block], &[person("m", [-300.0, 40.0, 0.0], more)]);
    let mut s = play(&mut w, Some(&nav));
    let there = (0..60).any(|_| {
        run(&mut s, &mut w, 0.5);
        let at = feet(&w, "m");
        (at[0] - 400.0).abs() + at[2].abs() < 24.0
    });
    assert!(there, "{:?}", feet(&w, "m"));
}

/// A flyer that comes at a ledge a little too low goes up past it, and from
/// under one to its side: without stopping to look for another way.
#[test]
fn a_flyer_gets_past_a_ledge() {
    let more = |to: &str| format!(r#","monster_type":"flying","sprite_width":160,"sprite_height":160,"non_hostile":true,"walk_to":"{to}""#);
    let flies = |from: P3, to: P3, walls: &[String], seconds: f64| {
        let mut nav = mesh(&[from, to], &[(0, 1, LinkKind::Walk, "")]);
        nav.meshes[0].used_by = fio_nav::Users::Flying;
        let aim = format!("{} {} {}", to[0], to[1] + 80.0, to[2]);
        let mut w = world(FAR, walls, &[person("m", [from[0], from[1] - 16.0, from[2]], &more(&aim))]);
        let mut s = play(&mut w, Some(&nav));
        let there = (0..(seconds * 4.0) as usize).any(|_| {
            run(&mut s, &mut w, 0.25);
            let at = feet(&w, "m");
            (at[0] - to[0]).abs() + (at[2] - to[2]).abs() + (at[1] + 16.0 - to[1]).abs() < 48.0
        });
        (there, feet(&w, "m"))
    };
    // Its top is 20 higher than it flies.
    let block = brush("block", [0.0, 0.0, -2048.0], [2048.0, 220.0, 2048.0], "");
    let (there, at) = flies([-60.0, 200.0, 0.0], [300.0, 224.0, 0.0], &[block], 6.0);
    assert!(there, "over the block: {at:?}");
    // It is under the edge of a shelf by 20, and goes above.
    let shelf = brush("shelf", [-2048.0, 300.0, -2048.0], [-20.0, 320.0, 2048.0], "");
    let (there, at) = flies([0.0, 40.0, 0.0], [10.0, 500.0, 0.0], &[shelf], 9.0);
    assert!(there, "past the shelf: {at:?}");
}
