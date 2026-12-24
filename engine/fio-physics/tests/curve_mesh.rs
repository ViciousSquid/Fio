//! Solid curves' collision triangles against Python's
//! (`engine/patch_geometry.py::collision_triangles`, as
//! `LogicCollision.build_curve_collision_brushes` files them), bit for bit.
//!
//! `tests/diff/fixtures/curves/collision.json` is written by
//! `diff/python/emit_curve_fixtures.py`: per map, per solid curve in brush
//! order, the world-space vertices and normal of each triangle.

use std::path::PathBuf;

use fio_entities::{EntityContext, EntityEnv, Registry};
use fio_format::ids::OsUuids;
use fio_json::Value;
use fio_physics::MeshWorld;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn row(v: &Value) -> [u64; 3] {
    let a = v.as_array().unwrap();
    [
        a[0].as_f64().unwrap().to_bits(),
        a[1].as_f64().unwrap().to_bits(),
        a[2].as_f64().unwrap().to_bits(),
    ]
}

#[test]
fn curve_collision_triangles_match_python() {
    let path = root().join("tests/diff/fixtures/curves/collision.json");
    let fx = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let mut curves = 0;
    for (map, want) in fx.as_object().unwrap().iter() {
        let bytes = fio_format::pack_maps::read(&root().join(map.as_str())).unwrap();
        let doc = fio_json::parse_bytes(&bytes).unwrap();
        let mut reg = Registry::core(EntityEnv::default());
        fio_entities::plugins::register_shipped_plugins(&mut reg).unwrap();
        let mut cx = EntityContext::deterministic();
        let mut ids = OsUuids;
        let (world, _) = fio_world::load::load_map(&doc, &reg, &mut cx, &mut ids, || {
            "1970-01-01T00:00:00".into()
        })
        .unwrap();
        let meshes = MeshWorld::from_curves(&world, 256.0);
        let want = want.as_array().unwrap();
        assert_eq!(meshes.proxies.len(), want.len(), "{map}: solid curves");
        for (proxy, w) in meshes.proxies.iter().zip(want) {
            let brush = w.get("brush").and_then(Value::as_f64).unwrap() as usize;
            assert_eq!(
                world.brushes.row(proxy.source),
                Some(brush),
                "{map}: which brush"
            );
            let (verts, normals) = (
                w.get("verts").unwrap().as_array().unwrap(),
                w.get("normals").unwrap().as_array().unwrap(),
            );
            assert_eq!(
                proxy.triangles.len(),
                verts.len(),
                "{map} brush {brush}: triangles"
            );
            for (i, (tri, n)) in proxy.triangles.iter().enumerate() {
                let tv = verts[i].as_array().unwrap();
                for k in 0..3 {
                    assert_eq!(
                        tri[k].map(f64::to_bits),
                        row(&tv[k]),
                        "{map} brush {brush} triangle {i} vertex {k}: {:?}",
                        tri[k]
                    );
                }
                assert_eq!(
                    n.map(f64::to_bits),
                    row(&normals[i]),
                    "{map} brush {brush} triangle {i} normal: {n:?}"
                );
            }
            curves += 1;
        }
    }
    assert!(
        curves >= 2,
        "the fixture holds Portal_Test's two solid curves"
    );
}
