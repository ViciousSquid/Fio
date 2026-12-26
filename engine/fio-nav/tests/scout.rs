//! A scout sent over small made maps, and over two of Fio's own.

use fio_format::ids::SeqUuids;
use fio_nav::scout::{starts_of, Left};
use fio_nav::suggest::Kind;
use fio_nav::*;
use fio_world::World;

fn brush(id: &str, lo: P3, hi: P3, more: &str) -> String {
    let (c, s) = ([0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0), [0, 1, 2].map(|k| hi[k] - lo[k]));
    format!(r#"{{"id":"{id}","name":"{id}","pos":{c:?},"size":{s:?}{more}}}"#)
}

fn thing(kind: &str, id: &str, pos: P3, more: &str) -> String {
    format!(r#"{{"type":"{kind}","pos":{pos:?},"properties":{{"id":"{id}","name":"{id}"{more}}}}}"#)
}

/// A walled yard from -800 to 800 with a floor, the player at `at`.
fn yard(at: P3, brushes: &[String], things: &[String]) -> World {
    let yard = [
        brush("floor", [-800.0, -16.0, -800.0], [800.0, 0.0, 800.0], ""),
        brush("n", [-816.0, 0.0, 800.0], [816.0, 512.0, 816.0], ""),
        brush("s", [-816.0, 0.0, -816.0], [816.0, 512.0, -800.0], ""),
        brush("e", [800.0, 0.0, -800.0], [816.0, 512.0, 800.0], ""),
        brush("w", [-816.0, 0.0, -800.0], [-800.0, 512.0, 800.0], ""),
    ];
    let start = thing("playerstart", "Start", at, r#","primary":true"#);
    let brushes = [&yard, brushes].concat().join(",");
    let things = [&[start], things].concat().join(",");
    World::from_level(&fio_json::parse(&format!(r#"{{"version":5,"brushes":[{brushes}],"things":[{things}]}}"#)).unwrap()).unwrap()
}

const START: P3 = [-500.0, 40.0, -500.0];

/// The navigation a scout of a mesh leaves, and what it said.
fn sent(w: &World, mesh: &str, mut nav: Navigation) -> (Navigation, Scene, Left) {
    let scene = Scene::of(w, None);
    let i = nav.meshes.iter().position(|m| m.name == mesh).unwrap();
    let starts = starts_of(w, &scene, nav.meshes[i].flies());
    let mut scout = Scout::new(&scene, &nav.meshes[i], starts);
    while scout.step().is_some() {}
    let left = scout.leave(&mut nav.meshes[i], &mut SeqUuids::default());
    drop(scout);
    (nav, scene, left)
}

fn people(w: &World) -> (Navigation, Scene, Left) {
    sent(w, "People", Navigation::default())
}

/// Every link goes, and there is a way between all these places, there and
/// back.
fn sound(nav: &Navigation, mesh: &str, scene: &Scene, places: &[Foot]) {
    let m = nav.meshes.iter().find(|m| m.name == mesh).unwrap();
    for l in &m.links {
        assert!(scene.link_works(m, l), "{l:?}: {:?}", m.feet(l));
    }
    for a in places {
        for b in places.iter().filter(|b| *b != a) {
            assert!(route(nav, &m.id, *a, *b, scene).is_some(), "{a:?} to {b:?} by {:?}", m.nodes.iter().map(|n| (n.pos, n.up)).collect::<Vec<_>>());
        }
    }
}

#[test]
fn an_empty_yard_takes_a_few_nodes() {
    let (nav, scene, left) = people(&yard(START, &[], &[]));
    assert!((1..=9).contains(&left.nodes), "{left:?}");
    sound(&nav, "People", &scene, &[[-700.0, 0.0, -700.0].into(), [700.0, 0.0, 700.0].into(), [-700.0, 0.0, 700.0].into()]);
}

/// Two rooms with a door between them, and a third by a gap no wider than it
/// must be.
fn rooms() -> Vec<String> {
    vec![
        brush("a1", [-8.0, 0.0, -800.0], [8.0, 512.0, 97.0], ""),
        brush("a2", [-8.0, 0.0, 187.0], [8.0, 512.0, 800.0], ""),
        brush("door", [-4.0, 0.0, 97.0], [4.0, 200.0, 187.0], r#","is_door":true"#),
        brush("over", [-8.0, 200.0, 97.0], [8.0, 512.0, 187.0], ""),
        brush("b1", [8.0, 0.0, 300.0], [500.0, 512.0, 364.0], ""),
        brush("b2", [570.0, 0.0, 300.0], [800.0, 512.0, 364.0], ""),
    ]
}

#[test]
fn rooms_are_joined_by_their_doors() {
    let (nav, scene, left) = people(&yard(START, &rooms(), &[]));
    sound(&nav, "People", &scene, &[START_FEET.into(), [400.0, 0.0, -500.0].into(), [300.0, 0.0, 600.0].into()]);
    let m = &nav.meshes[0];
    let doors: Vec<_> = m.links.iter().filter(|l| l.kind == LinkKind::Door).collect();
    assert!(!doors.is_empty() && doors.iter().all(|l| l.object == "door"), "{:?}", m.links);
    assert!(left.nodes <= 24 && left.links <= 40, "{left:?}");
    // There is nothing to mend in it.
    let said = suggest(&nav, &scene, &[], &[]);
    assert!(!said.iter().any(|s| matches!(s.kind, Kind::Broken | Kind::Stuck)), "{said:?}");
    // And it is the same each time.
    assert_eq!(people(&yard(START, &rooms(), &[])).0, nav);
}

const START_FEET: P3 = [-500.0, 0.0, -500.0];

#[test]
fn up_the_stairs_and_down_the_ledge() {
    let mut all: Vec<String> = (0..12).map(|i| {
        let z = -200.0 + 32.0 * f64::from(i);
        brush(&format!("step{i}"), [400.0, 0.0, z], [560.0, 16.0 * f64::from(i + 1), z + 32.0], "")
    }).collect();
    all.push(brush("deck", [100.0, 0.0, 184.0], [800.0, 192.0, 800.0], ""));
    let (nav, scene, _) = people(&yard(START, &all, &[]));
    sound(&nav, "People", &scene, &[START_FEET.into(), [600.0, 192.0, 600.0].into(), [700.0, 0.0, -300.0].into()]);
    let m = &nav.meshes[0];
    let down: Vec<_> = m.links.iter().filter(|l| l.kind == LinkKind::Drop).collect();
    assert!((1..=6).contains(&down.len()) && down.iter().all(|l| l.one_way), "{down:?}");
}

#[test]
fn by_lift_and_portal() {
    let brushes = [
        brush("ledge", [300.0, 0.0, 300.0], [800.0, 300.0, 800.0], ""),
        brush("lift", [140.0, -16.0, 400.0], [292.0, 4.0, 552.0], r#","is_mover":true,"direction":[0,1,0],"distance":296,"speed":100"#),
        // Nobody walks over this one.
        brush("far1", [-800.0, 0.0, 300.0], [-300.0, 512.0, 316.0], ""),
        brush("far2", [-316.0, 0.0, 316.0], [-300.0, 512.0, 800.0], ""),
    ];
    let portal = |id: &str, at: P3, angle: f64, to: &str| thing("portal", id, at, &format!(r#","rotation":[{angle},0,0],"width":128,"height":256,"portal_target":"{to}""#));
    let things = [portal("P1", [-700.0, 128.0, -790.0], 0.0, "P2"), portal("P2", [-550.0, 128.0, 790.0], 180.0, "P1")];
    let (nav, scene, _) = people(&yard(START, &brushes, &things));
    let m = &nav.meshes[0];
    let of = |kind| m.links.iter().filter(|l| l.kind == kind).map(|l| l.object.clone()).collect::<Vec<_>>();
    assert_eq!(of(LinkKind::Mover), ["lift"], "{:?}", m.links);
    assert_eq!(of(LinkKind::Portal).len(), 1);
    sound(&nav, "People", &scene, &[START_FEET.into(), [600.0, 300.0, 600.0].into(), [-600.0, 0.0, 600.0].into()]);
}

#[test]
fn over_a_change_of_gravity() {
    let hall = [
        brush("ceiling", [0.0, 512.0, -800.0], [800.0, 528.0, 800.0], ""),
        brush("volume", [0.0, 0.0, -800.0], [800.0, 512.0, 800.0], r#","is_gravity_volume":true,"gravity_direction":"up""#),
        brush("hangs", [390.0, 200.0, -800.0], [410.0, 512.0, 500.0], ""),
    ];
    let (nav, scene, _) = people(&yard(START, &hall, &[]));
    let on = |x: f64, z: f64| Foot { at: [x, 512.0, z], up: 1 };
    sound(&nav, "People", &scene, &[START_FEET.into(), on(200.0, -500.0), on(600.0, -500.0)]);
    let m = &nav.meshes[0];
    assert!(m.nodes.iter().all(|n| (n.up == 1) == (n.pos[0] > 0.0)), "{:?}", m.nodes);
}

#[test]
fn a_flyer_goes_over_the_wall() {
    let wall = brush("wall", [-8.0, 0.0, -800.0], [8.0, 200.0, 800.0], "");
    let w = yard(START, &[wall], &[]);
    let (nav, scene, left) = sent(&w, "Flyers", Navigation::default());
    sound(&nav, "Flyers", &scene, &[[-500.0, 60.0, -500.0].into(), [500.0, 60.0, 500.0].into()]);
    assert!(left.nodes < 40, "{left:?}");
    // People do not get to the other side.
    assert!(people(&w).0.meshes[0].nodes.iter().all(|n| n.pos[0] < 0.0));
}

/// What somebody made stays, and is gone by.
#[test]
fn it_fills_in_what_is_missing() {
    let w = yard(START, &rooms(), &[]);
    let (mut nav, mut ids) = (Navigation::default(), fio_format::ids::OsUuids);
    let m = &mut nav.meshes[0];
    let (a, b) = (m.add_node([-600.0, 0.0, -600.0], &mut ids), m.add_node([-200.0, 0.0, -600.0], &mut ids));
    m.add_link(&a, &b, &mut ids).unwrap();
    let was = m.clone();
    let (nav, scene, _) = sent(&w, "People", nav);
    let m = &nav.meshes[0];
    assert_eq!((&m.nodes[..2], &m.links[..1]), (&was.nodes[..], &was.links[..]));
    sound(&nav, "People", &scene, &[[-600.0, 0.0, -600.0].into(), [400.0, 0.0, -500.0].into()]);
    // Sent again there is next to nothing to do.
    let (again, _, left) = sent(&w, "People", nav.clone());
    assert!(left.nodes + left.links <= 4, "{left:?}");
    assert!(again.meshes[0].nodes.len() >= m.nodes.len());
}

#[test]
fn with_nowhere_to_stand_it_leaves_nothing() {
    let (nav, _, left) = people(&yard([5000.0, 0.0, 0.0], &[], &[]));
    assert!(left == Left::default() && nav.is_empty());
}

/// Fio's own maps: all it leaves holds, and it is quick.
#[test]
fn over_maps_of_fio() {
    for map in ["Portal_Test", "Elevator_Test", "gravity_test", "MonsterTest"] {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../maps/").to_string() + map + ".json";
        let w = World::from_level(&fio_json::parse(&std::fs::read_to_string(file).unwrap()).unwrap()).unwrap();
        for mesh in ["People", "Flyers"] {
            let began = std::time::Instant::now();
            let (nav, scene, left) = sent(&w, mesh, Navigation::default());
            println!("{map} {mesh}: {left:?} in {:?}", began.elapsed());
            assert!(left.nodes > 0, "{map} {mesh}");
            sound(&nav, mesh, &scene, &[]);
        }
    }
}
