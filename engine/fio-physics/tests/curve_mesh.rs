//! What a body meets of a solid curve: its own surface, triangle by triangle.

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_format::ids::OsUuids;
use fio_json::Value;
use fio_math::DVec3;
use fio_physics::MeshWorld;

#[test]
fn a_solid_curve_is_met_where_it_is() {
    // Two walls of a quarter of a cylinder about (0, 0), one of them solid.
    let wall = |solid: bool, y: f64| {
        let points: Vec<Value> = [-64.0, 0.0, 64.0]
            .iter()
            .flat_map(|&h| [[100.0, h, 0.0], [100.0, h, 100.0], [0.0, h, 100.0]])
            .map(|[x, h, z]| Value::vec3([x - 50.0, h, z - 50.0]))
            .collect();
        let grid = fio_geometry::patch::Grid {
            width: 3,
            height: 3,
            points: points
                .iter()
                .map(|p| {
                    let a = p.as_array().unwrap();
                    DVec3::from_array(std::array::from_fn(|k| a[k].as_f64().unwrap()))
                })
                .collect(),
        };
        let mut b = fio_json::Map::new();
        b.insert("pos", Value::vec3([50.0, y, 50.0]));
        let patch = fio_geometry::patch::make_patch(&grid, "wall", solid, None, false, false);
        b.insert("patch", Value::Object(patch.unwrap()));
        assert!(fio_geometry::patch::commit(
            &mut b,
            None,
            Some("rock.png".into())
        ));
        Value::Object(b)
    };
    let mut doc = fio_json::Map::new();
    doc.insert("version", Value::Int(5));
    doc.insert("things", Value::Array(Vec::new()));
    doc.insert(
        "brushes",
        Value::Array(vec![wall(false, 0.0), wall(true, 300.0)]),
    );
    let reg = Registry::core(EntityEnv::default());
    let mut cx = EntityContext::deterministic();
    let now = || "1970-01-01T00:00:00".to_string();
    let (world, _) =
        fio_world::load::load_map(&Value::Object(doc), &reg, &mut cx, &mut OsUuids, now).unwrap();
    let meshes = MeshWorld::from_curves(&world, 256.0);
    assert_eq!(meshes.proxies.len(), 1, "one is no solid");
    let proxy = &meshes.proxies[0];
    assert_eq!(world.brushes.row(proxy.source), Some(1));
    // Curved one way only: a strip of panels, two triangles to each.
    assert_eq!(proxy.triangles.len(), 2 * 4);
    let mut area = 0.0;
    for (tri, n) in &proxy.triangles {
        let [a, b, c] = tri.map(DVec3::from_array);
        let n = DVec3::from_array(*n);
        assert!((n.length() - 1.0).abs() < 1e-9 && n.y.abs() < 1e-9);
        for p in [a, b, c] {
            assert!((236.0..=364.0).contains(&p.y), "{p:?}");
            // A quadratic arc is within a few units of the circle.
            let r = (p.x * p.x + p.z * p.z).sqrt();
            assert!((99.0..107.0).contains(&r), "{p:?}: {r}");
        }
        assert!((a - b).dot(n).abs() < 1e-6 && (a - c).dot(n).abs() < 1e-6);
        area += (b - a).cross(c - a).length() * 0.5;
    }
    // A quarter of the way round, 128 high.
    let arc = std::f64::consts::FRAC_PI_2 * 103.0 * 128.0;
    assert!((area - arc).abs() < 0.03 * arc, "{area} for {arc}");
}

/// Monsters, sight and a ray down meet the surface of a curve and not the
/// box around it: a nest of curves is empty inside.
#[test]
fn a_curve_is_no_solid_box_to_monsters_and_sight() {
    let mesh = |r: f64| {
        // A shell of eight walls round the middle, 400 high, open above.
        let corner = |i: usize| {
            let a = std::f64::consts::FRAC_PI_4 * i as f64;
            [r * a.cos(), r * a.sin()]
        };
        let sides = (0..8).flat_map(|i| {
            let ([ax, az], [bx, bz]) = (corner(i), corner(i + 1));
            let (a, b, c, d) = ([ax, 0.0, az], [bx, 0.0, bz], [bx, 400.0, bz], [ax, 400.0, az]);
            let mid = [-(ax + bx) / 2.0, 0.0, -(az + bz) / 2.0];
            [([a, b, c], mid), ([a, c, d], mid)]
        });
        sides.collect::<Vec<_>>()
    };
    let handle = fio_world::Handle { slot: 0, gen: 0 };
    let mut meshes = MeshWorld { cell_size: 256.0, ..MeshWorld::default() };
    meshes.extend(fio_physics::MeshProxy::new(handle, mesh(500.0), 256.0));
    let mut grid = fio_physics::SpatialGrid::new();
    let rows = fio_physics::rigid::curves::CurveRows::from_meshes(&meshes);
    grid.set_curves(Some(std::sync::Arc::new(rows)));
    let wall = |x: f64, z: f64| grid.overlaps_wall(x, 100.0, z, 80.0, 0);
    assert!(!wall(0.0, 0.0) && !wall(300.0, 0.0), "it floats inside");
    assert!(wall(460.0, 0.0) && wall(0.0, -460.0), "and stops at the shell");
    assert!(!wall(495.0, 495.0), "outside, in the corner of the box");
    let sees = |a: [f32; 3], b: [f32; 3]| {
        grid.has_line_of_sight(fio_math::Vec3::from(a), fio_math::Vec3::from(b), true)
    };
    assert!(sees([-300.0, 100.0, 0.0], [300.0, 100.0, 50.0]));
    assert!(!sees([0.0, 100.0, 0.0], [900.0, 100.0, 0.0]));
    assert!(sees([0.0, 300.0, 0.0], [0.0, 900.0, 20.0]), "out at the top");
    let far = grid.ray_hit_distances([0.0, 100.0, 0.0], &[[0.0, 0.0, 1.0], [0.0, 1.0, 0.0]], 900.0, true);
    assert!((far[0] - 500.0).abs() < 1e-6 && far[1] == 900.0, "{far:?}");
    assert_eq!(grid.raycast_down(10.0, 10.0, 300.0, 0), None, "no floor");
}
