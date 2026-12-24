//! Grid query throughput on a shipped map (criterion-free).
//!
//!     cargo run --release -p fio-physics --example grid_bench [-- maps/Office_1970s.json]
//!
//! Loads the map through `fio_world::load::load_map`, populates the grid,
//! then times each query kind over a fixed lattice of points inside the
//! map's bounds and prints queries per second. Also times player ticks.

use std::path::PathBuf;
use std::time::Instant;

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_format::ids::SeqUuids;
use fio_geometry::GeoCache;
use fio_math::Vec3;
use fio_physics::{MoveInput, Player, Scene, SpatialGrid, Still};

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let rel = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "maps/Office_1970s.json".into());
    let path = root.join(&rel);
    let mut reg = Registry::core(EntityEnv::default());
    fio_entities::plugins::register_shipped_plugins(&mut reg).unwrap();
    let doc = fio_json::parse_bytes(&fio_format::pack_maps::read(&path).expect("map")).unwrap();
    let t0 = Instant::now();
    let mut cx = EntityContext::deterministic();
    let mut ids = SeqUuids { next: 0 };
    let (mut world, _) = fio_world::load::load_map(&doc, &reg, &mut cx, &mut ids, || {
        "2026-01-01T00:00:00".into()
    })
    .unwrap();
    let load = t0.elapsed();
    let solver = GeoCache::new();
    let t0 = Instant::now();
    let mut grid = SpatialGrid::new();
    grid.populate(&mut world, &Still, &solver);
    let populate = t0.elapsed();
    println!(
        "{rel}: {} brushes, {} rows, {} cells; load {:?}, populate {:?}",
        world.brushes.len(),
        grid.len(),
        grid.cells().len(),
        load,
        populate
    );

    // The map's extent from the grid's rows.
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for r in 0..grid.len() as u32 {
        let b = grid.row_bounds(r);
        for i in 0..3 {
            lo[i] = lo[i].min(b[i]);
            hi[i] = hi[i].max(b[i + 3]);
        }
    }
    let n = 64;
    let pts: Vec<(f64, f64, f64)> = (0..n * n)
        .map(|k| {
            let (i, j) = (k / n, k % n);
            let x = lo[0] + (hi[0] - lo[0]) * (i as f64 + 0.5) / n as f64;
            let z = lo[2] + (hi[2] - lo[2]) * (j as f64 + 0.5) / n as f64;
            let y = lo[1] + (hi[1] - lo[1]) * ((k * 7 % 13) as f64 / 13.0);
            (x, y, z)
        })
        .collect();

    let bench = |name: &str, reps: usize, f: &mut dyn FnMut() -> usize| {
        let t = Instant::now();
        let mut hits = 0;
        for _ in 0..reps {
            hits += f();
        }
        let secs = t.elapsed().as_secs_f64();
        let q = (reps * pts.len()) as f64;
        println!("{name:>24}: {:>12.0} queries/s  ({hits} hits)", q / secs);
    };
    bench("raycast_down", 20, &mut || {
        pts.iter()
            .filter(|p| grid.raycast_down(p.0, p.2, 10000.0, 0).is_some())
            .count()
    });
    bench("overlaps_wall", 20, &mut || {
        pts.iter()
            .filter(|p| grid.overlaps_wall(p.0, p.1, p.2, 16.0, 0))
            .count()
    });
    bench("get_potential_colliders", 20, &mut || {
        pts.iter()
            .map(|p| {
                let c = Vec3::new(p.0 as f32, p.1 as f32, p.2 as f32);
                grid.get_potential_colliders(c - Vec3::splat(60.0), c + Vec3::splat(60.0))
                    .len()
            })
            .sum()
    });
    bench("has_line_of_sight", 5, &mut || {
        pts.iter()
            .zip(pts.iter().rev())
            .filter(|(a, b)| {
                let s = Vec3::new(a.0 as f32, a.1 as f32, a.2 as f32);
                let e = Vec3::new(
                    s.x + ((b.0 - a.0) * 0.1) as f32,
                    s.y,
                    s.z + ((b.2 - a.2) * 0.1) as f32,
                );
                grid.has_line_of_sight(s, e, true)
            })
            .count()
    });
    let xs: Vec<f64> = pts.iter().map(|p| p.0).collect();
    let zs: Vec<f64> = pts.iter().map(|p| p.2).collect();
    bench("raycast_down_batch", 20, &mut || {
        grid.raycast_down_batch(&xs, &zs, &[10000.0], 0)
            .iter()
            .filter(|v| !v.is_nan())
            .count()
    });

    // Player ticks, standing wherever the first lattice point drops it.
    let scene = Scene {
        world: &world,
        grid: Some(&grid),
        moving: &fio_physics::Moving::NONE,
        runtime: &Still,
        terrain: None,
        solver: &solver,
        gravity: None,
        zero_g: false,
    };
    let (x, _, z) = pts[pts.len() / 2];
    let y = grid.raycast_down(x, z, 10000.0, 0).unwrap_or(0.0) + 60.0;
    let mut p = Player::new(x, z, 0.0, true);
    p.pos.y = y as f32;
    let ticks = 20_000;
    let t = Instant::now();
    for k in 0..ticks {
        p.angle += if k % 600 < 300 { 0.004 } else { -0.004 };
        p.update(1.0 / 60.0, MoveInput::forward(), &scene);
    }
    let secs = t.elapsed().as_secs_f64();
    println!(
        "{:>24}: {:>12.0} ticks/s  (ended at {:?})",
        "player.update",
        ticks as f64 / secs,
        p.pos
    );
}
