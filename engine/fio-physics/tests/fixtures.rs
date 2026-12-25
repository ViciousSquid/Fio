//! Differential replay of `tests/diff/fixtures/physics/*.json`, written by
//! `diff/python/test_emit_physics_fixtures.py` from the Python engine.
//! Skips when the fixtures have not been generated.
//!
//! The comparison is exact: the player keeps each value in the precision
//! the Python keeps it (`f32` vector storage, `f64` component arithmetic),
//! so a correct port reproduces the trajectory bit for bit. Platform libm
//! differences in `sin`/`cos` are the one known way it could not, and would
//! show as a divergence at a turning tick.

use std::path::Path;

use fio_geometry::GeoCache;
use fio_json::{Map, Value};
use fio_math::Vec3;
use fio_physics::player::Ground;
use fio_physics::{MoveInput, Player, Scene, SpatialGrid, Still};
use fio_world::World;

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v:?}"))
}

fn v3(v: &Value) -> [f64; 3] {
    let a = v.as_array().unwrap();
    [f(&a[0]), f(&a[1]), f(&a[2])]
}

fn world_of(brushes: &Value) -> World {
    let mut doc = Map::new();
    doc.insert("brushes", brushes.clone());
    doc.insert("things", Value::Array(vec![]));
    World::from_level(&Value::Object(doc)).unwrap()
}

fn run(
    world: &World,
    grid: Option<&SpatialGrid>,
    solver: &GeoCache,
    fx: &Value,
    run: &Value,
    name: &str,
) -> Result<(), String> {
    let store = &world.brushes;
    let flagged = |key: &str| -> Vec<fio_world::Handle> {
        (0..store.len())
            .filter(|&r| store.records[r].get(key).is_some_and(Value::truthy))
            .map(|r| store.handle(r))
            .collect()
    };
    let movers = flagged("is_mover");
    let doors = flagged("is_door");
    let start = v3(fx.get("start").unwrap().get("pos").unwrap());
    let angle = f(fx.get("start").unwrap().get("angle").unwrap());
    let dt = f(fx.get("dt").unwrap());
    let mut p = Player::new(start[0], start[2], angle, true);
    p.boxes_throw = true; // (Python's way.)
    p.pos.y = start[1] as f32;
    let scene = Scene {
        world,
        grid,
        moving: &fio_physics::Moving::new(&movers, &doors),
        runtime: &Still,
        terrain: None,
        solver,
        gravity: None,
        zero_g: false,
    };
    let ticks = run.get("ticks").unwrap().as_array().unwrap();
    for (i, t) in ticks.iter().enumerate() {
        let inp = t.get("in").unwrap().as_array().unwrap();
        p.angle -= f(&inp[5]);
        let input = MoveInput {
            x: f(&inp[0]) as f32,
            z: f(&inp[1]) as f32,
            jump: inp[2].truthy(),
            crouch: inp[3].truthy(),
            sprint: inp[4].truthy(),
        };
        p.update(dt, input, &scene);
        let pos = v3(t.get("pos").unwrap());
        let vel = v3(t.get("vel").unwrap());
        let got_pos = [p.pos.x as f64, p.pos.y as f64, p.pos.z as f64];
        let got_vel = [
            p.velocity.x as f64,
            p.velocity.y as f64,
            p.velocity.z as f64,
        ];
        let ground = t.get("ground").and_then(Value::as_i64).unwrap_or(-1);
        let got_ground = match p.ground_object {
            Some(Ground::Brush(h)) => store.row(h).map(|r| r as i64).unwrap_or(-2),
            _ => -1,
        };
        let same = got_pos == pos
            && got_vel == vel
            && p.angle == f(t.get("angle").unwrap())
            && p.on_ground == t.get("on_ground").unwrap().truthy()
            && p.ducked == t.get("ducked").unwrap().truthy()
            && got_ground == ground;
        if !same {
            return Err(format!(
                "{name}: tick {} diverges\n  python pos {pos:?} vel {vel:?} on_ground {} ground {ground}\n  rust   pos {got_pos:?} vel {got_vel:?} on_ground {} ground {got_ground}",
                i + 1,
                t.get("on_ground").unwrap().truthy(),
                p.on_ground
            ));
        }
    }
    Ok(())
}

fn queries(world: &World, grid: &SpatialGrid, q: &Value, name: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let rows = |key: &str| {
        q.get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    for e in rows("raycast_down") {
        let a = e.as_array().unwrap();
        let want = if a[3].is_null() { None } else { Some(f(&a[3])) };
        let got = grid.raycast_down(f(&a[0]), f(&a[1]), f(&a[2]), 0);
        if got != want {
            errors.push(format!(
                "{name}: raycast_down{:?}: python {want:?} rust {got:?}",
                &a[..3]
            ));
        }
    }
    for e in rows("overlaps_wall") {
        let a = e.as_array().unwrap();
        let got = grid.overlaps_wall(f(&a[0]), f(&a[1]), f(&a[2]), f(&a[3]), 0);
        if got != a[4].truthy() {
            errors.push(format!(
                "{name}: overlaps_wall{:?}: python {} rust {got}",
                &a[..4],
                a[4].truthy()
            ));
        }
    }
    let vec = |v: &Value| {
        let a = v3(v);
        Vec3::new(a[0] as f32, a[1] as f32, a[2] as f32)
    };
    for e in rows("line_of_sight") {
        let a = e.as_array().unwrap();
        let got = grid.has_line_of_sight(vec(&a[0]), vec(&a[1]), true);
        if got != a[2].truthy() {
            errors.push(format!(
                "{name}: line_of_sight {:?} -> {:?}: python {} rust {got}",
                v3(&a[0]),
                v3(&a[1]),
                a[2].truthy()
            ));
        }
    }
    for e in rows("colliders") {
        let a = e.as_array().unwrap();
        let want: Vec<i64> = a[2]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap())
            .collect();
        let got: Vec<i64> = grid
            .get_potential_colliders(vec(&a[0]), vec(&a[1]))
            .into_iter()
            .map(|r| world.brushes.row(grid.handle(r)).unwrap() as i64)
            .collect();
        if got != want {
            errors.push(format!(
                "{name}: colliders {:?}..{:?}: python {want:?} rust {got:?}",
                v3(&a[0]),
                v3(&a[1])
            ));
        }
    }
    errors
}

/// The Python emitter's `_script(tick)`.
fn script(tick: usize) -> (f64, f64, bool, bool, bool, f64) {
    let move_z = if tick > 4 { 1.0 } else { 0.0 };
    let move_x = if tick % 90 > 60 { -1.0 } else { 0.0 };
    let jump = matches!(tick % 120, 100 | 101);
    let crouch = (300..340).contains(&tick);
    let sprint = (400..460).contains(&tick);
    let turn = if tick > 12 { 3.0 * 0.002 } else { 0.0 };
    (move_x, move_z, jump, crouch, sprint, turn)
}

/// A fixture in the emitter's format, produced by this crate: checks the
/// harness (parsing, input decoding, brush-index mapping), not parity.
#[test]
fn the_harness_replays_its_own_format() {
    let brushes = fio_json::parse(
        r#"[{"pos": [0.0, -96.0, 0.0], "size": [1200.0, 64.0, 1200.0]},
            {"pos": [-300.0, 0.0, 0.0], "size": [64.0, 256.0, 600.0]},
            {"pos": [100.0, -56.0, 0.0], "size": [100.0, 16.0, 100.0], "is_mover": true},
            {"pos": [0.0, 0.0, 300.0], "size": [100.0, 200.0, 16.0], "is_trigger": true}]"#,
    )
    .unwrap();
    let mut world = world_of(&brushes);
    let solver = GeoCache::new();
    let mut grid = SpatialGrid::new();
    grid.populate(&mut world, &Still, &solver);
    let start = [0.0, 40.0, 0.0];
    let angle = (90.0f64).to_radians() + std::f64::consts::PI;
    let movers = vec![world.brushes.handle(2)];
    let mut runs = Vec::new();
    for with_grid in [true, false] {
        let mut p = Player::new(start[0], start[2], angle, true);
        p.boxes_throw = true; // (Python's way.)
        p.pos.y = start[1] as f32;
        let scene = Scene {
            world: &world,
            grid: with_grid.then_some(&grid),
            moving: &fio_physics::Moving::new(&movers, &[]),
            runtime: &Still,
            terrain: None,
            solver: &solver,
            gravity: None,
            zero_g: false,
        };
        let mut ticks = Vec::new();
        for tick in 1..=200 {
            let (mx, mz, jump, crouch, sprint, turn) = script(tick);
            p.angle -= turn;
            p.update(
                1.0 / 60.0,
                MoveInput {
                    x: mx as f32,
                    z: mz as f32,
                    jump,
                    crouch,
                    sprint,
                },
                &scene,
            );
            let mut t = Map::new();
            t.insert(
                "in",
                Value::Array(vec![
                    Value::Float(mx),
                    Value::Float(mz),
                    Value::Bool(jump),
                    Value::Bool(crouch),
                    Value::Bool(sprint),
                    Value::Float(turn),
                ]),
            );
            t.insert(
                "pos",
                Value::vec3([p.pos.x as f64, p.pos.y as f64, p.pos.z as f64]),
            );
            t.insert(
                "vel",
                Value::vec3([
                    p.velocity.x as f64,
                    p.velocity.y as f64,
                    p.velocity.z as f64,
                ]),
            );
            t.insert("angle", Value::Float(p.angle));
            t.insert("on_ground", Value::Bool(p.on_ground));
            t.insert("ducked", Value::Bool(p.ducked));
            let g = match p.ground_object {
                Some(Ground::Brush(h)) => world.brushes.row(h).unwrap() as i64,
                _ => -1,
            };
            t.insert("ground", Value::Int(g));
            ticks.push(Value::Object(t));
        }
        let mut r = Map::new();
        r.insert("grid", Value::Bool(with_grid));
        r.insert("ticks", Value::Array(ticks));
        runs.push(Value::Object(r));
    }
    let mut q = Map::new();
    let mut down = Vec::new();
    for x in [-500.0, 0.0, 100.0] {
        let got = grid.raycast_down(x, 0.0, 10000.0, 0);
        down.push(Value::Array(vec![
            Value::Float(x),
            Value::Float(0.0),
            Value::Float(10000.0),
            got.map_or(Value::Null, Value::Float),
        ]));
    }
    q.insert("raycast_down", Value::Array(down));
    let lo = Value::vec3([-40.0, 0.0, -40.0]);
    let hi = Value::vec3([40.0, 100.0, 40.0]);
    let found =
        grid.get_potential_colliders(Vec3::new(-40.0, 0.0, -40.0), Vec3::new(40.0, 100.0, 40.0));
    let idx = Value::Array(
        found
            .iter()
            .map(|&r| Value::Int(world.brushes.row(grid.handle(r)).unwrap() as i64))
            .collect(),
    );
    q.insert(
        "colliders",
        Value::Array(vec![Value::Array(vec![lo, hi, idx])]),
    );
    let mut fx = Map::new();
    let mut s = Map::new();
    s.insert("pos", Value::vec3(start));
    s.insert("angle", Value::Float(angle));
    fx.insert("start", Value::Object(s));
    fx.insert("dt", Value::Float(1.0 / 60.0));
    let fx = Value::Object(fx);
    // Round-trip through text, as the real fixtures are read.
    let fx = fio_json::parse(&fio_json::dumps_compact(&fx)).unwrap();
    for r in &runs {
        let r = fio_json::parse(&fio_json::dumps_compact(r)).unwrap();
        run(
            &world,
            r.get("grid").unwrap().truthy().then_some(&grid),
            &solver,
            &fx,
            &r,
            "self",
        )
        .unwrap();
    }
    assert!(queries(&world, &grid, &Value::Object(q), "self").is_empty());
}

#[test]
fn replay_python_physics_fixtures() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/diff/fixtures/physics");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!(
            "no physics fixtures at {}: skipped (run diff/python/test_emit_physics_fixtures.py)",
            dir.display()
        );
        return;
    };
    let mut failures = Vec::new();
    let mut files = 0;
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        files += 1;
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let fx = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
        let mut world = world_of(fx.get("brushes").unwrap());
        let solver = GeoCache::new();
        let mut grid = SpatialGrid::new();
        grid.populate(&mut world, &Still, &solver);
        for r in fx.get("runs").unwrap().as_array().unwrap() {
            let with_grid = r.get("grid").unwrap().truthy();
            let label = format!("{name} ({})", if with_grid { "grid" } else { "no grid" });
            if let Err(msg) = run(&world, with_grid.then_some(&grid), &solver, &fx, r, &label) {
                failures.push(msg);
            }
        }
        if let Some(q) = fx.get("queries") {
            failures.extend(queries(&world, &grid, q, &name));
        }
    }
    if files == 0 {
        eprintln!("no physics fixtures in {}: skipped", dir.display());
    }
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
