//! The solid scenery models' collision proxies against Python's.
//!
//! Replays `tests/diff/fixtures/scenery/*.json` (`diff/python/emit_scenery_fixtures.py`):
//! for each map, `fio_sim::model_collision::scenery` must give the proxies
//! `LogicCollision.build_model_collision_brushes` gave at Play start that
//! are not bodies, in order, for the same things: each box's
//! `world_bounds` and `brush_aabb_bounds` bit for bit, each mesh's
//! triangles (corners and normals, hashed) and bounds bit for bit. On a
//! Big World map ([`DEFERRED`]) only the models Python built at start.

use fio_diff::{load_world, workspace_root};
use fio_geometry::GeoCache;
use fio_json::Value;
use fio_physics::grid::{scenery_index, Collider};
use fio_physics::mesh::MeshProxy;
use fio_sim::assets::Assets;
use fio_sim::model_collision::{scenery, ModelCollision};
use fio_sim::obj_bounds::ModelBounds;
use fio_sim::sha256::sha256_hex;
use fio_world::spatial::CELL_SIZE;

/// Maps whose far models Big World defers at Play start (built as their
/// cells come in; not ported): only the proxies Python built are compared.
const DEFERRED: &[&str] = &["maps/Office_1970s.json"];

fn floats(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().flat_map(|x| match x.as_array() {
        Some(a) => a.iter().map(|y| y.as_f64().unwrap()).collect::<Vec<_>>(),
        None => vec![x.as_f64().unwrap()],
    }).collect()
}

#[test]
fn scenery_proxies_are_pythons() {
    let dir = workspace_root().join("tests/diff/fixtures/scenery");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default();
    files.sort();
    if files.is_empty() {
        eprintln!("skipped: no scenery fixtures (run diff/python/emit_scenery_fixtures.py)");
        return;
    }
    let root = workspace_root();
    let mut failures = Vec::new();
    let mut total = 0usize;
    for f in files {
        let doc = fio_json::parse_bytes(&std::fs::read(&f).unwrap()).unwrap();
        let map = doc.get("map").and_then(Value::as_str).unwrap().to_string();
        let world = load_world(&root.join(&map)).unwrap();
        let mut assets = Assets::new(&root);
        let mut bounds = ModelBounds::default();
        let mut models = ModelCollision::default();
        let solver = GeoCache::new();
        let got = scenery(&world, &mut assets, &mut bounds, &mut models, &solver, CELL_SIZE);
        let want = doc.get("proxies").and_then(Value::as_array).unwrap();
        total += want.len();
        // Every Rust proxy: its thing's row and what it is.
        let mut boxes = got.boxes.iter().peekable();
        let mut meshes = got.meshes.iter().peekable();
        let mut ours: Vec<(usize, Option<&Collider>, Option<&MeshProxy>)> = Vec::new();
        for (i, &h) in got.things.iter().enumerate() {
            let row = world.things.row(h).unwrap();
            if boxes.peek().is_some_and(|c| scenery_index(c.handle) == Some(i)) {
                ours.push((row, boxes.next(), None));
            } else if meshes.peek().is_some_and(|m| scenery_index(m.source) == Some(i)) {
                ours.push((row, None, meshes.next()));
            } else {
                failures.push(format!("{map} proxy {i}: neither a box nor a mesh"));
            }
        }
        if DEFERRED.contains(&map.as_str()) {
            // Big World defers the far models' collision at Play start
            // (`on_play_prepare`, not ported): only those Python built.
            let built: std::collections::HashSet<usize> =
                want.iter().map(|w| w.get("thing").and_then(Value::as_f64).unwrap() as usize).collect();
            ours.retain(|(row, _, _)| built.contains(row));
        }
        if ours.len() != want.len() {
            failures.push(format!("{map}: {} proxies, Python {}", ours.len(), want.len()));
            continue;
        }
        for (i, w) in want.iter().enumerate() {
            let (thing, boxed, mesh) = ours[i];
            let want_thing = w.get("thing").and_then(Value::as_f64).unwrap() as usize;
            if thing != want_thing {
                failures.push(format!("{map} proxy {i}: thing {thing}, Python {want_thing}"));
                break;
            }
            let wb = floats(w.get("bounds").unwrap());
            match w.get("mode").and_then(Value::as_str).unwrap() {
                "aabb" => {
                    let Some(c) = boxed else {
                        failures.push(format!("{map} proxy {i}: not a box"));
                        break;
                    };
                    let wa = floats(w.get("aabb").unwrap());
                    if c.bounds.to_vec() != wb || c.aabb.to_vec() != wa {
                        failures.push(format!(
                            "{map} proxy {i} (thing {thing}): bounds {:?} aabb {:?}, Python {wb:?} {wa:?}",
                            c.bounds, c.aabb
                        ));
                    }
                }
                _ => {
                    let Some(m) = mesh else {
                        failures.push(format!("{map} proxy {i}: not a mesh"));
                        break;
                    };
                    let mut b = Vec::with_capacity(m.triangles.len() * 96);
                    for (c, _) in &m.triangles {
                        for v in c {
                            for x in v {
                                b.extend_from_slice(&x.to_le_bytes());
                            }
                        }
                    }
                    for (_, n) in &m.triangles {
                        for x in n {
                            b.extend_from_slice(&x.to_le_bytes());
                        }
                    }
                    let n = w.get("n").and_then(Value::as_f64).unwrap() as usize;
                    let sha = w.get("sha").and_then(Value::as_str).unwrap();
                    let gb: Vec<f64> = m.bounds.0.iter().chain(m.bounds.1.iter()).copied().collect();
                    if m.triangles.len() != n || sha256_hex(&b) != sha || gb != wb {
                        failures.push(format!(
                            "{map} proxy {i} (thing {thing}): {} triangles, bounds {gb:?}; Python {n}, {wb:?}{}",
                            m.triangles.len(),
                            if sha256_hex(&b) != sha { " (triangles differ)" } else { "" }
                        ));
                    }
                }
            }
        }
        eprintln!("{map}: {} proxies", want.len());
    }
    eprintln!("{total} proxies compared");
    assert!(failures.is_empty(), "{} differ:\n{}", failures.len(), failures[..failures.len().min(40)].join("\n"));
}
