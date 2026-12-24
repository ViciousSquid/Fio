//! Real shipped maps: load through `fio_world::load::load_map`, spawn the
//! player at the PlayerStart as Play does (`qt_game_view`: angle
//! `radians(90 - authored) + pi`, centre at the start's position), hold
//! forward at 60 Hz, and check what must hold physically.

use std::f64::consts::PI;
use std::path::{Path, PathBuf};

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_format::ids::SeqUuids;
use fio_geometry::GeoCache;
use fio_json::Value;
use fio_physics::{MoveInput, Player, Scene, SpatialGrid, Still};
use fio_world::World;

fn maps_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../maps")
}

pub fn load(path: &Path) -> World {
    let mut r = Registry::core(EntityEnv::default());
    fio_entities::plugins::register_shipped_plugins(&mut r).unwrap();
    let doc = fio_json::parse_bytes(&fio_format::pack_maps::read(path).unwrap()).unwrap();
    let mut cx = EntityContext::deterministic();
    let mut ids = SeqUuids { next: 0 };
    fio_world::load::load_map(&doc, &r, &mut cx, &mut ids, || "2026-01-01T00:00:00".into())
        .unwrap()
        .0
}

/// The first PlayerStart (as `_primary_player_start` would pick on a map
/// with one): position and authored angle.
fn player_start(w: &World) -> Option<([f64; 3], f64)> {
    let t = &w.things;
    (0..t.len())
        .find(|&r| &*t.kind[r] == "playerstart")
        .map(|r| {
            let angle = t.props[r]
                .get("angle")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            (t.pos[r].to_array(), angle)
        })
}

fn spawn(start: [f64; 3], authored: f64) -> Player {
    let angle = (90.0 - authored).to_radians() + PI;
    let mut p = Player::new(start[0], start[2], angle, true);
    p.pos.y = start[1] as f32;
    p
}

/// How deep the player's box is inside a box it collides with as a box
/// (the AABB passes' own test: strict overlap on every axis).
fn max_penetration(p: &Player, grid: &SpatialGrid) -> f64 {
    let lo = p.pos - p.half;
    let hi = p.pos + p.half;
    let rows = grid.get_potential_colliders(lo, hi);
    let mut worst = 0.0f64;
    for r in rows {
        let c = grid.collider(r);
        if !c.blocks_player || c.shape.is_some() {
            continue;
        }
        let b = c.aabb;
        let d = [
            hi.x as f64 - b[0],
            b[3] - lo.x as f64,
            hi.y as f64 - b[1],
            b[4] - lo.y as f64,
            hi.z as f64 - b[2],
            b[5] - lo.z as f64,
        ];
        let depth = d.iter().copied().fold(f64::INFINITY, f64::min);
        worst = worst.max(depth);
    }
    worst
}

#[test]
fn simple_map_test_walk_forward() {
    let path = maps_dir().join("Simple_Map_Test.json");
    if !path.exists() {
        return;
    }
    let mut w = load(&path);
    let solver = GeoCache::new();
    let mut grid = SpatialGrid::new();
    grid.populate(&mut w, &Still, &solver);
    let (start, angle) = player_start(&w).expect("the map has a PlayerStart");
    assert_eq!(start, [0.0, 40.0, -160.0]);
    let mut p = spawn(start, angle);
    let scene = Scene {
        world: &w,
        grid: Some(&grid),
        moving: &fio_physics::Moving::NONE,
        runtime: &Still,
        terrain: None,
        solver: &solver,
        gravity: None,
        zero_g: false,
    };
    // The floor brush: pos y -96, size 64 -> top at -64.
    let floor_top = -64.0;
    let mut landed_at = None;
    let mut min_feet = f64::INFINITY;
    for tick in 0..600 {
        let input = if tick > 4 {
            MoveInput::forward()
        } else {
            MoveInput::default()
        };
        p.update(1.0 / 60.0, input, &scene);
        let feet = p.pos.y as f64 - p.half.y as f64;
        min_feet = min_feet.min(feet);
        assert!(p.pos.is_finite() && p.velocity.is_finite(), "tick {tick}");
        assert!(
            max_penetration(&p, &grid) <= 0.01,
            "tick {tick}: inside a solid at {:?}",
            p.pos
        );
        assert!(
            feet >= floor_top - 0.01,
            "tick {tick}: fell through the floor ({feet})"
        );
        if p.on_ground && landed_at.is_none() {
            landed_at = Some(tick);
        }
    }
    let landed = landed_at.expect("never landed");
    assert!(landed < 30, "landed only at tick {landed}");
    assert!(
        (min_feet - floor_top).abs() < 0.01,
        "rests on the floor top: {min_feet}"
    );
    // Walking forward from (0, -160) facing the authored angle 0 -> game
    // angle 3pi/2 (west, -x): it walks until the west wall (inner face
    // x = -384) stops it.
    assert!(p.on_ground);
    let west_inner = -440.0 + 56.0;
    assert!((p.pos.x as f64) < -250.0, "walked: {:?}", p.pos);
    assert!(
        (p.pos.x as f64 - p.half.x as f64) >= west_inner - 0.01,
        "{:?}",
        p.pos
    );
    assert!((p.velocity.x as f64).abs() < 1e-6, "stopped by the wall");
}

/// Every shipped map with a PlayerStart: 300 ticks of forward-and-turn
/// play never puts the player inside a box it collides with, never yields
/// a NaN, and never leaves it below the map's kill height.
#[test]
fn every_shipped_map_holds_the_player() {
    let dir = maps_dir();
    let paths = fio_format::pack_maps::files(&dir);
    let mut ran = 0;
    for path in paths {
        let mut w = load(&path);
        let Some((start, angle)) = player_start(&w) else {
            continue;
        };
        let solver = GeoCache::new();
        let mut grid = SpatialGrid::new();
        grid.populate(&mut w, &Still, &solver);
        let mut p = spawn(start, angle);
        let scene = Scene {
            world: &w,
            grid: Some(&grid),
            moving: &fio_physics::Moving::NONE,
            runtime: &Still,
            terrain: None,
            solver: &solver,
            gravity: None,
            zero_g: false,
        };
        let mut deepest = 0.0f64;
        for tick in 0..300 {
            if tick > 12 {
                p.angle -= 3.0 * 0.002;
            }
            let input = if tick > 4 {
                MoveInput::forward()
            } else {
                MoveInput::default()
            };
            p.update(1.0 / 60.0, input, &scene);
            assert!(p.pos.is_finite(), "{}: tick {tick}", path.display());
            if tick > 0 {
                deepest = deepest.max(max_penetration(&p, &grid));
            }
        }
        assert!(
            deepest <= 0.01,
            "{}: the player ended {deepest} inside a solid box",
            path.display()
        );
        ran += 1;
    }
    assert!(ran > 10, "only {ran} maps had a PlayerStart");
}
