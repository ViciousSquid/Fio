//! A scout's way as it is watched: over all the ground, in one go, with the
//! lifts it rides, and not for long.

use fio_format::ids::SeqUuids;
use fio_nav::scout::starts_of;
use fio_nav::*;
use fio_world::World;

fn map(name: &str) -> World {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../maps/").to_string() + name + ".json";
    let text = std::fs::read_to_string(file).unwrap();
    World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
}

fn sent(w: &World, flies: bool) -> (Scene, Mesh, Replay) {
    let scene = Scene::of(w, None);
    let mut mesh = Mesh::for_kind(flies);
    let starts = starts_of(w, &scene, flies);
    let start = starts.first().copied();
    let mut scout = Scout::new(&scene, &mesh, starts);
    while scout.step().is_some() {}
    scout.leave(&mut mesh, &mut SeqUuids::default());
    drop(scout);
    let began = std::time::Instant::now();
    let replay = Replay::of(&scene, &mesh, start);
    println!(
        "{} nodes, {:.1} s, made in {:?}",
        mesh.nodes.len(),
        replay.secs(),
        began.elapsed()
    );
    (scene, mesh, replay)
}

/// The moments of a replay, a sixtieth of a second apart.
fn moments(r: &Replay) -> impl Iterator<Item = f64> {
    (0..=(r.secs() * 60.0) as usize).map(|i| i as f64 / 60.0)
}

#[test]
fn it_rides_the_lift_and_the_lift_goes_with_it() {
    let w = map("Elevator_Test");
    let (scene, mesh, r) = sent(&w, false);
    let lift = scene.solids().iter().find(|s| s.name == "Lift").unwrap();
    let (mut rode, mut jumps) = (0, 0);
    let (mut fastest, mut highest) = (0.0f64, 0.0f64);
    let mut last: Option<(P3, f64)> = None;
    for t in moments(&r) {
        let now = r.now(t).unwrap();
        let all: Vec<_> = r.lifts(t).collect();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].0, lift.id);
        let by = all[0].1;
        assert!(by[0].abs() < 1e-9 && by[2].abs() < 1e-9, "only up and down");
        assert!((-1e-9..=512.0 + 1e-9).contains(&by[1]), "{by:?}");
        highest = highest.max(by[1]);
        if let Some((was, lifted)) = last {
            // It goes on, or is anew at a node, not to go back a long way.
            if distance(was, now.foot.at) > 24.0 {
                jumps += 1;
                let there = |n: &Node| distance(n.pos, now.foot.at) < 24.0;
                assert!(
                    mesh.nodes.iter().any(there) && by[1] == lifted,
                    "{now:?} at {t}"
                );
            }
            if (by[1] - lifted).abs() > 1e-6 {
                fastest = fastest.max((by[1] - lifted).abs() * 60.0);
                let inside = (0..3)
                    .step_by(2)
                    .all(|k| (lift.lo[k]..=lift.hi[k]).contains(&now.foot.at[k]));
                if inside {
                    // Its feet are on the lift's top.
                    assert!(
                        (now.foot.at[1] - (lift.hi[1] + by[1])).abs() < 1e-6,
                        "{now:?} {by:?}"
                    );
                    rode += 1;
                }
            }
        }
        last = Some((now.foot.at, by[1]));
        assert!((distance(now.faces, [0.0; 3]) - 1.0).abs() < 1e-6 && now.faces[1].abs() < 1e-9);
    }
    // Two floors, at its own speed (110) or half as much more.
    assert!(rode > 150 && highest > 511.0, "{rode} {highest}");
    assert!((110.0..=166.0).contains(&fastest), "{fastest}");
    assert!(jumps == 1, "{jumps}");
    // It came by every node.
    for n in &mesh.nodes {
        let by = moments(&r).any(|t| distance(r.now(t).unwrap().foot.at, n.pos) < 8.0);
        assert!(by, "{:?}", n.pos);
    }
    assert!(r.now(r.secs() + 0.01).is_none(), "then it is over");
}

#[test]
fn it_takes_no_longer_than_one_likes_to_watch() {
    let w = map("Elevator_Test");
    for flies in [false, true] {
        let (scene, mut mesh, r) = sent(&w, flies);
        assert!(r.secs() > 5.0 && r.secs() <= 32.0, "{}", r.secs());
        // The same ground over and over, further than anybody would watch.
        let nodes = mesh.nodes.clone();
        for far in 1..60 {
            let id = |id: &str| format!("{id} {far}");
            let last = mesh.nodes[mesh.nodes.len() - 1].id.clone();
            mesh.nodes.extend(nodes.iter().map(|n| Node {
                id: id(&n.id),
                pos: [n.pos[0] + 2_000.0 * f64::from(far), n.pos[1], n.pos[2]],
                ..n.clone()
            }));
            let on: Vec<_> = nodes.iter().map(|n| id(&n.id)).collect();
            mesh.add_link(&last, &on[0], &mut SeqUuids::default());
            for w in on.windows(2) {
                mesh.add_link(&w[0], &w[1], &mut SeqUuids::default());
            }
        }
        let r = Replay::of(&scene, &mesh, None);
        assert!((24.0..=32.0).contains(&r.secs()), "{}", r.secs());
    }
}

/// It is where the last ride left it, and is sent for from below.
#[test]
fn a_lift_that_is_elsewhere_comes_first() {
    let (scene, mut mesh, _) = sent(&map("Elevator_Test"), false);
    let floor = |id: &str| mesh.nodes.iter().find(|n| n.id == id).unwrap().pos[1];
    let upper: Vec<String> = (mesh.links.iter())
        .filter(|l| l.kind == LinkKind::Mover && floor(&l.a) > 0.0 && floor(&l.b) > 0.0)
        .map(|l| l.id.clone())
        .collect();
    assert_eq!(upper.len(), 1);
    // From the second floor there is no way to the third any more.
    mesh.links.retain(|l| l.id != upper[0]);
    let r = Replay::of(&scene, &mesh, Some([0.0, 0.0, 160.0].into()));
    // The heights it turns at, as its floor is seen to go.
    let mut turns = vec![0.0f64];
    let (mut last, mut up) = (0.0, false);
    for t in moments(&r) {
        let by = r.lifts(t).next().unwrap().1[1];
        if by != last {
            if turns.len() == 1 || (by > last) != up {
                turns.push(by);
            }
            up = by > last;
            *turns.last_mut().unwrap() = by;
            // Down it goes empty; up there is somebody on it.
            let feet = r.now(t).unwrap().foot.at;
            assert!(
                !up || by < 4.0 || (feet[1] - by).abs() < 1e-6,
                "{feet:?} {by}"
            );
        }
        last = by;
    }
    let turns: Vec<f64> = turns.iter().map(|v| v.round()).collect();
    assert!(turns.len() == 4 && turns[2] == 0.0, "{turns:?}");
    let ups = [turns[1], turns[3]];
    assert!(ups == [256.0, 512.0] || ups == [512.0, 256.0], "{turns:?}");
}

/// Upside down, too, its feet are where gravity has them.
#[test]
fn it_stands_as_gravity_has_it() {
    let (_, mesh, r) = sent(&map("gravity_test"), false);
    let ups = |all: &mut dyn Iterator<Item = u8>| {
        let mut all: Vec<u8> = all.collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    let seen = ups(&mut moments(&r).filter_map(|t| Some(r.now(t)?.foot.up)));
    assert_eq!(seen, ups(&mut mesh.nodes.iter().map(|n| n.up)));
    assert!(seen.len() > 1);
}

#[test]
fn of_nothing_there_is_nothing_to_see() {
    let w = map("Elevator_Test");
    let scene = Scene::of(&w, None);
    let r = Replay::of(&scene, &Mesh::for_kind(false), None);
    assert!(r.is_empty() && r.now(0.0).is_none() && r.lifts(0.0).count() == 0);
}
