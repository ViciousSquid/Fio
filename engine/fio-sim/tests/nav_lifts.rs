//! Monsters that call a lift, ride it and get off, in a map as it is shipped
//! and by a mesh a scout made of it (Rust only).

use fio_format::ids::SeqUuids;
use fio_json::Value;
use fio_nav::{Kinds, LinkKind, Navigation, Scene, Scout, P3};
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::World;
use std::sync::{Arc, OnceLock};

/// Three floors, and a lift with a button for each of them: that says where
/// it goes and has its doors close, and those send it off.
fn elevator() -> &'static (String, Navigation) {
    static MADE: OnceLock<(String, Navigation)> = OnceLock::new();
    MADE.get_or_init(|| {
        let root = fio_sim::assets::default_project_root();
        let text = std::fs::read_to_string(root.join("maps/Elevator_Test.json")).unwrap();
        let world = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
        let mut scene = Scene::of(&world, None);
        scene.furnish(fio_sim::model_collision::furniture(&world, &mut fio_sim::assets::Assets::new(&root)));
        let mut nav = Navigation::of(Kinds::default());
        let mut scout = Scout::new(&scene, &nav.meshes[0], fio_nav::scout::starts_of(&world, &scene, false));
        while scout.step().is_some() {}
        scout.leave(&mut nav.meshes[0], &mut SeqUuids::default());
        (text, nav)
    })
}

/// The map with people in it: a UUID, where its feet are, where it goes, and
/// more of its properties.
fn world(people: &[(&str, P3, P3, &str)]) -> World {
    let mut level = fio_json::parse(&elevator().0).unwrap();
    let things = level.as_object_mut().unwrap().get_mut("things").and_then(Value::as_array_mut).unwrap();
    for (id, at, to, more) in people {
        things.push(fio_json::parse(&format!(
            r#"{{"type":"monster","pos":[{},{},{}],"properties":{{"id":"{id}","name":"{id}","monster_type":"human","sprite_width":128,"sprite_height":192,"health":100,"damage":0,"wake_on_sight":false,"non_hostile":true,"walk_to":"{} {} {}"{more}}}}}"#,
            at[0], at[1] + 96.0, at[2], to[0], to[1], to[2]
        )).unwrap());
    }
    World::from_level(&level).unwrap()
}

fn play(w: &mut World) -> PlaySession {
    let mut s = PlaySession::start(w).unwrap();
    s.players.vitals.god_mode = true;
    s.set_navigation(w, Some(Arc::new(elevator().1.clone())));
    s
}

fn run(s: &mut PlaySession, w: &mut World, seconds: f64) {
    for _ in 0..(seconds * 60.0) as usize {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w);
    }
}

fn feet(w: &World, id: &str) -> P3 {
    let row = (0..w.things.len()).find(|&r| &*w.things.ids[r] == id).expect(id);
    let p = w.things.pos[row].to_array();
    [p[0], p[1] - 96.0, p[2]]
}

/// Its feet after each second, until it is there.
fn walk(s: &mut PlaySession, w: &mut World, id: &str, to: P3, most: usize) -> Vec<P3> {
    let mut all = Vec::new();
    for _ in 0..most {
        run(s, w, 1.0);
        let p = feet(w, id);
        all.push(p.map(f64::round));
        if (p[0] - to[0]).hypot(p[2] - to[2]) < 40.0 && (p[1] - to[1]).abs() < 24.0 {
            return all;
        }
    }
    panic!("{id} is not at {to:?}: {all:?}; {:?}", s.take_nav().stuck);
}

const CALLS: &str = r#","calls_lifts":true"#;

/// A place on each floor, out of the lift's way.
fn floor(i: usize) -> P3 {
    let nodes = &elevator().1.meshes[0].nodes;
    let y = 256.0 * i as f64;
    let far = |p: P3| (p[0] * p[0] + (p[2] - 400.0) * (p[2] - 400.0)).sqrt();
    let on = nodes.iter().filter(|n| (n.pos[1] - y).abs() < 40.0);
    let p = on.max_by(|a, b| far(a.pos).total_cmp(&far(b.pos))).unwrap_or_else(|| panic!("no node on floor {i}: {nodes:?}")).pos;
    p.map(f64::round)
}

#[test]
fn a_scout_finds_every_floor() {
    let m = &elevator().1.meshes[0];
    for i in 0..3 {
        let y = 256.0 * i as f64;
        assert!(m.nodes.iter().any(|n| (n.pos[1] - y).abs() < 40.0), "floor {i}: {:?}", m.nodes);
    }
    assert!(m.links.iter().filter(|l| l.kind == LinkKind::Mover).count() >= 2);
}

#[test]
fn it_calls_the_lift_and_chooses_its_floor() {
    for (from, to) in [(0, 2), (2, 1), (1, 0)] {
        let (a, b) = (floor(from), floor(to));
        let mut w = world(&[("caller", a, b, CALLS)]);
        let mut s = play(&mut w);
        walk(&mut s, &mut w, "caller", b, 90);
        let stuck = s.take_nav().stuck;
        assert!(stuck.is_empty(), "{from} to {to}: {stuck:?}");
    }
}

#[test]
fn one_that_calls_no_lifts_stays_on_its_floor() {
    let mut w = world(&[("other", floor(0), floor(2), "")]);
    let mut s = play(&mut w);
    run(&mut s, &mut w, 40.0);
    assert!(feet(&w, "other")[1] < 40.0);
}

/// Two on different floors: whoever is in it is not called away.
#[test]
fn two_share_it() {
    let (a, b, c) = (floor(0), floor(1), floor(2));
    let mut w = world(&[("up", a, c, CALLS), ("down", c, a, CALLS), ("half", b, a, CALLS)]);
    let mut s = play(&mut w);
    walk(&mut s, &mut w, "up", c, 150);
    walk(&mut s, &mut w, "down", a, 150);
    walk(&mut s, &mut w, "half", a, 150);
}

/// Saved at any moment of it, it goes on to the tick as it would have.
#[test]
fn a_save_goes_on_with_it() {
    let (a, b) = (floor(0), floor(2));
    let mut w = world(&[("caller", a, b, CALLS)]);
    let mut s = play(&mut w);
    for _ in 0..12 {
        run(&mut s, &mut w, 2.5);
        let saved = s.capture_save(&w, "maps/x.json", "now");
        let mut v = world(&[("caller", a, b, CALLS)]);
        let mut t = play(&mut v);
        t.restore_save(&mut v, fio_format::savegame::plan(saved, None, "maps/x.json", true).unwrap());
        assert_eq!(feet(&v, "caller"), feet(&w, "caller"));
        let (mut sw, mut ww) = (s, w);
        for tick in 0..150 {
            for (s, w) in [(&mut sw, &mut ww), (&mut t, &mut v)] {
                s.step(w, &TickInput::default());
                s.step_monster_ai(w);
            }
            assert_eq!(feet(&v, "caller"), feet(&ww, "caller"), "tick {tick}");
        }
        // (On with the one that was loaded.)
        (s, w) = (t, v);
    }
    walk(&mut s, &mut w, "caller", b, 60);
}
