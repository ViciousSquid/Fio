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
    sent(w, "Walkers", Navigation::default())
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
    sound(&nav, "Walkers", &scene, &[[-700.0, 0.0, -700.0].into(), [700.0, 0.0, 700.0].into(), [-700.0, 0.0, 700.0].into()]);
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
    sound(&nav, "Walkers", &scene, &[START_FEET.into(), [400.0, 0.0, -500.0].into(), [300.0, 0.0, 600.0].into()]);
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

/// Three floors and a lift that goes nowhere by itself: each floor has a
/// button beside the lift, and the lift one for each floor on its wall. The
/// buttons set where it goes and trigger a relay; that closes the door and
/// has another relay, off until then, send the lift.
fn tower(calls: bool, sends: bool) -> World {
    tower_and(calls, sends, &[])
}

fn tower_and(calls: bool, sends: bool, more: &[String]) -> World {
    let floor = |i: usize| 256.0 * i as f64;
    let wire = |output: &str, target: &str, input: &str, with: &str| format!(r#"{{"output":"{output}","target":"{target}","input":"{input}","parameter":"{with}"}}"#);
    let screen = |face: &str, names: &[&str]| {
        let all: Vec<_> = names.iter().map(|n| format!(r#"{{"type":"button","name":"{n}","text":"{n}"}}"#)).collect();
        format!(r#","gui_faces":{{"{face}":{{"elements":[{}]}}}}"#, all.join(","))
    };
    let io = |wires: &[String]| format!(r#","io_connections":[{}]"#, wires.join(","));
    let mut brushes = vec![brush("Lift", [100.0, -16.0, -100.0], [300.0, 0.0, 100.0], r#","is_mover":true,"start_on":false,"distance":0,"brush_group":"Car","speed":100"#)];
    let mut things = vec![
        format!(r#"{{"type":"logic_relay","pos":[0,0,0],"properties":{{"id":"Go","name":"Go"}},"io_connections":[{},{},{}]}}"#, wire("OnTrigger", "Door", "Close", ""), wire("OnTrigger", "Ride", "Enable", ""), wire("OnTrigger", "Ride", "Trigger", "")),
        format!(r#"{{"type":"logic_relay","pos":[0,0,0],"properties":{{"id":"Ride","name":"Ride","disabled":true}},"io_connections":[{}]}}"#, wire("OnTrigger", "Lift", "MoveToPathNode", "")),
    ];
    let mut sent = Vec::new();
    for i in 0..3 {
        let (y, name) = (floor(i), format!("Floor{i}"));
        if i > 0 {
            brushes.push(brush(&format!("slab{i}"), [-800.0, y - 16.0, -300.0], [96.0, y, 300.0], ""));
        }
        things.push(thing("path_node", &name, [200.0, y - 8.0, 0.0], ""));
        if calls {
            let wires = io(&[wire("OnCall", "Lift", "SetPathTarget", &name), wire("OnCall", "Go", "Trigger", "")]);
            brushes.push(brush(&format!("Panel{i}"), [60.0, y + 40.0, 130.0], [80.0, y + 80.0, 134.0], &(screen("south", &["Call"]) + &wires)));
        }
        sent.extend([wire(&format!("OnF{i}"), "Lift", "SetPathTarget", &name), wire(&format!("OnF{i}"), "Go", "Trigger", "")]);
    }
    if sends {
        brushes.push(brush("Tablet", [296.0, 40.0, -20.0], [300.0, 80.0, 20.0], &(r#","brush_group":"Car""#.to_string() + &screen("west", &["F0", "F1", "F2"]) + &io(&sent))));
    }
    brushes.push(brush("Door", [96.0, 0.0, -100.0], [100.0, 120.0, 100.0], r#","is_door":true,"door_locked":true"#));
    brushes.extend_from_slice(more);
    yard([-300.0, 40.0, 0.0], &brushes, &things)
}

#[test]
fn up_a_lift_that_has_to_be_called() {
    let (nav, scene, _) = people(&tower(true, true));
    let lift = scene.solid("Lift").unwrap().service.clone().unwrap();
    assert_eq!((lift.stops.len(), lift.runs, lift.calls.len()), (3, false, 6));
    assert_eq!(lift.names, ["Floor0", "Floor1", "Floor2"]);
    let m = &nav.meshes[0];
    for (from, to) in [(0, 1), (1, 2), (2, 0)] {
        let words = lift.inside(m, from, to).unwrap().press.words();
        assert_eq!(words, format!("the button F{to} on Tablet"));
        assert_eq!(lift.bring(to).filter(|c| !c.press.rides).count(), 1);
    }
    let floors: Vec<Foot> = (0..3).map(|i| [-300.0, 256.0 * f64::from(i), 100.0].into()).collect();
    sound(&nav, "Walkers", &scene, &floors);
    assert!(m.links.iter().any(|l| l.kind == LinkKind::Mover && l.object == "Lift"));
    // Those who wait for it are not in its door, and get to its button.
    for l in m.links.iter().filter(|l| l.kind == LinkKind::Mover) {
        let (a, b) = m.feet(l).unwrap();
        for f in [a, b] {
            assert!(!scene.in_door(f.at, m.wide, m.tall), "{f:?}");
            let stop = lift.stops.iter().position(|s| (s[1] + 8.0 - f.at[1]).abs() < 20.0).unwrap();
            assert!(lift.bring(stop).any(|c| !c.press.rides && scene.stand(m, &c.press, f.at).is_some()), "{f:?}");
        }
    }
}

/// The lift in a shaft with its button round the corner: they wait for it at
/// its door, not behind the wall.
#[test]
fn a_lift_is_waited_for_at_its_door() {
    let wall = |n: &str, z0: f64, z1: f64| brush(n, [90.0, 0.0, z0], [320.0, 900.0, z1], "");
    let shaft = [wall("South", 102.0, 112.0), wall("North", -112.0, -102.0), brush("East", [302.0, 0.0, -100.0], [312.0, 900.0, 100.0], "")];
    let (nav, _, _) = people(&tower_and(true, true, &shaft));
    let m = &nav.meshes[0];
    let mut rides = m.links.iter().filter(|l| l.kind == LinkKind::Mover).peekable();
    assert!(rides.peek().is_some());
    for l in rides {
        let (a, b) = m.feet(l).unwrap();
        for f in [a, b] {
            assert!(f.at[0] < 96.0 && f.at[2].abs() < 100.0, "{f:?}");
        }
    }
}

#[test]
fn a_lift_that_nothing_sends_goes_nowhere() {
    let (nav, scene, _) = people(&tower(true, false));
    assert!(nav.meshes[0].links.iter().all(|l| l.kind != LinkKind::Mover));
    assert_eq!(scene.solid("Lift").unwrap().service.as_ref().unwrap().calls.len(), 3);
    let (nav, scene, _) = people(&tower(false, false));
    assert!(nav.meshes[0].nodes.iter().all(|n| n.pos[1] < 100.0));
    assert!(!scene.solid("Lift").unwrap().service.as_ref().unwrap().is_called());
}

/// A machine across the room's middle but for a gap at one end: the scout
/// goes by the gap, and no link goes through the machine.
#[test]
fn round_the_furniture() {
    let w = yard(START, &[], &[]);
    let mut scene = Scene::of(&w, None);
    let (lo, hi) = ([-800.0, 0.0, -40.0], [600.0, 120.0, 40.0]);
    scene.furnish(vec![Furniture { id: "m".into(), name: "Machine".into(), lo, hi }]);
    let mut nav = Navigation::default();
    let mut scout = Scout::new(&scene, &nav.meshes[0], starts_of(&w, &scene, false));
    while let Some(s) = scout.step() {
        assert!(s.foot.at[1] > 0.0 || s.foot.at[2].abs() > 40.0 || s.foot.at[0] > 600.0, "{s:?}");
    }
    scout.leave(&mut nav.meshes[0], &mut SeqUuids::default());
    drop(scout);
    sound(&nav, "Walkers", &scene, &[START_FEET.into(), [-500.0, 0.0, 500.0].into()]);
    let route = route(&nav, &nav.meshes[0].id, START_FEET, [-500.0, 0.0, 500.0], &scene).unwrap();
    assert!(route.length > 2_000.0, "{}", route.length);
    assert_eq!(scene.way(&nav.meshes[0], [0.0, 0.0, -300.0], [0.0, 0.0, 300.0]).stopped_by, "m");
}

/// A solid curve across the room's middle but for a gap at one end is in a
/// scout's way as a wall is; one that is not solid is not.
#[test]
fn round_a_solid_curve() {
    let wall = |solid: bool| {
        // a low vault from x -800 to 600, 80 wide and 200 high
        let row = |z: f64, y: f64| format!("[-700.0,{y:?},{z:?}],[0.0,{y:?},{z:?}],[700.0,{y:?},{z:?}]");
        let points = [row(40.0, -10.0), row(0.0, 400.0), row(-40.0, -10.0)].join(",");
        let patch = format!(r#","patch":{{"width":3,"height":3,"points":[{points}],"subdivisions":4,"solid":{solid}}}"#);
        yard(START, &[brush("curve", [-800.0, -10.0, -40.0], [600.0, 200.0, 40.0], &patch).replace(r#""pos":[-100.0,95.0,0.0]"#, r#""pos":[-100.0,0.0,0.0]"#)], &[])
    };
    let past = |solid| {
        let (nav, scene, _) = people(&wall(solid));
        sound(&nav, "Walkers", &scene, &[START_FEET.into(), [-500.0, 0.0, 500.0].into()]);
        route(&nav, &nav.meshes[0].id, START_FEET, [-500.0, 0.0, 500.0], &scene).unwrap().length
    };
    assert!(past(true) > 2_000.0, "{}", past(true));
    assert!(past(false) < 1_300.0, "{}", past(false));
}

/// What a scout of that mesh did not get to, and what is told of it.
fn not_reached(w: &World, mesh: &str) -> (Navigation, Vec<Missed>, Vec<Suggestion>) {
    let (scene, mut nav) = (Scene::of(w, None), Navigation::default());
    let i = nav.meshes.iter().position(|m| m.name == mesh).unwrap();
    let mut scout = Scout::new(&scene, &nav.meshes[i], starts_of(w, &scene, nav.meshes[i].flies()));
    let been: Vec<Foot> = std::iter::from_fn(|| scout.step()).map(|s| s.foot).collect();
    scout.leave(&mut nav.meshes[i], &mut SeqUuids::default());
    let all = missed::missed(&missed::things_of(w), &scene, &nav.meshes[i], &been);
    let told = missed::told(&nav, &nav.meshes[i].id, &all);
    (nav, all, told)
}

#[test]
fn it_tells_which_floors_it_did_not_reach() {
    // A lift with no buttons in it: both floors over the first.
    let (mut nav, all, told) = not_reached(&tower(true, false), "Walkers");
    let lift: Vec<_> = all.iter().filter(|m| m.object == "Lift").map(|m| (m.storey, m.words())).collect();
    assert!(lift.contains(&(2, "Floor 2: nothing in the lift Lift sends it there".into())), "{lift:?}");
    let two = told.iter().find(|s| s.title.starts_with("Floor 2:")).expect("it is told");
    assert_eq!((two.kind, two.tone, two.at[1]), (Kind::Missed, Tone::Trouble, 256.0));
    // It is told no more when somebody puts a node there, or wants not to know.
    let id = nav.meshes[0].id.clone();
    nav.ignored.push(two.key.clone());
    assert!(!missed::told(&nav, &id, &all).iter().any(|s| s.key == two.key));
    nav.ignored.clear();
    nav.meshes[0].add_node(two.at, &mut SeqUuids::default());
    assert!(!missed::told(&nav, &id, &all).iter().any(|s| s.key == two.key));
    // With its buttons they are reached.
    let (_, all, _) = not_reached(&tower(true, true), "Walkers");
    assert!(!all.iter().any(|m| m.matters), "{:?}", all.iter().map(Missed::words).collect::<Vec<_>>());
}

/// The outer side of a roof is no floor of the map; one inside it still is,
/// and with the roof gone nothing can be said to be outside.
#[test]
fn it_tells_of_no_floor_outside_the_map() {
    let roof = brush("roof", [-816.0, 512.0, -816.0], [816.0, 528.0, 816.0], "");
    let ledge = brush("ledge", [300.0, 200.0, 300.0], [700.0, 216.0, 700.0], "");
    let (_, all, _) = not_reached(&yard(START, &[roof, ledge.clone()], &[]), "Walkers");
    let heights = |all: &[Missed]| all.iter().map(|m| m.at[1]).collect::<Vec<_>>();
    assert_eq!(heights(&all), [216.0]);
    let (_, all, _) = not_reached(&yard(START, &[ledge], &[]), "Walkers");
    assert!(heights(&all).contains(&512.0) && heights(&all).contains(&216.0), "{all:?}");
}

#[test]
fn it_tells_of_a_ledge_with_something_on_it() {
    let ledge = [brush("ledge", [300.0, 0.0, 300.0], [800.0, 200.0, 800.0], "")];
    let (_, all, told) = not_reached(&yard(START, &ledge, &[]), "Walkers");
    // (The top of a thing in the open: perhaps nobody is to get there.)
    assert!(all.iter().all(|m| !m.matters), "{all:?}");
    assert!(told.iter().all(|s| s.tone == Tone::Note) && told.len() == 1, "{told:?}");
    let gem = thing("pickup", "Gem", [600.0, 220.0, 600.0], r#","collect_enabled":true"#);
    let (_, all, _) = not_reached(&yard(START, &ledge, &[gem]), "Walkers");
    assert_eq!(all[0].words(), "Floor 2, where 1 thing is: no way up found (it is 200 higher)");
    assert!(all[0].matters);
}

/// Bubbles of open air: few, as large as the hall, and a body goes anywhere
/// inside one.
#[test]
fn a_flyers_nodes_are_open_air() {
    let hall = [
        brush("roof", [-816.0, 1200.0, -816.0], [816.0, 1216.0, 816.0], ""),
        brush("wall", [-8.0, 0.0, -800.0], [8.0, 1200.0, 200.0], ""),
        brush("n2", [-816.0, 512.0, 800.0], [816.0, 1200.0, 816.0], ""),
        brush("s2", [-816.0, 512.0, -816.0], [816.0, 1200.0, -800.0], ""),
        brush("e2", [800.0, 512.0, -800.0], [816.0, 1200.0, 800.0], ""),
        brush("w2", [-816.0, 512.0, -800.0], [-800.0, 1200.0, 800.0], ""),
    ];
    let (nav, scene, left) = sent(&yard(START, &hall, &[]), "Flyers", Navigation::default());
    let m = nav.meshes.iter().find(|m| m.flies()).unwrap();
    sound(&nav, "Flyers", &scene, &[[-500.0, 60.0, -500.0].into(), [500.0, 1000.0, -500.0].into()]);
    assert!(left.nodes < 40, "{left:?}");
    assert!(m.nodes.iter().any(|n| n.air >= 200.0), "{:?}", m.nodes);
    assert!(m.nodes.iter().any(|n| n.pos[1] > 400.0), "it uses the height: {:?}", m.nodes);
    for n in &m.nodes {
        assert_eq!(n.air, scene.air(n.pos, m));
        for way in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.6, 0.0, -0.8], [0.0, -0.6, 0.8], [-0.577, 0.577, 0.577]] {
            let to = [0, 1, 2].map(|k| n.pos[k] + way[k] * (n.air - 1.0).max(0.0));
            assert!(scene.stands(to, m.wide, m.tall, 0.0) && scene.fits(m, n.pos, to), "{n:?} to {to:?}");
        }
    }
}

/// On the ceiling of a hall, by a platform that hangs from nothing.
#[test]
fn it_rides_where_gravity_is_turned() {
    let hall = [
        brush("ceiling", [0.0, 512.0, -800.0], [800.0, 528.0, 800.0], ""),
        brush("volume", [0.0, 0.0, -800.0], [800.0, 512.0, 800.0], r#","is_gravity_volume":true,"gravity_direction":"up""#),
        // (A ledge down from the ceiling, 300 high for who stands there.)
        brush("ledge", [300.0, 212.0, 300.0], [800.0, 512.0, 800.0], ""),
        brush("lift", [140.0, 508.0, 400.0], [292.0, 528.0, 552.0], r#","is_mover":true,"direction":[0,-1,0],"distance":296,"speed":100"#),
    ];
    let (nav, scene, _) = people(&yard(START, &hall, &[]));
    let m = &nav.meshes[0];
    let rides: Vec<_> = m.links.iter().filter(|l| l.kind == LinkKind::Mover).collect();
    assert!(!rides.is_empty(), "{:?}", m.nodes);
    for l in rides {
        let (a, b) = m.feet(l).unwrap();
        assert!(a.up == 1 && b.up == 1 && scene.link_works(m, l), "{a:?} {b:?}");
    }
    let on = |x: f64, y: f64, z: f64| Foot { at: [x, y, z], up: 1 };
    sound(&nav, "Walkers", &scene, &[on(200.0, 512.0, -500.0), on(600.0, 212.0, 600.0)]);
}

#[test]
fn up_the_stairs_and_down_the_ledge() {
    let mut all: Vec<String> = (0..12).map(|i| {
        let z = -200.0 + 32.0 * f64::from(i);
        brush(&format!("step{i}"), [400.0, 0.0, z], [560.0, 16.0 * f64::from(i + 1), z + 32.0], "")
    }).collect();
    all.push(brush("deck", [100.0, 0.0, 184.0], [800.0, 192.0, 800.0], ""));
    let (nav, scene, _) = people(&yard(START, &all, &[]));
    sound(&nav, "Walkers", &scene, &[START_FEET.into(), [600.0, 192.0, 600.0].into(), [700.0, 0.0, -300.0].into()]);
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
    sound(&nav, "Walkers", &scene, &[START_FEET.into(), [600.0, 300.0, 600.0].into(), [-600.0, 0.0, 600.0].into()]);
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
    sound(&nav, "Walkers", &scene, &[START_FEET.into(), on(200.0, -500.0), on(600.0, -500.0)]);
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
    sound(&nav, "Walkers", &scene, &[START_FEET.into(), [600.0, 0.0, 600.0].into()]);
    // As it is once it has turned.
    let turned = scene.once_turned(&[(volume.id.clone(), 1)]);
    let on = |z: f64| Foot { at: [600.0, 512.0, z], up: 1 };
    sound(&nav, "Walkers", &turned, &[on(-600.0), on(600.0)]);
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
    through("Walkers", 72.0, &[109.0, -335.0]);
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
    let (nav, scene, _) = sent(&w, "Walkers", nav);
    let m = &nav.meshes[0];
    assert_eq!((&m.nodes[..2], &m.links[..1]), (&was.nodes[..], &was.links[..]));
    sound(&nav, "Walkers", &scene, &[[-600.0, 0.0, -600.0].into(), [400.0, 0.0, -500.0].into()]);
    // Sent again there is next to nothing to do.
    let (again, _, left) = sent(&w, "Walkers", nav.clone());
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
        for mesh in ["Walkers", "Flyers"] {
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
