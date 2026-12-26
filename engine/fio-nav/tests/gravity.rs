//! Navigation under gravity volumes: floors that are walls and ceilings to
//! others, the ways between them, and recording over them.

use fio_format::ids::SeqUuids;
use fio_nav::suggest::Kind;
use fio_nav::*;
use fio_world::World;
use std::sync::Arc;

const UP: u8 = 1;

fn brush(id: &str, lo: P3, hi: P3, more: &str) -> String {
    let (c, s) = ([0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0), [0, 1, 2].map(|k| hi[k] - lo[k]));
    format!(r#"{{"id":"{id}","name":"{id}","pos":{c:?},"size":{s:?}{more}}}"#)
}

fn volume(way: &str, lo: P3, hi: P3) -> String {
    brush("turns", lo, hi, &format!(r#","is_gravity_volume":true,"gravity_direction":"{way}""#))
}

/// A hall 800 long and 400 high, open at x = 0 onto a floor that goes on.
fn hall(more: &[String]) -> Scene {
    let all = [
        brush("floor", [-1024.0, -16.0, -256.0], [800.0, 0.0, 256.0], ""),
        brush("ceiling", [0.0, 400.0, -256.0], [800.0, 416.0, 256.0], ""),
        brush("end", [800.0, -16.0, -256.0], [816.0, 416.0, 256.0], ""),
    ];
    let brushes = [&all, more].concat().join(",");
    let level = fio_json::parse(&format!(r#"{{"version":5,"brushes":[{brushes}],"things":[]}}"#)).unwrap();
    Scene::of(&World::from_level(&level).unwrap(), None)
}

const LO: P3 = [0.0, 0.0, -256.0];
const HI: P3 = [800.0, 400.0, 256.0];

/// Over the doorway of a corridor 160 high.
fn lintel() -> String {
    brush("lintel", [-16.0, 160.0, -256.0], [0.0, 416.0, 256.0], "")
}

fn at(x: f64, y: f64, up: u8) -> Foot {
    Foot { at: [x, y, 0.0], up }
}

fn people() -> Mesh {
    Navigation::default().meshes.remove(0)
}

#[test]
fn a_ceiling_is_a_floor_to_those_it_holds() {
    let s = hall(&[volume("up", LO, HI)]);
    let m = people();
    let way = s.way(&m, at(100.0, 400.0, UP), at(700.0, 400.0, UP));
    assert!(way.clear && way.drop == 0.0, "{way:?}");
    // A pillar from the ceiling is in their way.
    let s = hall(&[volume("up", LO, HI), brush("pillar", [380.0, 300.0, -256.0], [420.0, 400.0, 256.0], "")]);
    let way = s.way(&m, at(100.0, 400.0, UP), at(700.0, 400.0, UP));
    assert!(!way.clear && way.stopped_by == "pillar", "{way:?}");
    assert!((way.stopped_at[0] - 348.0).abs() < 12.0 && way.stopped_at[1] == 400.0, "{way:?}");
}

#[test]
fn who_walks_into_other_gravity_falls_and_goes_on() {
    let s = hall(&[volume("up", LO, HI)]);
    let m = people();
    let (out, inside) = (at(-300.0, 0.0, 0), at(500.0, 400.0, UP));
    let way = s.way(&m, out, inside);
    assert!(way.clear && way.drop > 250.0, "{way:?}");
    // Off the edge of the ceiling's pull they fall back to the floor.
    assert!(s.fits(&m, inside, out));
    // Not through what is over a doorway.
    let shut = hall(&[volume("up", LO, HI), lintel()]);
    assert!(shut.fits(&m, out, inside));
    let back = shut.way(&m, inside, out);
    assert!(!back.clear && back.stopped_by == "lintel", "{back:?}");
    // And nobody stands where nothing pulls.
    let none = format!(r#"{},"gravity_strength":0.0}}"#, volume("up", LO, HI).trim_end_matches('}'));
    let mut m = m;
    m.add_node(inside, &mut SeqUuids::default());
    assert!(!hall(&[none]).holds(&m, &m.nodes[0]) && shut.holds(&m, &m.nodes[0]));
}

#[test]
fn a_wall_is_a_floor_too() {
    // (Down is east: they stand on the hall's far wall.)
    let s = hall(&[volume("east", [400.0, 0.0, -256.0], HI)]);
    let m = people();
    let up = fio_nav::turn::up_named("east").unwrap();
    let foot = |y: f64, z: f64| Foot { at: [800.0, y, z], up };
    assert!(s.fits(&m, foot(100.0, -200.0), foot(300.0, 200.0)));
    let way = s.way(&m, at(300.0, 0.0, 0), foot(200.0, 0.0));
    assert!(way.clear, "{way:?}");
    assert_eq!(s.foot([800.0, 200.0, 0.0], 96.0), foot(200.0, 0.0));
    assert_eq!(s.foot([-300.0, 0.0, 0.0], 96.0), at(-300.0, 0.0, 0));
}

/// Two nodes outside and in, linked as the map has it; a hall whose gravity
/// is turned in Play has its ceiling's links whole.
#[test]
fn links_over_a_change_of_gravity() {
    let make = |s: &Scene| {
        let (mut nav, mut ids) = (Navigation::default(), SeqUuids::default());
        let m = &mut nav.meshes[0];
        let all = [at(-300.0, 0.0, 0), at(300.0, 400.0, UP), at(700.0, 400.0, UP)];
        let n: Vec<String> = all.iter().map(|f| m.add_node(*f, &mut ids)).collect();
        for (a, b) in [(1, 0), (1, 2)] {
            let id = m.add_link(&n[a], &n[b], &mut ids).unwrap();
            let read = s.read_link(m, m.link(&id).unwrap());
            *m.link_mut(&id).unwrap() = read;
        }
        nav
    };
    let open = hall(&[volume("up", LO, HI)]);
    let nav = make(&open);
    let m = &nav.meshes[0];
    assert!(m.links.iter().all(|l| l.kind == LinkKind::Walk && !l.one_way && open.link_works(m, l)), "{:?}", m.links);
    let found = route(&nav, &m.id, at(-600.0, 0.0, 0), at(700.0, 400.0, UP), &open);
    assert!(found.is_some());
    // Out by the doorway there is no way back.
    let shut = hall(&[volume("up", LO, HI), lintel()]);
    let nav = make(&shut);
    let m = &nav.meshes[0];
    let l = &m.links[0];
    assert!(l.kind == LinkKind::Drop && l.one_way && l.b == m.nodes[1].id && shut.link_works(m, l), "{l:?}");
    // Before it is turned the ceiling's own link is no broken one; but no
    // route goes by it.
    let still = hall(&[volume("down", LO, HI), lintel()]);
    assert!(still.link_works(m, &m.links[1]));
    assert!(!still.holds(m, &m.nodes[1]) && still.holds(m, &m.nodes[0]));
    let broken = suggest(&nav, &still, &[], &[]);
    assert!(!broken.iter().any(|s| s.kind == Kind::Broken), "{broken:?}");
}

#[test]
fn a_walk_over_a_change_of_gravity_is_recorded() {
    let s = hall(&[volume("up", LO, HI)]);
    let mut ids = SeqUuids::default();
    let nav = Arc::new(Navigation::default());
    let mut r = Recorder::new(nav.clone(), &nav.meshes[0].id).unwrap();
    let mut walk = |r: &mut Recorder, from: Foot, to: P3| {
        let far = distance(from.at, to);
        for i in 0..=(far / 4.0) as usize {
            let t = i as f64 * 4.0 / far;
            let feet = std::array::from_fn(|k| from.at[k] + (to[k] - from.at[k]) * t);
            r.step(&Step { feet, up: from.up, on_ground: true, ..Default::default() }, Some(&s), &mut ids);
        }
        r.step(&Step { feet: to, up: from.up, on_ground: false, ..Default::default() }, Some(&s), &mut ids);
    };
    walk(&mut r, at(-300.0, 0.0, 0), [0.0, 0.0, 0.0]);
    walk(&mut r, at(60.0, 400.0, UP), [700.0, 400.0, 0.0]);
    let m = r.recorded().clone();
    assert_eq!(m.nodes.iter().map(|n| n.up).collect::<Vec<_>>()[..3], [0, 0, UP]);
    assert!(m.nodes.iter().filter(|n| n.up == UP).count() >= 3, "{:?}", m.nodes);
    let over = m.links.iter().find(|l| m.feet(l).is_some_and(|(a, b)| a.up != b.up)).unwrap();
    assert!(over.kind == LinkKind::Drop && over.one_way);
    // And back the same way: it goes both ways then.
    walk(&mut r, at(700.0, 400.0, UP), [60.0, 400.0, 0.0]);
    walk(&mut r, at(-10.0, 0.0, 0), [-300.0, 0.0, 0.0]);
    let m = r.recorded();
    let over: Vec<_> = m.links.iter().filter(|l| m.feet(l).is_some_and(|(a, b)| a.up != b.up)).collect();
    assert!(over.len() == 1 && !over[0].one_way, "{over:?}");
    // It turned about somebody who stood still: no way for anybody.
    let turned = hall(&[volume("down", LO, HI)]);
    let mut r = Recorder::new(nav.clone(), &nav.meshes[0].id).unwrap();
    for f in [at(300.0, 0.0, 0), at(300.0, 400.0, UP)] {
        for on_ground in [true, false] {
            r.step(&Step { feet: f.at, up: f.up, on_ground, ..Default::default() }, Some(&turned), &mut ids);
        }
    }
    r.step(&Step { feet: [300.0, 400.0, 0.0], up: UP, on_ground: true, ..Default::default() }, Some(&turned), &mut ids);
    assert_eq!((r.recorded().nodes.len(), r.recorded().links.len()), (2, 0));
}
