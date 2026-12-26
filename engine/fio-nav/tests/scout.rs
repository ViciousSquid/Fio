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
    sent(w, "Humans", Navigation::default())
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
    sound(&nav, "Humans", &scene, &[[-700.0, 0.0, -700.0].into(), [700.0, 0.0, 700.0].into(), [-700.0, 0.0, 700.0].into()]);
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
    sound(&nav, "Humans", &scene, &[START_FEET.into(), [400.0, 0.0, -500.0].into(), [300.0, 0.0, 600.0].into()]);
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
    sound(&nav, "Humans", &scene, &[START_FEET.into(), [600.0, 192.0, 600.0].into(), [700.0, 0.0, -300.0].into()]);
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
    sound(&nav, "Humans", &scene, &[START_FEET.into(), [600.0, 300.0, 600.0].into(), [-600.0, 0.0, 600.0].into()]);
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
    sound(&nav, "Humans", &scene, &[START_FEET.into(), on(200.0, -500.0), on(600.0, -500.0)]);
    let m = &nav.meshes[0];
    assert!(m.nodes.iter().all(|n| (n.up == 1) == (n.pos[0] > 0.0)), "{:?}", m.nodes);
}

/// A hall whose gravity a wire turns over: nodes for its floor and for its
/// ceiling, which are each used while gravity has it so.
#[test]
fn both_ways_up_where_gravity_turns() {
    let wire = r#"{"output":"OnUse","target":"volume","target_id":"0a1b2c3d-0000-4000-8000-00000000000a","input":"FlipGravity"}"#;
    let hall = [
        brush("ceiling", [0.0, 512.0, -800.0], [800.0, 528.0, 800.0], &format!(r#","io_connections":[{wire}]"#)),
        brush("volume", [0.0, 0.0, -800.0], [800.0, 512.0, 800.0], r#","is_gravity_volume":true,"gravity_direction":"down""#)
            .replacen(r#""id":"volume""#, r#""id":"0a1b2c3d-0000-4000-8000-00000000000a""#, 1),
    ];
    let w = yard(START, &hall, &[]);
    let (mut nav, scene, _) = people(&w);
    let volume = &scene.turnings()[0];
    assert_eq!((&*volume.name, &volume.ups[..]), ("volume", &[0u8, 1][..]));
    scene.note_volumes(&Navigation::default(), &mut nav);
    let m = nav.meshes[0].clone();
    let (over, under): (Vec<&Node>, Vec<&Node>) = m.nodes.iter().filter(|n| n.pos[0] >= 0.0).partition(|n| n.up == 1);
    assert!(!over.is_empty() && !under.is_empty());
    for n in over.iter().chain(&under) {
        assert_eq!(n.volume, volume.id);
        assert_eq!((scene.holds(&m, n), scene.waits(&m, n)), (n.up == 0, n.up == 1));
    }
    assert!(m.nodes.iter().filter(|n| n.pos[0] < 0.0).all(|n| n.volume.is_empty() && n.up == 0));
    sound(&nav, "Humans", &scene, &[START_FEET.into(), [600.0, 0.0, 600.0].into()]);
    // As it is once it has turned.
    let turned = scene.once_turned(&[(volume.id.clone(), 1)]);
    let on = |z: f64| Foot { at: [600.0, 512.0, z], up: 1 };
    sound(&nav, "Humans", &turned, &[on(-600.0), on(600.0)]);
    assert!(route(&nav, &m.id, START_FEET, on(600.0), &turned).is_some(), "into it, and up");
    // It is all as it should be; without half of the nodes it is said.
    let said = |nav: &Navigation, scene: &Scene| suggest(nav, scene, &[], &[]);
    assert!(!said(&nav, &scene).iter().any(|s| matches!(s.kind, Kind::Broken | Kind::Apart | Kind::Turned | Kind::Unturned)), "{:?}", said(&nav, &scene));
    let mut half = nav.clone();
    for n in &over {
        half.meshes[0].remove_node(&n.id);
    }
    let of = |all: Vec<Suggestion>, kind| all.into_iter().filter(|s| s.kind == kind).collect::<Vec<_>>();
    assert_eq!(of(said(&half, &scene), Kind::Unturned).len(), 1);
    // The volume edited to pull up for good: its nodes are to be turned over.
    let hall = [hall[0].replace("FlipGravity", "SetStrength"), hall[1].replace(r#""down""#, r#""up""#)];
    let scene = Scene::of(&yard(START, &hall, &[]), None);
    let told = of(said(&half, &scene), Kind::Turned);
    assert_eq!((told.len(), told[0].button), (1, "Turn over"));
    assert!(apply(&mut half, &told[0], &mut SeqUuids::default()));
    let m = &half.meshes[0];
    assert!(m.nodes.iter().filter(|n| n.pos[0] >= 0.0).all(|n| n.up == 1 && n.pos[1] == 512.0 && scene.holds(m, n)), "{:?}", m.nodes);
}

/// A wall in its way: it goes sideways along it, and finds the gap that is
/// hardly wider than itself, wherever that is.
#[test]
fn it_goes_sideways_along_a_wall_to_a_slim_gap() {
    through("Humans", 72.0, &[109.0, -335.0]);
}

#[test]
fn a_flyer_goes_sideways_to_one_too() {
    through("Flyers", 88.0, &[96.0, -219.0]);
}

fn through(mesh: &str, wide: f64, places: &[f64]) {
    for z in places {
        let (lo, hi) = (z - wide * 0.5, z + wide * 0.5);
        let wall = [
            brush("one", [0.0, 0.0, -800.0], [32.0, 600.0, lo], ""),
            brush("two", [0.0, 0.0, hi], [32.0, 600.0, 800.0], ""),
        ];
        let (nav, _, _) = sent(&yard([-600.0, 40.0, 0.0], &wall, &[]), mesh, Navigation::default());
        let m = nav.meshes.iter().find(|m| m.name == mesh).unwrap();
        assert!(m.nodes.iter().any(|n| n.pos[0] > 32.0), "{mesh} at {z}: {:?}", m.nodes);
    }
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
    let (nav, scene, _) = sent(&w, "Humans", nav);
    let m = &nav.meshes[0];
    assert_eq!((&m.nodes[..2], &m.links[..1]), (&was.nodes[..], &was.links[..]));
    sound(&nav, "Humans", &scene, &[[-600.0, 0.0, -600.0].into(), [400.0, 0.0, -500.0].into()]);
    // Sent again there is next to nothing to do.
    let (again, _, left) = sent(&w, "Humans", nav.clone());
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
    over(&["Portal_Test", "Elevator_Test"]);
}

#[test]
fn over_more_maps_of_fio() {
    over(&["gravity_test"]);
}

#[test]
fn over_a_map_of_many_monsters() {
    over(&["MonsterTest"]);
}

fn over(maps: &[&str]) {
    for map in maps {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../maps/").to_string() + map + ".json";
        let w = World::from_level(&fio_json::parse(&std::fs::read_to_string(file).unwrap()).unwrap()).unwrap();
        for mesh in ["Humans", "Flyers"] {
            let began = std::time::Instant::now();
            let (nav, scene, left) = sent(&w, mesh, Navigation::default());
            println!("{map} {mesh}: {left:?} in {:?}", began.elapsed());
            assert!(left.nodes > 0, "{map} {mesh}");
            sound(&nav, mesh, &scene, &[]);
        }
    }
}

/// Nothing is to be mended in what a scout leaves, whatever the map.
#[test]
fn a_hall_behind_a_wall_that_turns() {
    const HALL: &str = "0a1b2c3d-0000-4000-8000-00000000000a";
    let wire = format!(r#"{{"output":"OnUse","target_id":"{HALL}","input":"FlipGravity"}}"#);
    let all = [
        brush("roof", [200.0, 512.0, -500.0], [800.0, 544.0, 500.0], &format!(r#","io_connections":[{wire}]"#)),
        brush("wall1", [184.0, 0.0, -800.0], [200.0, 300.0, -60.0], ""),
        brush("wall2", [184.0, 0.0, 60.0], [200.0, 300.0, 800.0], ""),
        brush("pillar", [560.0, 0.0, -80.0], [640.0, 512.0, 80.0], ""),
        brush("crate", [-300.0, 0.0, 100.0], [-200.0, 96.0, 260.0], ""),
        brush(HALL, [200.0, 0.0, -500.0], [800.0, 512.0, 500.0], r#","is_gravity_volume":true,"gravity_direction":"down""#),
    ];
    let (mut nav, scene, left) = people(&yard([-600.0, 40.0, 0.0], &all, &[]));
    scene.note_volumes(&Navigation::default(), &mut nav);
    let said = suggest(&nav, &scene, &[], &[]);
    let nodes = &nav.meshes[0].nodes;
    println!("{left:?} {:?}", nodes.iter().map(|n| (n.pos, n.up)).collect::<Vec<_>>());
    for l in &nav.meshes[0].links {
        println!("{:?} one way {} {:?}", l.kind, l.one_way, nav.meshes[0].feet(l).map(|f| (f.0.at, f.0.up, f.1.at, f.1.up)));
    }
    assert!(said.is_empty(), "{:?}", said.iter().map(|s| (&s.title, s.at, s.line)).collect::<Vec<_>>());
}
