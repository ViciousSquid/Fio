//! What parking bodies and bringing some of them back costs, by how many are
//! parked. Ignored; run it built for release:
//!
//! ```text
//! cargo test --release -p fio-sim --test parked_bodies -- --ignored --nocapture
//! ```

use std::time::Instant;

use fio_geometry::GeoCache;
use fio_physics::{SpatialGrid, Still};
use fio_sim::assets::Assets;
use fio_sim::props::PropPhysics;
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
