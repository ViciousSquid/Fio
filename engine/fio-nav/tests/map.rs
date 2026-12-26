//! What a map says about its navigation: ways, routes, suggestions, patrols
//! and recording, on small made maps and one of Fio's own.

use fio_format::ids::{OsUuids, SeqUuids};
use fio_nav::suggest::{Fix, Kind};
use fio_nav::*;
use fio_world::World;
use std::sync::Arc;

fn brush(id: &str, lo: P3, hi: P3, more: &str) -> String {
    let (c, s) = ([0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0), [0, 1, 2].map(|k| hi[k] - lo[k]));
    format!(r#"{{"id":"{id}","name":"{id}","pos":{c:?},"size":{s:?}{more}}}"#)
}

fn thing(kind: &str, id: &str, pos: P3, more: &str) -> String {
    format!(r#"{{"type":"{kind}","pos":{pos:?},"properties":{{"id":"{id}","name":"{id}"{more}}}}}"#)
}

fn world(brushes: &[String], things: &[String]) -> World {
    let floor = brush("floor", [-2048.0, -16.0, -2048.0], [2048.0, 0.0, 2048.0], "");
    let brushes = [&[floor], brushes].concat().join(",");
    World::from_level(&fio_json::parse(&format!(r#"{{"version":5,"brushes":[{brushes}],"things":[{}]}}"#, things.join(","))).unwrap()).unwrap()
}

/// The People mesh with these nodes and links.
fn mesh(nodes: &[P3], links: &[(usize, usize)]) -> Navigation {
    let (mut nav, mut ids) = (Navigation::default(), SeqUuids::default());
    let m = &mut nav.meshes[0];
    let n: Vec<String> = nodes.iter().map(|p| m.add_node(*p, &mut ids)).collect();
    for &(a, b) in links {
        m.add_link(&n[a], &n[b], &mut ids).unwrap();
    }
    nav
}

/// Across x = 0 but for a gap from z = 100 to 180.
fn wall() -> Vec<String> {
    vec![brush("w1", [-8.0, 0.0, -2048.0], [8.0, 256.0, 100.0], ""), brush("w2", [-8.0, 0.0, 180.0], [8.0, 256.0, 2048.0], "")]
}

const DOOR: [P3; 2] = [[-4.0, 0.0, 100.0], [4.0, 200.0, 180.0]];

#[test]
fn a_way_is_clear_where_the_body_fits() {
    let s = Scene::of(&world(&wall(), &[]), None);
    let nav = Navigation::default();
    let m = &nav.meshes[0];
    let through = s.way(m, [-200.0, 0.0, 140.0], [200.0, 0.0, 140.0]);
    assert!(through.clear && (60.0..=100.0).contains(&through.width), "{through:?}");
    let blocked = s.way(m, [-200.0, 0.0, 0.0], [200.0, 0.0, 0.0]);
    assert!(!blocked.clear);
    let fat = Mesh { wide: 120.0, ..m.clone() };
    assert!(!s.fits(&fat, [-200.0, 0.0, 140.0], [200.0, 0.0, 140.0]));
    assert_eq!(s.floor([500.0, 50.0, 0.0], 0.0), Some(0.0));
}

#[test]
fn a_route_goes_round_and_through_the_door() {
    let door = brush("door", DOOR[0], DOOR[1], r#","is_door":true,"door_needs_key":true,"door_key_name":"red""#);
    let w = world(&[wall(), vec![door]].concat(), &[]);
    let s = Scene::of(&w, None);
    let mut nav = mesh(&[[-200.0, 0.0, 0.0], [-100.0, 0.0, 140.0], [100.0, 0.0, 140.0]], &[(0, 1), (1, 2)]);
    let m = &mut nav.meshes[0];
    let link = s.read_link(m, &m.links[1].clone());
    assert_eq!((link.kind, link.object.as_str()), (LinkKind::Door, "door"));
    m.links[1] = link;
    let id = m.id.clone();
    // It offers to say which key.
    let all = suggest(&nav, &s, &[], &[]);
    let key = all.iter().find(|x| x.kind == Kind::Key).expect("the key");
    assert!(apply(&mut nav, key, &mut OsUuids));
    let r = route(&nav, &id, [-300.0, 0.0, -100.0], [300.0, 0.0, 0.0], &s).expect("a way");
    assert_eq!(r.links.len(), 1, "{r:?}");
    assert_eq!(r.needs, ["red"]);
    nav.meshes[0].links[1].on = false;
    assert!(route(&nav, &id, [-300.0, 0.0, -100.0], [300.0, 0.0, 0.0], &s).is_none());
}

#[test]
fn it_offers_the_link_through_the_gap_and_what_it_makes_works() {
    let s = Scene::of(&world(&wall(), &[]), None);
    let mut nav = mesh(&[[-100.0, 0.0, 140.0], [100.0, 0.0, 140.0]], &[]);
    let offered = suggest(&nav, &s, &[], &[]);
    let one = offered.iter().find(|x| x.kind == Kind::Link).expect("a link");
    assert!(one.short.contains("gap") && one.gap.is_some(), "{one:?}");
    assert!(apply(&mut nav, one, &mut OsUuids));
    assert!(suggest(&nav, &s, &[], &[]).iter().all(|x| x.key != one.key), "and is done");
    let m = &nav.meshes[0];
    assert!(!m.links[0].id.is_empty() && s.link_works(m, &m.links[0]));
    // One that is ignored is not offered.
    nav = mesh(&[[-100.0, 0.0, 140.0], [100.0, 0.0, 140.0]], &[]);
    let key = suggest(&nav, &s, &[], &[])[0].key.clone();
    nav.ignored.push(key.clone());
    assert!(suggest(&nav, &s, &[], &[]).iter().all(|x| x.key != key));
}

#[test]
fn a_wall_built_since_breaks_a_link_and_it_is_mended() {
    let s = Scene::of(&world(&wall(), &[]), None);
    let mut nav = mesh(&[[-150.0, 0.0, 60.0], [150.0, 0.0, 60.0]], &[(0, 1)]);
    let all = suggest(&nav, &s, &[], &[]);
    let broken = all.iter().find(|x| x.kind == Kind::Broken).unwrap_or_else(|| panic!("{all:?}"));
    assert_eq!(broken.object, "w1");
    assert!(apply(&mut nav, broken, &mut OsUuids));
    let m = &nav.meshes[0];
    assert!(m.links.iter().all(|l| s.link_works(m, l)), "{m:?}");
    assert!(route(&nav, &m.id, [-200.0, 0.0, 60.0], [200.0, 0.0, 60.0], &s).is_some(), "round by the gap: {:?}", m.nodes);
}

#[test]
fn a_drop_is_one_way() {
    let ledge = brush("ledge", [0.0, 0.0, -200.0], [400.0, 128.0, 200.0], "");
    let s = Scene::of(&world(&[ledge], &[]), None);
    let nav = mesh(&[[100.0, 128.0, 0.0], [-100.0, 0.0, 0.0]], &[(0, 1)]);
    let m = &nav.meshes[0];
    let l = s.read_link(m, &m.links[0]);
    assert_eq!((l.kind, l.one_way), (LinkKind::Drop, true));
    let back = s.read_link(m, &Link { a: l.b.clone(), b: l.a.clone(), ..l.clone() });
    assert_eq!(back.a, l.a, "from the top, however it was drawn");
}

#[test]
fn a_lift_is_a_link_with_its_wait_in_the_route() {
    let brushes = [
        brush("ledge", [100.0, 0.0, -300.0], [900.0, 200.0, 300.0], ""),
        brush("lift", [-32.0, -8.0, -64.0], [96.0, 0.0, 64.0], r#","is_mover":true,"start_on":true,"direction":[0,1,0],"distance":200,"speed":64"#),
    ];
    let s = Scene::of(&world(&brushes, &[]), None);
    let mut nav = mesh(&[[-96.0, 0.0, 0.0], [160.0, 200.0, 0.0]], &[]);
    let id = nav.meshes[0].id.clone();
    let (from, to) = ([-200.0, 0.0, 0.0], [300.0, 200.0, 0.0]);
    assert!(route(&nav, &id, from, to, &s).is_none());
    let all = suggest(&nav, &s, &[], &[]);
    let lift = all.iter().find(|x| x.kind == Kind::Mover).unwrap_or_else(|| panic!("{all:?}"));
    assert!(matches!(&lift.fix, Fix::Link(l) if l.kind == LinkKind::Mover && l.object == "lift"));
    assert!(apply(&mut nav, lift, &mut OsUuids));
    assert!(route(&nav, &id, from, to, &s).is_some_and(|r| r.links.len() == 1));
    let m = &nav.meshes[0];
    let cost = s.ride(m, s.solid("lift").unwrap(), m.nodes[0].pos, m.nodes[1].pos).unwrap();
    assert!(cost > 200.0, "longer than it looks: {cost}");
}

#[test]
fn stuck_monsters_are_told_of_from_three_on() {
    let s = Scene::of(&world(&wall(), &[]), None);
    let nav = mesh(&[[-40.0, 0.0, 90.0]], &[]);
    let spot = |times| StuckSpot { mesh: nav.meshes[0].id.clone(), pos: [-40.0, 0.0, 95.0], times };
    let told = |times| suggest(&nav, &s, &[], &[spot(times)]).into_iter().find(|x| x.kind == Kind::Stuck);
    assert!(told(2).is_none());
    assert!(told(3).unwrap().title.contains('3'));
}

fn stop(id: &str, pos: P3, next: &str) -> String {
    thing("pathnode", id, pos, &format!(r#","next_node":"{next}""#))
}

#[test]
fn patrols_and_mover_paths_are_read_from_the_map() {
    let walker = thing("monster", "guard", [-300.0, 96.0, 0.0], r#","patrol":true,"patrol_target":"A","patrol_mode":"ping_pong""#);
    let raft = brush("raft", [-64.0, 300.0, -64.0], [64.0, 316.0, 64.0], r#","is_mover":true,"start_on":true,"path_target":"P""#);
    let things = [
        walker,
        stop("A", [-300.0, 32.0, 0.0], "B"),
        stop("B", [300.0, 32.0, 0.0], ""),
        stop("P", [0.0, 308.0, 0.0], "Q"),
        stop("Q", [0.0, 308.0, 600.0], "P"),
        stop("X", [900.0, 32.0, 0.0], "Y"),
        stop("Y", [900.0, 32.0, 200.0], ""),
    ];
    let w = world(&[wall(), vec![raft]].concat(), &things);
    let walked = patrols(&w);
    let ids = |c: &Chain| c.stops.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
    let guard = walked.iter().find(|c| c.id() == "A").expect("the guard's");
    assert_eq!((ids(guard), guard.users.len(), guard.legs()), (vec!["A".into(), "B".into()], 1, vec![(0, 1)]));
    let ridden = mover_paths(&w);
    let raft = ridden.iter().find(|c| c.id() == "P").expect("the raft's");
    assert_eq!((ids(raft), raft.back_to, raft.users[0].id.as_str()), (vec!["P".into(), "Q".into()], Some(0), "raft"));
    // The leg goes into the wall; the path at 900 is nobody's.
    let s = Scene::of(&w, None);
    let all = suggest(&Navigation::default(), &s, &walked, &[]);
    assert!(all.iter().any(|x| x.kind == Kind::Leg && x.chain == "A"), "{all:?}");
    assert!(all.iter().any(|x| x.kind == Kind::Unused && x.chain == "X"), "{all:?}");
    assert!(!all.iter().any(|x| x.kind == Kind::Unused && x.chain == "P"));
    // A mesh with a way round answers the leg.
    let nav = mesh(&[[-300.0, 0.0, 0.0], [-100.0, 0.0, 140.0], [100.0, 0.0, 140.0], [300.0, 0.0, 0.0]], &[(0, 1), (1, 2), (2, 3)]);
    let all = suggest(&nav, &s, &walked, &[]);
    assert!(!all.iter().any(|x| x.kind == Kind::Leg), "{all:?}");
}

// ---- recording ----

fn walk(r: &mut Recorder, s: &Scene, ids: &mut SeqUuids, path: &[P3]) {
    for p in path.windows(2) {
        let n = (distance(p[0], p[1]) / 4.0).ceil().max(1.0);
        for i in 1..=n as usize {
            let t = i as f64 / n;
            let feet = [0, 1, 2].map(|k| p[0][k] + (p[1][k] - p[0][k]) * t);
            r.step(&Step { feet, up: 0, on_ground: true, portal: String::new(), mover: String::new() }, Some(s), ids);
        }
    }
}

fn recorder() -> Recorder {
    let nav = Arc::new(Navigation::default());
    let id = nav.meshes[0].id.clone();
    Recorder::new(nav, &id).unwrap()
}

#[test]
fn a_walk_leaves_nodes_at_its_turns_and_undo_takes_them() {
    let s = Scene::of(&world(&[], &[]), None);
    let (mut r, mut ids) = (recorder(), SeqUuids::default());
    walk(&mut r, &s, &mut ids, &[[0.0; 3], [200.0, 0.0, 0.0], [200.0, 0.0, 200.0], [0.0, 0.0, 200.0]]);
    r.leave_last(&mut ids);
    let m = r.recorded();
    let near = |p: P3| m.nodes.iter().any(|n| distance(n.pos, p) < 32.0);
    assert!(near([200.0, 0.0, 0.0]) && near([200.0, 0.0, 200.0]) && near([0.0, 0.0, 200.0]), "{:?}", m.nodes);
    assert!(m.nodes.len() <= 6 && m.links.len() + 1 == m.nodes.len());
    let had = m.nodes.len();
    assert!(r.undo_stretch());
    assert!(r.recorded().nodes.len() < had);
    while r.undo_stretch() {}
    assert!(r.recorded().links.is_empty());
}

#[test]
fn portals_lifts_and_drops_are_recorded_as_such() {
    let s = Scene::of(&world(&[], &[]), None);
    let (mut r, mut ids) = (recorder(), SeqUuids::default());
    walk(&mut r, &s, &mut ids, &[[0.0; 3], [100.0, 0.0, 0.0]]);
    let step = |feet, on_ground, portal: &str, mover: &str| Step { feet, up: 0, on_ground, portal: portal.into(), mover: mover.into() };
    r.step(&step([1000.0, 0.0, 0.0], true, "in", ""), Some(&s), &mut ids);
    walk(&mut r, &s, &mut ids, &[[1000.0, 0.0, 0.0], [1100.0, 0.0, 0.0]]);
    for y in 0..100 {
        r.step(&step([1150.0, f64::from(y) * 2.0, 0.0], true, "", "lift"), Some(&s), &mut ids);
    }
    walk(&mut r, &s, &mut ids, &[[1200.0, 200.0, 0.0], [1300.0, 200.0, 0.0]]);
    r.step(&step([1310.0, 150.0, 0.0], false, "", ""), Some(&s), &mut ids);
    walk(&mut r, &s, &mut ids, &[[1330.0, 0.0, 0.0], [1400.0, 0.0, 0.0]]);
    let of = |k| r.recorded().links.iter().filter(|l| l.kind == k).collect::<Vec<_>>();
    assert_eq!(of(LinkKind::Portal).iter().map(|l| l.object.as_str()).collect::<Vec<_>>(), ["in"]);
    assert_eq!(of(LinkKind::Mover).iter().map(|l| l.object.as_str()).collect::<Vec<_>>(), ["lift"]);
    let drops = of(LinkKind::Drop);
    assert!(drops.len() == 1 && drops[0].one_way, "{drops:?}");
}

// ---- a package, and a real map ----

#[test]
fn a_package_has_its_maps_navigation() {
    use fio_format::{asset_archive, package_export, package_session};
    let dir = std::env::temp_dir().join(format!("fio-nav-pack-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps")).unwrap();
    for name in ["a", "b"] {
        std::fs::write(dir.join(format!("maps/{name}.json")), r#"{"version":5,"brushes":[],"things":[]}"#).unwrap();
    }
    let nav = mesh(&[[0.0; 3], [100.0, 0.0, 0.0]], &[(0, 1)]);
    save(&dir, "maps/a.json", &nav).unwrap();
    std::fs::write(dir.join("navigation/b.json"), "{ not one").unwrap();
    let hooks = package_export::Hooks { own_maps: &[], font_file: &|_| String::new() };
    let pack = |map: &str| {
        let file = dir.join(format!("{map}.fiopak"));
        let done = package_export::export(&dir, &file, &Default::default(), &dir.join(format!("maps/{map}.json")), &hooks, &Default::default()).unwrap();
        (file, done)
    };
    let (file, done) = pack("a");
    assert!(done.warnings.is_empty(), "{:?}", done.warnings);
    assert!(package_session::has_member(&file, "navigation/a.json"));
    let play = dir.join("play");
    std::fs::create_dir_all(&play).unwrap();
    asset_archive::set_package(&play, Some(&file));
    assert_eq!(load(&play, "maps/a.json").unwrap(), Some(nav));
    assert_eq!(load(&play, "maps/b.json").unwrap(), None);
    asset_archive::set_package(&play, None);
    // A map of another project, and a copy of it made to be packed.
    let (fio, theirs) = (dir.join("Fio"), dir.join("theirs/maps"));
    std::fs::create_dir_all(&fio).unwrap();
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::copy(dir.join("maps/a.json"), theirs.join("a.json")).unwrap();
    save(&fio, theirs.join("a.json"), &mesh(&[[0.0; 3], [100.0, 0.0, 0.0]], &[(0, 1)])).unwrap();
    for (map, own) in [(theirs.join("a.json"), vec![]), (play.join("a.json"), vec![theirs.clone()])] {
        let _ = std::fs::copy(theirs.join("a.json"), play.join("a.json"));
        let hooks = package_export::Hooks { own_maps: &own, font_file: &|_| String::new() };
        let file = dir.join("theirs.fiopak");
        package_export::export(&fio, &file, &Default::default(), &map, &hooks, &Default::default()).unwrap();
        assert!(package_session::has_member(&file, "navigation/a.json"), "{map:?}");
    }
    // A broken one is told, and left at home.
    let (file, done) = pack("b");
    assert!(done.warnings.iter().any(|w| w.contains("navigation")), "{:?}", done.warnings);
    assert!(!package_session::has_member(&file, "navigation/b.json"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Nothing here is slow or falls over on a real floor, and what it offers
/// can be taken.
#[test]
fn a_real_map() {
    let text = fio_format::pack_maps::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../maps/Office_Floor.json").as_ref()).unwrap();
    let w = World::from_level(&fio_json::parse_bytes(&text).unwrap()).unwrap();
    let s = Scene::of(&w, None);
    // A node every 160 units where a person can stand.
    let (mut nav, mut ids) = (Navigation::default(), SeqUuids::default());
    let (lo, hi) = w.things.pos.iter().fold(([f64::MAX; 3], [f64::MIN; 3]), |(l, h), p| {
        let p = p.to_array();
        ([0, 1, 2].map(|k| l[k].min(p[k])), [0, 1, 2].map(|k| h[k].max(p[k])))
    });
    let m = &mut nav.meshes[0];
    let (wide, tall, step) = (m.wide, m.tall, m.step_up);
    let across = |k: usize| (0..((hi[k] - lo[k]) / 160.0) as usize + 1).map(move |i| lo[k] + i as f64 * 160.0);
    for x in across(0) {
        for z in across(2) {
            if let Some(y) = s.floor([x, lo[1] + 32.0, z], 0.0) {
                if s.stands([x, y, z], wide, tall, step) {
                    m.add_node([x, y, z], &mut ids);
                }
            }
        }
    }
    let nodes = m.nodes.len();
    let began = std::time::Instant::now();
    let mut taken = 0;
    for _ in 0..40 {
        let all = suggest(&nav, &s, &patrols(&w), &[]);
        let Some(one) = all.iter().find(|x| x.kind == Kind::Link) else { break };
        assert!(apply(&mut nav, one, &mut ids));
        taken += 1;
    }
    println!("{nodes} nodes, {taken} links, {:?}", began.elapsed());
    assert!(nodes > 10 && taken > 5, "{nodes} {taken}");
    let m = &nav.meshes[0];
    assert!(m.links.iter().all(|l| s.link_works(m, l)));
}
