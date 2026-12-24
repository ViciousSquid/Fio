//! What bodies that do nothing cost: parked ones, by how many come back from
//! among how many, and ones at rest near the player. Ignored; run it built
//! for release:
//!
//! ```text
//! cargo test --release -p fio-sim --test parked_bodies -- --ignored --nocapture --test-threads 1
//! ```

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

use fio_geometry::GeoCache;
use fio_physics::{SpatialGrid, Still};
use fio_sim::assets::Assets;
use fio_sim::props::PropPhysics;
use fio_sim::session::PlaySession;
use fio_sim::writes::WriteLog;
use fio_world::spatial;
use fio_world::store::Parked;
use fio_world::World;

/// `n` crates in the air, far from each other, and their bodies.
fn crates(n: usize) -> (World, PropPhysics) {
    let thing = |k: usize| {
        let (x, z) = (64 * (k % 128), 64 * (k / 128));
        format!(
            r#"{{"type":"prop_physics","pos":[{x},40,{z}],"properties":{{"model_path":"m.obj","mass":5,"physics_enabled":true,"no_collision":false,"collision_size":[8,8,8]}}}}"#
        )
    };
    let things: Vec<String> = (0..n).map(thing).collect();
    let doc = format!(
        r#"{{"version":5,"mass_unit":"kg","brushes":[],"things":[{}]}}"#,
        things.join(",")
    );
    let mut world = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut grid = SpatialGrid::new();
    grid.populate(&mut world, &Still, &GeoCache::new());
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let props = PropPhysics::start(
        &mut world,
        &grid,
        &mut WriteLog::default(),
        &mut Assets::new(&root),
        &GeoCache::new(),
    );
    assert_eq!(props.things.len(), n);
    (world, props)
}

fn park(world: &mut World, rows: &[usize], parked: bool) {
    let (how, tier) = if parked {
        (Parked::Thing, spatial::TIER_DORMANT)
    } else {
        (Parked::No, spatial::TIER_NEAR)
    };
    world.park_things(rows.iter().copied(), how);
    for &r in rows {
        world.set_tier(r, tier);
    }
}

/// Microseconds `refresh_flags` takes.
fn refreshed(world: &mut World, props: &mut PropPhysics) -> f64 {
    let t = Instant::now();
    props.refresh_flags(world);
    t.elapsed().as_secs_f64() * 1e6
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// `M` parked, `N` of them (spread over the parked) back and parked again,
/// and a tick in which one live body's flags changed and nothing came or
/// went. Middle of 41 rounds, microseconds.
#[test]
#[ignore]
fn some_come_back_from_among_many() {
    println!("parked  back |    return      park  neither");
    for m in [100, 400, 1600, 10_000] {
        for n in [1, 16, 256] {
            if n > m {
                continue;
            }
            // The first 64 crates stay live, as the bodies near the player.
            let (mut world, mut props) = crates(64 + m);
            let all: Vec<usize> = (64..64 + m).collect();
            park(&mut world, &all, true);
            props.refresh_flags(&mut world);
            let (mut back, mut away, mut idle) = (Vec::new(), Vec::new(), Vec::new());
            for round in 0..41 {
                let some: Vec<usize> = (0..n).map(|k| 64 + (k * (m / n) + round * 7) % m).collect();
                park(&mut world, &some, false);
                back.push(refreshed(&mut world, &mut props));
                assert_eq!(props.things.len(), 64 + n);
                park(&mut world, &some, true);
                away.push(refreshed(&mut world, &mut props));
                assert_eq!(props.things.len(), 64);
                world.set_tier(round, spatial::TIER_ACTIVE);
                idle.push(refreshed(&mut world, &mut props));
            }
            println!(
                "{m:>6} {n:>5} | {:>9.1} {:>9.1} {:>8.2}",
                median(back),
                median(away),
                median(idle)
            );
        }
    }
}

/// `n` crates standing on a floor in rows 32 apart round the player, and at
/// the end of the middle row, if `driven`, a heavy one to drive through them.
fn standing(n: usize, driven: bool) -> (World, PlaySession, f64) {
    let side = (n as f64).sqrt().ceil() as i64;
    let mut things = vec![
        r#"{"type":"playerstart","pos":[0,48,0],"properties":{"name":"Start","id":"start","primary":true,"angle":90}}"#
            .to_string(),
    ];
    let mut thing = |x: i64, z: i64, size: i64, mass: i64| {
        things.push(format!(
            r#"{{"type":"prop_physics","pos":[{x},{},{z}],"properties":{{"model_path":"m.obj","mass":{mass},"physics_enabled":true,"no_collision":false,"collision_size":[{size},{size},{size}]}}}}"#,
            size / 2
        ));
    };
    if driven {
        thing(-(side / 2) * 32 - 80, 80, 40, 500);
    }
    // (A clearing of 64 round the player.)
    let spots = (0..).map(|k| (k % side - side / 2, k / side - side / 2));
    let clear = |&(x, z): &(i64, i64)| x.abs() > 2 || z.abs() > 2;
    for (x, z) in spots.filter(clear).take(n) {
        thing(x * 32, z * 32, 16, 5);
    }
    let doc = format!(
        r#"{{"version":5,"mass_unit":"kg","brushes":[{{"pos":[0,-8,0],"size":[16384,16,16384],"id":"floor"}}],"things":[{}]}}"#,
        things.join(",")
    );
    let mut world = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let t = Instant::now();
    let session = PlaySession::start(&mut world).unwrap();
    (world, session, t.elapsed().as_secs_f64() * 1e3)
}

/// A tick with `N` bodies at rest near the player, and one with a heavy body
/// driven through them; the mean of 400 ticks (200 steps of the physics),
/// milliseconds, and what became of every body as one number.
#[test]
#[ignore]
fn bodies_at_rest_near_the_player() {
    for driven in [false, true] {
        for n in [0, 100, 1000, 5000] {
            let (mut world, mut session, start) = standing(n, driven);
            fio_par::with_threads(1, || {
                for _ in 0..60 {
                    session.tick_on(&mut world);
                }
                fio_prof::set_enabled(true);
                let _ = fio_prof::take();
                let (mut whole, mut awake) = (0.0, 0);
                for _ in 0..400 {
                    if driven {
                        session.props.soma.wake(0, Some([300.0, 0.0, 0.0]));
                    }
                    let t = Instant::now();
                    session.tick_on(&mut world);
                    whole += t.elapsed().as_secs_f64() * 1e3 / 400.0;
                    let rows = &session.props.soma.rows;
                    awake += rows.awake.iter().filter(|&&a| a).count();
                }
                fio_prof::set_enabled(false);
                let mut stages: BTreeMap<&str, f64> = BTreeMap::new();
                for s in fio_prof::take().into_iter().flat_map(|t| t.spans) {
                    *stages.entry(s.name).or_default() += (s.end_ns - s.start_ns) as f64 * 1e-6;
                }
                let mut hash = DefaultHasher::new();
                let b = &session.props.soma.rows;
                for i in 0..b.len() {
                    b.position[i].map(f64::to_bits).hash(&mut hash);
                    b.orientation[i].map(f64::to_bits).hash(&mut hash);
                    b.velocity[i].map(f64::to_bits).hash(&mut hash);
                    (b.still[i].to_bits(), b.awake[i]).hash(&mut hash);
                }
                println!(
                    "{n:>5} {} | tick {whole:.4} awake {:.1} | start {start:.0} ms | {:016x}",
                    if driven { "driven" } else { "rest  " },
                    awake as f64 / 400.0,
                    hash.finish()
                );
                let mut by: Vec<_> = stages.into_iter().collect();
                by.sort_by(|a, b| b.1.total_cmp(&a.1));
                for (stage, ms) in by.iter().take(9) {
                    println!("        {:>8.4} {stage}", ms / 400.0);
                }
            });
        }
    }
}

/// A tick with 5,000 crates at rest near the player and one lift elsewhere:
/// standing, going with nothing on it, and with a stack of four crates; the
/// mean of 600 ticks, five times each, milliseconds, and the part of it that
/// is physics.
#[test]
#[ignore]
fn a_lift_goes_and_5000_rest_elsewhere() {
    for (what, goes, on) in [
        ("standing", false, 0),
        ("going, nothing on it", true, 0),
        ("going, 4 crates on it", true, 4),
        ("going, 100 crates on it", true, 100),
    ] {
        let (mut world, session, _) = standing(5000, false);
        session.stop(&mut world);
        let mut doc = world.to_level();
        let lift = r#"{"pos":[4000,56,4000],"size":[512,16,512],"id":"lift","name":"lift","is_mover":true,"speed":8,"distance":400,"direction":[0,1,0]}"#;
        let list = |doc: &mut fio_json::Value, key: &str, text: &str| {
            let list = doc.as_object_mut().unwrap().get_mut(key).unwrap();
            let new = fio_json::parse(text).unwrap();
            list.as_array_mut().unwrap().push(new);
        };
        list(&mut doc, "brushes", lift);
        for k in 0..on {
            let (c, y) = (k / 4, 72 + 16 * (k % 4));
            let at = [3850 + 40 * (c % 5), y, 3850 + 40 * (c / 5)];
            list(
                &mut doc,
                "things",
                &format!(
                    r#"{{"type":"prop_physics","pos":[{},{},{}],"properties":{{"model_path":"m.obj","mass":5,"physics_enabled":true,"no_collision":false,"collision_size":[16,16,16]}}}}"#,
                    at[0], at[1], at[2]
                ),
            );
        }
        world = World::from_level(&doc).unwrap();
        let mut session = PlaySession::start(&mut world).unwrap();
        fio_par::with_threads(1, || {
            for _ in 0..60 {
                session.tick_on(&mut world);
            }
            if goes {
                session.fire_input(&mut world, "lift", "Open", "");
            }
            // (The dearest of the first ticks: every body is filed once.)
            let mut first = 0f64;
            for _ in 0..60 {
                let t = Instant::now();
                session.tick_on(&mut world);
                first = first.max(t.elapsed().as_secs_f64() * 1e3);
            }
            let (mut whole, mut physics) = (Vec::new(), Vec::new());
            for _ in 0..5 {
                fio_prof::set_enabled(true);
                let _ = fio_prof::take();
                let t = Instant::now();
                for _ in 0..600 {
                    session.tick_on(&mut world);
                }
                whole.push(t.elapsed().as_secs_f64() * 1e3 / 600.0);
                fio_prof::set_enabled(false);
                let spans = fio_prof::take().into_iter().flat_map(|t| t.spans);
                let ns: u64 = spans
                    .filter(|s| s.name == "physics")
                    .map(|s| s.end_ns - s.start_ns)
                    .sum();
                physics.push(ns as f64 * 1e-6 / 600.0);
            }
            let ends = |v: &[f64]| {
                let least = v.iter().copied().fold(f64::INFINITY, f64::min);
                (least, median(v.to_vec()))
            };
            let ((a, b), (c, d)) = (ends(&whole), ends(&physics));
            println!("{what:<24} | tick {a:.4} least {b:.4} middle | physics {c:.4} {d:.4} | first {first:.3}");
        });
    }
}

/// What tells whether bodies stand on anything, over them all (Play start,
/// and the step after a body comes): on the floor, in stacks of five, and
/// hanging in the air. Middle of 15, milliseconds.
#[test]
#[ignore]
fn who_stands_on_whom() {
    use fio_physics::soma::BodyDesc;
    println!("bodies |  on the floor  stacked  in the air");
    for n in [100, 1000, 5000] {
        let mut world = World::from_level(
            &fio_json::parse(r#"{"version":5,"mass_unit":"kg","brushes":[{"pos":[0,-8,0],"size":[16384,16,16384],"id":"floor"}],"things":[]}"#).unwrap(),
        )
        .unwrap();
        let mut grid = SpatialGrid::new();
        grid.populate(&mut world, &Still, &GeoCache::new());
        let cost = |high: usize, lift: f64| {
            let mut soma = fio_physics::soma::Soma::new();
            for k in 0..n {
                let (c, y) = (k / high, k % high);
                soma.register(&BodyDesc {
                    origin: [
                        (c % 70) as f64 * 32.0,
                        8.0 + lift + 16.0 * y as f64,
                        (c / 70) as f64 * 32.0,
                    ],
                    rotation: Some([0.0; 3]),
                    local_centre: [0.0; 3],
                    local_half: [8.0; 3],
                    rolls: false,
                    topples: false,
                    round: false,
                    mass: 5.0,
                    bounciness: 0.0,
                    falls: true,
                    coarse: false,
                    angular_damping: 0.0,
                    drop_spin: [0.0; 3],
                    friction: 0.5,
                    linear_damping: 0.1,
                    solid: true,
                    physics_enabled: true,
                    inactive: false,
                    tier: 0,
                    mesh: None,
                    faces: None,
                });
            }
            let mut awake = 0;
            let rounds = (0..15).map(|_| {
                soma.rows.awake.fill(false);
                let t = Instant::now();
                soma.wake_floating(&grid, None, None);
                let ms = t.elapsed().as_secs_f64() * 1e3;
                awake = soma.rows.awake.iter().filter(|&&a| a).count();
                ms
            });
            let ms = median(rounds.collect());
            assert_eq!(awake, if lift > 0.0 { n } else { 0 });
            ms
        };
        let (floor, stacked, air) = (cost(1, 0.0), cost(5, 0.0), cost(1, 200.0));
        println!("{n:>6} | {floor:>13.3} {stacked:>8.3} {air:>11.3}");
    }
}
