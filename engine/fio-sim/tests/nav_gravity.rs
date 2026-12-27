//! Monsters going by the map's navigation where a gravity volume makes a
//! floor of a ceiling, and a walk over one recorded (Rust only).

use fio_format::ids::SeqUuids;
use fio_nav::turn::{self, Foot};
use fio_nav::{LinkKind, Navigation, P3};
use fio_sim::input::{Keys, TickInput};
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};
use std::sync::Arc;

const UP: u8 = 1;

fn brush(id: &str, lo: P3, hi: P3, more: &str) -> String {
    let (c, s) = ([0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0), [0, 1, 2].map(|k| hi[k] - lo[k]));
    format!(r#"{{"id":"{id}","name":"{id}","pos":{c:?},"size":{s:?}{more}}}"#)
}

fn thing(kind: &str, id: &str, pos: P3, more: &str) -> String {
    format!(r#"{{"type":"{kind}","pos":{pos:?},"properties":{{"id":"{id}","name":"{id}"{more}}}}}"#)
}

/// A person of the usual size, its middle at `at`.
fn person(id: &str, at: P3, more: &str) -> String {
    thing("monster", id, at, &format!(r#","monster_type":"human","sprite_width":128,"sprite_height":192,"health":100,"damage":0,"wake_on_sight":false{more}"#))
}

/// A hall from x = 0 to 1600, 512 high, whose gravity goes `way`. From its
/// ceiling a wall hangs across x = 800, but for a gap at z = 400.
fn hall(way: &str, player: P3, people: &[String]) -> World {
    let volume = format!(r#","is_gravity_volume":true,"gravity_direction":"{way}""#);
    let brushes = [
        brush("floor", [-1024.0, -16.0, -512.0], [1600.0, 0.0, 512.0], ""),
        brush("ceiling", [0.0, 512.0, -512.0], [1600.0, 528.0, 512.0], ""),
        brush("w1", [792.0, 0.0, -512.0], [808.0, 512.0, 340.0], ""),
        brush("w2", [792.0, 0.0, 460.0], [808.0, 512.0, 512.0], ""),
        // (Its sides, or one who falls off the ceiling's edge gets round.)
        brush("s1", [0.0, 0.0, -528.0], [1600.0, 512.0, -512.0], ""),
        brush("s2", [0.0, 0.0, 512.0], [1600.0, 512.0, 528.0], ""),
        brush("volume", [0.0, 0.0, -512.0], [1600.0, 512.0, 512.0], &volume),
    ];
    let start = thing("playerstart", "Start", player, r#","primary":true,"angle":0"#);
    let things = [&[start], people].concat().join(",");
    World::from_level(&fio_json::parse(&format!(r#"{{"version":5,"brushes":[{}],"things":[{things}]}}"#, brushes.join(","))).unwrap()).unwrap()
}

fn on_the_ceiling(x: f64, z: f64) -> Foot {
    Foot { at: [x, 512.0, z], up: UP }
}

/// From outside, over the ceiling, by the gap.
fn over_the_ceiling() -> Navigation {
    let (mut nav, mut ids) = (Navigation::default(), SeqUuids::default());
    let m = &mut nav.meshes[0];
    let all = [Foot::from([-300.0, 0.0, 0.0]), on_the_ceiling(300.0, 0.0), on_the_ceiling(650.0, 400.0), on_the_ceiling(950.0, 400.0), on_the_ceiling(1300.0, 0.0)];
    let nodes: Vec<String> = all.iter().map(|f| m.add_node(*f, &mut ids)).collect();
    for n in nodes.windows(2) {
        m.add_link(&n[0], &n[1], &mut ids).unwrap();
    }
    nav
}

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

fn middle(w: &World, id: &str) -> P3 {
    w.things.pos[w.things.row(at(w, id)).unwrap()].to_array()
}

fn near(a: P3, b: P3, by: f64) -> bool {
    (a[0] - b[0]).hypot(a[2] - b[2]) <= by && (a[1] - b[1]).abs() <= 24.0
}

const OUT: P3 = [-900.0, 40.0, 400.0];
const FAR_END: P3 = [1400.0, 416.0, -100.0];

fn to(p: P3) -> String {
    format!(r#","non_hostile":true,"walk_to":"{} {} {}""#, p[0], p[1], p[2])
}

#[test]
fn it_walks_in_falls_up_and_goes_over_the_ceiling() {
    let go = |nav: Option<&Navigation>| {
        let mut w = hall("up", OUT, &[person("m", [-500.0, 96.0, 0.0], &to(FAR_END))]);
        let mut s = play(&mut w, nav);
        run(&mut s, &mut w, 40.0);
        (middle(&w, "m"), s.take_nav().stuck)
    };
    let nav = over_the_ceiling();
    let (there, stuck) = go(Some(&nav));
    assert!(near(there, FAR_END, 48.0), "{there:?}");
    assert!(stuck.is_empty(), "{stuck:?}");
    // The wall is in the way of one without it.
    assert!(go(None).0[0] < 800.0);
}

#[test]
fn it_comes_down_again() {
    let home = [-500.0, 96.0, 0.0];
    let mut w = hall("up", OUT, &[person("m", FAR_END, &to(home))]);
    let mut s = play(&mut w, Some(&over_the_ceiling()));
    run(&mut s, &mut w, 40.0);
    assert!(near(middle(&w, "m"), home, 48.0), "{:?}", middle(&w, "m"));
}

/// It is after a player who stands on the ceiling, behind the wall.
#[test]
fn a_chase_goes_over_a_change_of_gravity() {
    let go = |nav: Option<&Navigation>| {
        let mut w = hall("up", [900.0, 460.0, 0.0], &[person("m", [-20.0, 96.0, 50.0], r#","awake":true"#)]);
        let mut s = play(&mut w, nav);
        run(&mut s, &mut w, 30.0);
        middle(&w, "m")
    };
    let there = go(Some(&over_the_ceiling()));
    assert!(there[0] > 800.0 && there[1] > 400.0, "{there:?}");
    assert!(go(None)[0] < 800.0);
}

/// While the volume pulls down as the world does nobody goes by the ceiling;
/// turned over while one is on its way, it goes on by that.
#[test]
fn it_goes_on_when_gravity_turns() {
    let nav = over_the_ceiling();
    let mut w = hall("down", OUT, &[person("m", [-500.0, 96.0, 0.0], &to(FAR_END))]);
    let mut s = play(&mut w, Some(&nav));
    run(&mut s, &mut w, 15.0);
    let before = middle(&w, "m");
    assert!((before[1] - 96.0).abs() < 2.0 && before[0] < 800.0, "{before:?}");
    s.fire_input(&mut w, "volume", "SetGravity", "up");
    run(&mut s, &mut w, 40.0);
    assert!(near(middle(&w, "m"), FAR_END, 48.0), "{:?}", middle(&w, "m"));
}

#[test]
fn a_load_goes_on_and_threads_make_no_difference() {
    let nav = over_the_ceiling();
    let people: Vec<String> = (0..12)
        .map(|i| {
            let strays = if i % 2 == 0 { "" } else { r#","strays":60"# };
            person(&format!("m{i}"), [-900.0 + 70.0 * f64::from(i % 6), 96.0, 50.0 * f64::from(i) - 200.0], &format!("{}{strays}", to(FAR_END)))
        })
        .collect();
    let begin = || {
        let mut w = hall("up", OUT, &people);
        (play(&mut w, Some(&nav)), w)
    };
    let tick = |s: &mut PlaySession, w: &mut World| {
        run(s, w, 1.01 / 60.0);
        w.things.pos.iter().map(|p| p.to_array().map(f64::to_bits)).collect::<Vec<_>>()
    };
    let all = |threads, saves: &[usize]| {
        fio_par::with_threads(threads, || {
            let (mut s, mut w) = begin();
            let (mut loaded, mut was) = (Vec::new(), Vec::new());
            for t in 0..1400 {
                if saves.contains(&t) {
                    let saved = s.capture_save(&w, "maps/x.json", "now");
                    let (mut s, mut w) = begin();
                    s.restore_save(&mut w, fio_format::savegame::plan(saved, None, "maps/x.json", true).unwrap());
                    loaded.push((t, s, w));
                }
                was = tick(&mut s, &mut w);
                for (from, s, w) in &mut loaded {
                    let now = tick(s, w);
                    assert!(now == was, "saved at {from}, another way at {t}");
                }
            }
            assert!((0..12).filter(|i| middle(&w, &format!("m{i}"))[1] > 300.0).count() > 6);
            was
        })
    };
    assert_eq!(all(1, &[1, 300, 700, 1000]), all(4, &[]));
}

/// The whole of it: somebody walks in, falls up and goes on; it is a mesh
/// that a monster goes by.
#[test]
fn a_walk_over_the_ceiling_is_recorded() {
    let mut w = hall("up", [-400.0, 40.0, 0.0], &[]);
    let mut s = play(&mut w, None);
    s.nav_record(None).unwrap();
    for [x, z] in [[300.0, 0.0], [650.0, 400.0], [950.0, 400.0], [1300.0, 0.0]] {
        for tick in 0.. {
            assert!(tick < 1800, "on the way to {x}, {z}: {:?}", s.players.body.pos);
            let p = s.players.body.pos.to_array().map(f64::from);
            if (x - p[0]).hypot(z - p[2]) < 24.0 {
                break;
            }
            // (Its angle is that of its own frame.)
            let up = s.players.body.gravity_frame.as_ref().map_or(0, |f| turn::up_of(f.down));
            let way = match &s.players.body.gravity_frame {
                Some(f) => f.vec_to_local(fio_math::Vec3::new((x - p[0]) as f32, 0.0, (z - p[2]) as f32)),
                None => fio_math::Vec3::new((x - p[0]) as f32, 0.0, (z - p[2]) as f32),
            };
            assert!(up <= 1);
            s.players.body.angle = f64::from(way.x).atan2(f64::from(way.z));
            s.step(&mut w, &TickInput { keys: Keys::W, ..Default::default() });
        }
    }
    let nav = s.take_nav().recorded.expect("a way was walked");
    let m = &nav.meshes[0];
    assert!(m.nodes.iter().any(|n| n.up == 0) && m.nodes.iter().filter(|n| n.up == UP).count() > 2, "{:?}", m.nodes);
    assert!(m.nodes.iter().all(|n| n.up == 0 || (n.pos[1] - 512.0).abs() < 2.0), "{:?}", m.nodes);
    assert_eq!(m.links.iter().filter(|l| l.kind == LinkKind::Drop).count(), 1, "{:?}", m.links);
    let mut w = hall("up", OUT, &[person("m", [-500.0, 96.0, 0.0], &to(FAR_END))]);
    let mut s = play(&mut w, Some(&nav));
    run(&mut s, &mut w, 40.0);
    assert!(near(middle(&w, "m"), FAR_END, 48.0), "{:?}", middle(&w, "m"));
}
