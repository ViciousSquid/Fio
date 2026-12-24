//! Who is near and who sees whom, against a plain comparison of everyone
//! with everyone; and the real sandbox over the real host.

use std::sync::Arc;
use std::time::Instant;

use fio_game::{Host as _, Near, NearAnswer};
use fio_world::World;

use super::super::ground::Ground;
use super::super::{tests, Host};
use crate::session::PlaySession;

/// Numbers from 0 to 1.
fn dice(mut state: u64) -> impl FnMut() -> f64 {
    move || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as f64 / (1u64 << 31) as f64
    }
}

fn person(id: &str, at: [f64; 3], more: &str) -> String {
    let [x, y, z] = at;
    format!(r#",{{"type":"monster","pos":[{x:?},{y:?},{z:?}],"properties":{{"name":"{id}","id":"{id}","health":70,"disabled":true{more}}}}}"#)
}

/// `count` people over a square, of all heights of eyes.
fn crowd(count: usize, wide: f64) -> (String, Vec<String>) {
    let mut d = dice(count as u64);
    let ids: Vec<String> = (0..count).map(|i| format!("c{i}")).collect();
    let kinds = ["", r#","monster_type":"human","sprite_height":192"#, r#","monster_type":"flying""#];
    let people = ids.iter().enumerate().map(|(i, id)| {
        let at = [(d() - 0.5) * wide, 70.0 + 60.0 * d(), (d() - 0.5) * wide];
        person(id, at, kinds[i % 3])
    });
    (people.collect(), ids)
}

/// Walls with gaps between, in rows.
fn walls(wide: f64, every: f64) -> String {
    let n = (wide / every) as i64;
    let one = |i: i64| {
        let (x, z) = ((i % n - n / 2) as f64 * every, (i / n - n / 2) as f64 * every);
        let size = if i % 2 == 0 { [16.0, 256.0, every * 0.7] } else { [every * 0.7, 256.0, 16.0] };
        format!(r#"{{"id":"w{i}","pos":[{x:?},128,{z:?}],"size":{size:?}}}"#)
    };
    (0..n * n).map(one).collect::<Vec<_>>().join(",")
}

fn walled(count: usize, wide: f64, every: f64) -> (World, Vec<String>) {
    let (people, ids) = crowd(count, wide);
    let text = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","pos":[0,-8,0],"size":[{wide:?},16,{wide:?}]}},{}],
        "things":[{{"type":"playerstart","pos":[0,40,0],"properties":{{"type":"playerstart","id":"s","primary":true}}}}{people}]}}"#,
        walls(wide, every)
    );
    (World::from_level(&fio_json::parse(&text).unwrap()).unwrap(), ids)
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn told(a: &NearAnswer) -> Vec<(u32, u32, f32)> {
    a.found.iter().map(|n| (n.from, n.to, n.distance)).collect()
}

/// Everyone with everyone, by the calls that ask about one.
fn plainly(h: &mut Host, from: &[String], to: &[String], radius: f64, most: u32, sight: bool) -> Vec<Near> {
    let mut found = Vec::new();
    for (i, a) in from.iter().enumerate() {
        let Some(p) = h.position(a) else { continue };
        let mut near = Vec::new();
        for (j, b) in to.iter().enumerate() {
            let Some(q) = h.position(b).filter(|_| a != b) else { continue };
            let far = (0..3).map(|k| (q[k] - p[k]) * (q[k] - p[k])).sum::<f64>();
            if far <= radius * radius {
                near.push((far, j, b));
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        near.retain(|n| !sight || h.value(a, &format!("sees:{}", n.2)).unwrap() == "true");
        near.truncate(most as usize);
        found.extend(near.iter().map(|n| Near { from: i as u32, to: n.1 as u32, distance: n.0.sqrt() as f32 }));
    }
    found
}

#[test]
fn a_crowd_is_answered_as_by_comparing_everyone() {
    let (mut w, mut ids) = walled(200, 3000.0, 400.0);
    let mut s = PlaySession::start(&mut w).unwrap();
    ids.extend(names(&["!player", "gone", "", "c7", "c7", "w3"]));
    let mut h = Host { s: &mut s, world: &mut w };
    for (radius, most) in [(0.0, 5), (30.0, 1), (333.0, 64), (900.0, 3), (900.0, 64), (1e6, 7)] {
        for sight in [false, true] {
            let answer = h.near(&ids, &ids, radius, most, sight);
            assert_eq!(answer.found, plainly(&mut h, &ids, &ids, radius, most, sight), "{radius} {most} {sight}");
            assert_eq!(answer.lines > 0, sight && radius > 0.0);
        }
    }
    let far = h.near(&ids, &ids, 333.0, 64, false);
    assert!(far.measured < 204 * 204 / 4, "only those round about are measured: {}", far.measured);
    let (all, seen) = (h.near(&ids, &ids, 900.0, 64, false), h.near(&ids, &ids, 900.0, 64, true));
    assert!(!seen.found.is_empty() && seen.found.len() < all.found.len(), "some are behind walls");

    // Asked in parts, the parts make up the whole, and so does the cost.
    let whole = h.near(&ids, &ids, 700.0, 6, true);
    let mut sum = NearAnswer::default();
    for (n, part) in ids.chunks(37).enumerate() {
        let a = h.near(part, &ids, 700.0, 6, true);
        sum.found.extend(a.found.iter().map(|f| Near { from: f.from + 37 * n as u32, ..*f }));
        (sum.measured, sum.lines) = (sum.measured + a.measured, sum.lines + a.lines);
    }
    assert_eq!(whole, sum);
}

#[test]
fn the_same_on_one_core_and_on_many() {
    let (mut w, ids) = walled(300, 3000.0, 300.0);
    let mut s = PlaySession::start(&mut w).unwrap();
    s.grid.set_terrain(Some(Arc::new(hills())));
    let (s, w) = (&s, &w);
    // (A session is not shared between threads, so each pool is made round it.)
    let ask = |cores: usize| {
        let mut out = None;
        let grid = &s.grid;
        let places = super::places(s, w, &ids);
        let mut ground = Ground::default();
        ground.follow(grid);
        fio_par::with_threads(cores, || out = Some(super::answer(grid, &ground, &places, &places, 800.0, 10, true)));
        out.unwrap()
    };
    let one = ask(1);
    assert!(one.found.len() > 300);
    assert_eq!(one, ask(4));
    assert_eq!(one, ask(7));
}

#[test]
fn ties_go_by_the_list_and_nobody_is_near_themselves() {
    let spots = [("a", 0.0), ("b", 100.0), ("c", -100.0), ("d", 100.0)];
    let more: String = spots.iter().map(|(id, z)| person(id, [-700.0, 96.0, *z], "")).collect();
    let mut w = tests::world(&more);
    let mut s = PlaySession::start(&mut w).unwrap();
    let mut h = Host { s: &mut s, world: &mut w };
    let a = names(&["a"]);
    let to = names(&["d", "a", "c", "gone", "b", "c", "a"]);
    let of = |x: NearAnswer| told(&x).iter().map(|n| (n.1, n.2)).collect::<Vec<_>>();
    assert_eq!(of(h.near(&a, &to, 100.0, 9, false)), [(0, 100.0), (2, 100.0), (4, 100.0), (5, 100.0)]);
    assert_eq!(of(h.near(&a, &to, 100.0, 2, true)), [(0, 100.0), (2, 100.0)]);
    assert_eq!(of(h.near(&a, &to, 99.9, 9, false)), []);
    // Two in one place are near each other, at no distance.
    assert_eq!(of(h.near(&names(&["b"]), &to, 0.0, 9, true)), [(0, 0.0)]);
    // The player by either word is one.
    let player = names(&["!player"]);
    assert!(h.near(&player, &names(&["player", "!player"]), 50.0, 9, false).found.is_empty());
}

#[test]
fn nothing_odd_does_harm() {
    let (mut w, ids) = walled(20, 500.0, 250.0);
    let r = w.things.ids.iter().position(|i| &**i == "c4").unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    // (By hand: no write puts one there.)
    let (h, far) = (w.things.handle(r), fio_math::DVec3::new(1e300, 0.0, 0.0));
    let before = w.things.pos[r];
    s.write_log.set_thing_pos(&mut w, h, far, false);
    assert_eq!(w.things.pos[r], before);
    w.things.pos[r] = far;
    let mut h = Host { s: &mut s, world: &mut w };
    let none = NearAnswer::default();
    for radius in [f64::NAN, f64::INFINITY, -1.0, f64::NEG_INFINITY] {
        assert_eq!(h.near(&ids, &ids, radius, 5, true), none);
    }
    assert_eq!(h.near(&ids, &ids, 100.0, 0, true), none);
    assert_eq!(h.near(&[], &ids, 100.0, 5, true), none);
    assert_eq!(h.near(&ids, &[], 100.0, 5, true), none);
    assert_eq!(h.near(&names(&["", "gone", "!player9"]), &ids, 1e6, 5, true), none);
    for radius in [f64::MIN_POSITIVE, 4e6, f64::MAX] {
        let found = h.near(&ids, &ids, radius, u32::MAX, true).found;
        assert!(found.iter().all(|n| n.from != 4 && n.to != 4), "one that is nowhere");
    }
    assert_eq!(h.near(&ids, &ids, f64::MAX, u32::MAX, false).found.len(), 19 * 18);
}

/// A line between two eyes is paid for by how far apart they stand: what a
/// map or a game says of their height makes it no longer.
#[test]
fn a_monster_of_any_height_is_looked_at_soon() {
    struct Flat;
    impl fio_physics::Terrain for Flat {
        fn is_solid(&self) -> bool {
            true
        }
        fn height_at(&self, _: f64, _: f64) -> Option<f64> {
            Some(-1e7)
        }
    }
    for height in ["1e30", "-1e30", "3e9", "1e308"] {
        let more = person("a", [0.0, 100.0, 0.0], &format!(r#","sprite_height":{height}"#)) + &person("b", [60.0, 100.0, 0.0], "");
        let mut w = tests::world(&more);
        let mut s = PlaySession::start(&mut w).unwrap();
        s.grid.set_terrain(Some(Arc::new(Flat)));
        let mut h = Host { s: &mut s, world: &mut w };
        let t = Instant::now();
        let answer = h.near(&names(&["a"]), &names(&["b"]), 100.0, 9, true);
        assert!(answer.lines <= 1 && t.elapsed().as_secs() < 2, "{height}: {:?}", t.elapsed());
    }
}

#[test]
fn a_closed_door_and_a_hill_are_in_the_way() {
    let text = r#"{"version":5,"brushes":[
        {"id":"floor","pos":[0,-8,0],"size":[4096,16,4096]},
        {"id":"left","pos":[0,128,-600],"size":[16,256,1000]},
        {"id":"right","pos":[0,128,600],"size":[16,256,1000]},
        {"id":"door","name":"door","pos":[0,128,0],"size":[16,256,200],"is_door":true,"door_speed":4000,"door_direction":"up","door_distance":300}
      ],"things":[
        {"type":"playerstart","pos":[1500,40,1500],"properties":{"type":"playerstart","id":"s","primary":true}}"#;
    let people = person("a", [-200.0, 96.0, 0.0], "") + &person("b", [200.0, 96.0, 0.0], "");
    let mut w = World::from_level(&fio_json::parse(&format!("{text}{people}]}}")).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    tests::run(&mut s, &mut w, 2);
    let (a, b) = (names(&["a"]), names(&["b"]));
    let sees = |s: &mut PlaySession, w: &mut World| {
        let mut h = Host { s, world: w };
        assert_eq!(h.near(&a, &b, 500.0, 1, false).found.len(), 1);
        let n = h.near(&a, &b, 500.0, 1, true).found.len();
        assert_eq!(n, h.near(&b, &a, 500.0, 1, true).found.len(), "either way");
        n == 1
    };
    assert!(!sees(&mut s, &mut w), "shut");
    s.fire_input(&mut w, "door", "Open", "");
    tests::run(&mut s, &mut w, 60);
    assert!(sees(&mut s, &mut w), "open");
    struct Hill;
    impl fio_physics::Terrain for Hill {
        fn is_solid(&self) -> bool {
            true
        }
        fn height_at(&self, x: f64, _: f64) -> Option<f64> {
            Some(300.0 - 4.0 * x.abs())
        }
    }
    s.grid.set_terrain(Some(Arc::new(Hill)));
    assert!(!sees(&mut s, &mut w), "a hill between");
}

#[test]
fn what_is_paged_out_is_near_and_stays_on_the_disk() {
    let plane = |n: [i32; 3], d: f64| format!(r#"{{"n":{n:?},"d":{d:?}}}"#);
    // Its middle is not at its `pos`.
    let shape = [plane([-1, 0, 0], 10.0), plane([1, 0, 0], 90.0), plane([0, -1, 0], 64.0), plane([0, 1, 0], 64.0), plane([0, 0, -1], 64.0), plane([0, 0, 1], 64.0)];
    let mut brushes = format!(r#"{{"id":"odd","pos":[7000,96,300],"size":[128,128,128],"geometry":{{"planes":[{}]}}}}"#, shape.join(","));
    brushes += r#",{"id":"floor","pos":[0,-8,0],"size":[20000,16,20000]},{"id":"box","pos":[7000,96,-300],"size":[64,64,64]}"#;
    let kinds = ["", r#","monster_type":"human","sprite_height":300"#, r#","monster_type":"flying""#];
    let people: String = (0..6).map(|i| person(&format!("f{i}"), [6800.0 + 90.0 * i as f64, 96.0, 0.0], kinds[i % 3])).collect();
    let text = format!(
        r#"{{"version":5,"brushes":[{brushes}],"things":[
        {{"type":"playerstart","pos":[0,40,0],"properties":{{"type":"playerstart","id":"s","primary":true}}}},
        {{"type":"BigWorld","pos":[0,0,0],"properties":{{"type":"BigWorld","name":"big","id":"big","activation_radius":1024.0,"deactivation_radius":1280.0}}}}{people}]}}"#
    );
    let ask = |disk: bool| {
        let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        let store = crate::streaming::page_store::StoreOptions { dir: std::env::temp_dir().join("fio-game-near-tests"), ..Default::default() };
        assert!(!disk || s.stream_from_disk(&w, &crate::streaming::paging::PagingOptions { store, map: None }));
        tests::run(&mut s, &mut w, 40);
        let away = w.away();
        assert_eq!(away, if disk { 8 } else { 0 });
        let who = names(&["f0", "f1", "f2", "f3", "f4", "f5", "odd", "box", "floor"]);
        let mut h = Host { s: &mut s, world: &mut w };
        let places: Vec<_> = who.iter().map(|i| h.position(i)).collect();
        let answers = (h.near(&who, &who, 900.0, 64, false), h.near(&who, &who, 900.0, 64, true));
        assert_eq!(w.away(), away, "nothing was brought back");
        s.stop(&mut w);
        (places, answers)
    };
    let (here, away) = (ask(false), ask(true));
    assert_eq!(here.0[6], Some([7040.0, 96.0, 300.0]));
    assert!(here.1 .0.found.len() > 50);
    assert_eq!(here, away);
}

/// The module that the test below runs: it finds the monsters, listens,
/// writes, asks after a line and runs a command, all through its sandbox.
const REAL: &str = r#"(module
    (import "fio" "find" (func $find (param i32 i32 i32 i32) (result i32)))
    (import "fio" "position" (func $position (param i32 i32) (result i32)))
    (import "fio" "set_property" (func $set (param i32 i32 i32 i32 i32) (result i32)))
    (import "fio" "input" (func $input (param i32 i32 i32 i32 i32) (result i32)))
    (import "fio" "listen" (func $listen (param i32 i32 i32) (result i32)))
    (import "fio" "ray" (func $ray (param i32 i32 i32) (result i32)))
    (import "fio" "command" (func $command (param i32 i32) (result i32)))
    (import "fio" "object" (func $object (param i32 i32) (result i32)))
    (memory (export "memory") 1)
    (data (i32.const 0) "monster")
    (data (i32.const 16) "health")
    (data (i32.const 32) "33")
    (data (i32.const 48) "r-relay")
    (data (i32.const 64) "Trigger")
    (data (i32.const 80) "OnTrigger")
    (data (i32.const 96) "quit")
    (data (i32.const 112) "fps")
    (data (i32.const 128) "1")
    (func $must (param i32) (if (i32.eqz (local.get 0)) (then (unreachable))))
    (func (export "fio_api") (result i32) (i32.const 1))
    (func (export "fio_alloc") (param i32) (result i32) (i32.const 4096))
    (func (export "fio_start")
        (call $must (i32.eq (call $find (i32.const 0) (i32.const 7) (i32.const 1024) (i32.const 8)) (i32.const 2)))
        (drop (call $listen (call $object (i32.const 48) (i32.const 7)) (i32.const 80) (i32.const 9)))
        ;; From the first monster to the second: the wall is between.
        (call $must (call $position (i32.load (i32.const 1024)) (i32.const 2048)))
        (call $must (call $position (i32.load (i32.const 1028)) (i32.const 2072)))
        (call $must (call $ray (i32.const 2048) (i32.load (i32.const 1024)) (i32.const 3072)))
        (drop (call $input (call $object (i32.const 48) (i32.const 7)) (i32.const 64) (i32.const 7) (i32.const 0) (i32.const 0)))
        (call $must (i32.eq (call $command (i32.const 112) (i32.const 3)) (i32.const 1)))
        (call $must (i32.ne (call $command (i32.const 96) (i32.const 4)) (i32.const 1))))
    (func (export "fio_event") (param i32 i32 i32 i32 i32 i32)
        (drop (call $set (i32.load (i32.const 1024)) (i32.const 16) (i32.const 6) (i32.const 32) (i32.const 2)))))"#;

#[test]
fn a_real_module_plays_through_its_sandbox() {
    let mut w = tests::world("");
    let mut s = PlaySession::start(&mut w).unwrap();
    s.game = Some(Box::new(fio_game::Sandbox::new(&wat::parse_str(REAL).unwrap()).unwrap()));
    tests::run(&mut s, &mut w, 3);
    assert_eq!(s.take_game_log(), [], "it has not stopped");
    assert!(s.game.as_ref().unwrap().running());
    let r = w.things.ids.iter().position(|i| &**i == "m-near").unwrap();
    assert_eq!(w.things.props[r].get("health"), Some(&fio_json::Value::Int(33)), "written when the output was heard");
    assert_eq!(s.gameplay.state.console_commands, ["fps"], "and never `quit`");
}

/// Hills all over the people of the measurement.
const TERRAIN: &str = r#"{"enabled":true,"solid":true,"seed":7,"biome":"rocky_mountains","chunk_size":256,
    "min_chunk_x":-20,"max_chunk_x":20,"min_chunk_z":-20,"max_chunk_z":20}"#;

fn hills() -> crate::terrain::Terrain {
    crate::terrain::Terrain::from_dict(fio_json::parse(TERRAIN).unwrap().as_object().unwrap()).unwrap()
}

/// What each costs Fio on one core: for `fio_game::limits::cost`. With
/// `--ignored --nocapture`, optimised.
#[test]
#[ignore = "a measurement"]
fn measure() {
    let per = |what: &str, n: u64, f: &mut dyn FnMut() -> u64| {
        f();
        let best = (0..5).map(|_| { let t = Instant::now(); std::hint::black_box(f()); t.elapsed() }).min().unwrap();
        println!("{what:<58} {:>9.1} ns each, {:>8.3} ms", best.as_nanos() as f64 / n.max(1) as f64, best.as_secs_f64() * 1e3);
    };
    for (what, count, wide, every) in [("800 in the open", 800, 4000.0, 4000.0), ("800 among walls", 800, 4000.0, 250.0), ("4096 among walls", 4096, 8000.0, 250.0)] {
        for hills in [false, true] {
            let (mut w, ids) = walled(count, wide, every);
            let mut s = PlaySession::start(&mut w).unwrap();
            s.grid.set_terrain(hills.then(|| Arc::new(self::hills()) as _));
            let mut ground = Ground::default();
            ground.follow(&s.grid);
            println!("-- {what}{}", if hills { ", terrain" } else { "" });
            let places = super::places(&s, &w, &ids);
            if !hills {
                per("a name", ids.len() as u64, &mut || super::places(&s, &w, &ids).len() as u64);
                let pairs = super::answer(&s.grid, &ground, &places, &places, 1e6, 1, false).measured;
                fio_par::with_threads(1, || per("a pair (all of them)", pairs, &mut || super::answer(&s.grid, &ground, &places, &places, 1e6, 1, false).measured));
            }
            for radius in [250.0, 1000.0, 4000.0] {
                let a = super::answer(&s.grid, &ground, &places, &places, radius, 10, true);
                let grid = &s.grid;
                for cores in [1, 4] {
                    let line = format!("a line, within {radius}, {} lines, {} found, {cores} cores", a.lines, a.found.len());
                    fio_par::with_threads(cores, || per(&line, a.lines, &mut || super::answer(grid, &ground, &places, &places, radius, 10, true).lines));
                }
            }
            for length in [500.0, 4000.0, 60_000.0, 900_000.0] {
                let mut h = Host { s: &mut s, world: &mut w };
                per(&format!("a ray of {length}"), 100, &mut || {
                    (0..100).map(|i| h.ray([i as f64 * 9.0, 400.0, -1900.0], [i as f64 * 9.0, 399.0, length - 1900.0], "").is_some() as u64).sum()
                });
            }
            for length in [500.0f32, 4000.0, 60_000.0, 900_000.0] {
                per(&format!("a sight of {length}"), 100, &mut || {
                    let mut look = ground.reader();
                    let eye = |i: u64, z| fio_math::Vec3::new(i as f32 * 9.0, 20_000.0, z);
                    (0..100).map(|i| super::clear(&s.grid, &mut look, eye(i, -1900.0), eye(i, length - 1900.0)) as u64).sum()
                });
            }
            let mut h = Host { s: &mut s, world: &mut w };
            per("value sees:", 100, &mut || (0..100).map(|i| h.value(&ids[i], &format!("sees:{}", ids[i + 1])).is_some() as u64).sum());
            per("value nearest:monster", 100, &mut || (0..100).map(|i| h.value(&ids[i], "nearest:monster").is_some() as u64).sum());
            per("value ground", 100, &mut || (0..100).map(|i| h.value(&ids[i], "ground").is_some() as u64).sum());
        }
    }
}
