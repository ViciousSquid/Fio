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
