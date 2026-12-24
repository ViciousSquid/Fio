//! Collision meshes against the Python reference, model by model: every
//! shipped model's collision geometry as Python reads, simplifies, places
//! and saves it.
//!
//! `diff/python/emit_collision_fixtures.py` writes
//! `tests/diff/fixtures/collision/models.json`. For each model under
//! `assets/models/` (loose or in a `.fiopak`): the file's mesh
//! (`fio_physics::model_mesh`), `simple_collision` (source, candidate:
//! arrays, boxes, buried share, pieces, feature edges;
//! `fio_physics::collision_simplify` / `collision_file`), the placed mesh
//! at two Prop transforms of the model's own triangles and of the
//! candidate (`PlacedMesh`), the candidate's pieces as hulls
//! (`pieces_mesh`) and the text `save_pieces` writes for them. Arrays are
//! compared by SHA-256 of their little-endian bytes, so every value is
//! bit-exact. The collision files shipped beside models are read, made
//! into piece brushes at three Props and taken back: the brushes exactly,
//! the pieces taken back within 1e-9 (`to_model` inverts the basis by
//! cofactors, Python by LAPACK).

use fio_json::Value;
use fio_physics::collision_file::{self as cf, PropFrame};
use fio_physics::collision_simplify::{SimpleMesh, V3};
use fio_physics::model_mesh::{self, PlacedMesh};
use fio_sim::assets::Assets;
use fio_sim::sha256::sha256_hex;

fn f8(values: impl IntoIterator<Item = f64>) -> String {
    let mut b = Vec::new();
    for v in values {
        b.extend_from_slice(&v.to_le_bytes());
    }
    sha256_hex(&b)
}

fn i8(values: impl IntoIterator<Item = i64>) -> String {
    let mut b = Vec::new();
    for v in values {
        b.extend_from_slice(&v.to_le_bytes());
    }
    sha256_hex(&b)
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn n(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN)
}

fn v3(v: &Value) -> V3 {
    let a = v.as_array().unwrap();
    [a[0].as_f64().unwrap(), a[1].as_f64().unwrap(), a[2].as_f64().unwrap()]
}

fn points(v: &Value) -> Vec<Vec<V3>> {
    v.as_array().unwrap().iter().map(|p| p.as_array().unwrap().iter().map(v3).collect()).collect()
}

/// `simple_record(mesh)`'s differences from the fixture's.
fn check_simple(m: &SimpleMesh, want: &Value, what: &str, bad: &mut Vec<String>) {
    let mut d = |k: &str, ok: bool| {
        if !ok {
            bad.push(format!("{what}.{k}"));
        }
    };
    d("nv", m.vertices.len() as f64 == n(want, "nv"));
    d("nt", m.triangles.len() as f64 == n(want, "nt"));
    d("v", f8(m.vertices.iter().flatten().copied()) == s(want, "v"));
    d("t", i8(m.triangles.iter().flatten().map(|&i| i as i64)) == s(want, "t"));
    d("boxes", m.boxes as f64 == n(want, "boxes"));
    d("buried", m.buried == n(want, "buried"));
    let counts: Vec<f64> = m.pieces.iter().map(|p| p.len() as f64).collect();
    let want_counts: Vec<f64> = want.get("pieces").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
    d("pieces", counts == want_counts);
    d("p", f8(m.pieces.iter().flatten().flatten().copied()) == s(want, "p"));
    if let Some(fe) = want.get("fe").and_then(Value::as_str) {
        d("fe", i8(m.feature_edges(0.999).iter().flatten().map(|&i| i as i64)) == fe);
    }
}

fn check_placed(got: Option<PlacedMesh>, want: &Value, what: &str, bad: &mut Vec<String>) {
    match (got, want.is_null()) {
        (None, true) => {}
        (Some(p), false) => {
            if p.len() as f64 != n(want, "n") {
                bad.push(format!("{what}.n {} != {}", p.len(), n(want, "n")));
            }
            if f8(p.corners.iter().flatten().flatten().copied()) != s(want, "c") {
                bad.push(format!("{what}.c"));
            }
            if f8(p.normals.iter().flatten().copied()) != s(want, "nrm") {
                bad.push(format!("{what}.nrm"));
            }
            let (lo, hi) = p.bounds();
            let b = want.get("bounds").unwrap().as_array().unwrap();
            if lo != v3(&b[0]) || hi != v3(&b[1]) {
                bad.push(format!("{what}.bounds"));
            }
        }
        (got, _) => bad.push(format!("{what}: placed {} vs Python {}", got.is_some(), !want.is_null())),
    }
}

/// The same JSON, numbers within `tol` (relative, from 1).
fn close_json(a: &Value, b: &Value, tol: f64) -> bool {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|((ka, va), (kb, vb))| ka == kb && close_json(va, vb, tol))
        }
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| close_json(p, q, tol)),
        (Value::Float(_) | Value::Int(_), Value::Float(_) | Value::Int(_)) => {
            let (p, q) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            (p - q).abs() <= tol * (1.0 + q.abs())
        }
        _ => a == b,
    }
}

/// `(pos, rotation, scale)` -> the Prop's frame.
fn frame_of(t: &Value, id: &str) -> PropFrame {
    let a = t.as_array().unwrap();
    let mut props = fio_json::Map::new();
    props.insert("rotation", a[1].clone());
    props.insert("scale", a[2].clone());
    props.insert("id", Value::Str(id.into()));
    PropFrame::of(v3(&a[0]), &props)
}

#[test]
fn collision_meshes_match_python() {
    let root = fio_diff::workspace_root();
    let path = fio_diff::workspace_root().join("tests/diff/fixtures/collision/models.json");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("skipped: no fixture (run diff/python/emit_collision_fixtures.py)");
        return;
    };
    let doc = fio_json::parse_bytes(&bytes).unwrap();
    let transforms = doc.get("transforms").unwrap().as_array().unwrap().clone();
    let frames: Vec<PropFrame> = transforms.iter().map(|t| frame_of(t, "")).collect();
    let mut assets = Assets::new(&root);
    let models = doc.get("models").unwrap().as_array().unwrap();
    // Read in turn, compared on every core.
    let jobs: Vec<(Value, Option<Vec<u8>>, Option<Vec<u8>>)> = models
        .iter()
        .map(|m| {
            let rel = s(m, "path");
            let full = format!("assets/models/{rel}");
            let data = assets.bytes(&full);
            let coll = assets.bytes(&cf::collision_path_of(&full));
            (m.clone(), data, coll)
        })
        .collect();
    let failures: Vec<String> = fio_par::map_owned(jobs, 1, |(want, data, coll)| {
        let rel = s(&want, "path");
        let mut bad = Vec::new();
        let mesh = data.and_then(|d| model_mesh::model_mesh(&rel, &d));
        match (&mesh, want.get("mesh").filter(|v| !v.is_null())) {
            (None, None) => {}
            (Some(m), Some(w)) => {
                if m.vertices.len() as f64 != n(w, "nv") || m.triangles.len() as f64 != n(w, "nt") {
                    bad.push(format!("mesh size {} {} vs {} {}", m.vertices.len(), m.triangles.len(), n(w, "nv"), n(w, "nt")));
                }
                if f8(m.vertices.iter().flatten().copied()) != s(w, "v") {
                    bad.push("mesh.v".into());
                }
                if i8(m.triangles.iter().flatten().copied()) != s(w, "t") {
                    bad.push("mesh.t".into());
                }
            }
            (got, _) => bad.push(format!("mesh read {} vs Python {}", got.is_some(), !want.get("mesh").unwrap().is_null())),
        }
        let pieces = coll.and_then(|c| cf::parse_pieces(&c).ok().flatten());
        let simple = model_mesh::simple_collision(pieces.as_deref(), mesh.as_ref());
        if simple.source.as_str() != s(&want, "source") {
            bad.push(format!("source {} vs {}", simple.source.as_str(), s(&want, "source")));
        }
        if simple.mesh.is_some() != want.get("used").is_some_and(Value::truthy) {
            bad.push("used".into());
        }
        match (&simple.candidate, want.get("cand").filter(|v| !v.is_null())) {
            (None, None) => {}
            (Some(c), Some(w)) => check_simple(c, w, "cand", &mut bad),
            (got, _) => bad.push(format!("candidate {} vs Python", got.is_some())),
        }
        if let Some(m) = &mesh {
            let placed = want.get("placed").unwrap().as_array().unwrap();
            for (k, fr) in frames.iter().enumerate() {
                check_placed(PlacedMesh::of_model(m, fr.pos, &fr.basis), &placed[k], &format!("placed[{k}]"), &mut bad);
            }
        }
        if let Some(c) = &simple.candidate {
            let placed = want.get("placed_simple").unwrap().as_array().unwrap();
            for (k, fr) in frames.iter().enumerate() {
                check_placed(PlacedMesh::place(&c.vertices, &c.triangles, fr.pos, &fr.basis), &placed[k], &format!("placed_simple[{k}]"), &mut bad);
            }
            if !c.pieces.is_empty() {
                match (cf::pieces_mesh(&c.pieces), want.get("hull").filter(|v| !v.is_null())) {
                    (Some(h), Some(w)) => check_simple(&h, w, "hull", &mut bad),
                    (None, None) => {}
                    _ => bad.push("hull".into()),
                }
                let name = rel.rsplit('/').next().unwrap_or(&rel);
                if sha256_hex(cf::pieces_text(name, &c.pieces).as_bytes()) != s(&want, "saved") {
                    bad.push("saved".into());
                }
            }
        }
        if bad.is_empty() {
            String::new()
        } else {
            format!("{rel}: {}", bad.join(", "))
        }
    })
    .into_iter()
    .filter(|f| !f.is_empty())
    .collect();
    let mut failures = failures;
    // The collision files beside models, as brushes and back.
    let solver = fio_geometry::brush::Solve;
    let mut inexact = 0;
    for want in doc.get("files").unwrap().as_array().unwrap() {
        let model = s(want, "model");
        let full = format!("assets/models/{model}");
        let cpath = cf::collision_path_of(&full);
        if cpath != s(want, "collision_path") {
            failures.push(format!("{model}: collision path {cpath}"));
        }
        let pieces = assets.bytes(&cpath).and_then(|c| cf::parse_pieces(&c).ok().flatten());
        let want_pieces = want.get("pieces").filter(|v| !v.is_null()).map(points);
        if pieces != want_pieces {
            failures.push(format!("{model}: pieces read"));
            continue;
        }
        let Some(pieces) = pieces else { continue };
        let mesh = cf::pieces_mesh(&pieces).unwrap();
        let wm = want.get("mesh").unwrap();
        let tris: Vec<[usize; 3]> = wm.get("t").unwrap().as_array().unwrap().iter().map(|t| v3(t).map(|v| v as usize)).collect();
        let vs: Vec<V3> = wm.get("v").unwrap().as_array().unwrap().iter().map(v3).collect();
        if mesh.vertices != vs || mesh.triangles != tris || mesh.pieces != points(wm.get("pieces").unwrap()) {
            failures.push(format!("{model}: pieces mesh"));
        }
        for prop in want.get("props").unwrap().as_array().unwrap() {
            let id = s(prop, "id");
            let t = Value::Array(vec![prop.get("pos").unwrap().clone(), prop.get("rotation").unwrap().clone(), prop.get("scale").unwrap().clone()]);
            let frame = frame_of(&t, &id);
            let wb = prop.get("brushes").unwrap().as_array().unwrap();
            let mut brushes = Vec::new();
            for (k, piece) in pieces.iter().enumerate() {
                let world = frame.to_world(piece);
                let b = cf::piece_brush(&world, &frame.id, Some(&format!("chair collision {}", k + 1)));
                let got = b.as_ref().map(|b| {
                    let mut m = b.clone();
                    m.retain(|k, _| !k.starts_with('_'));
                    Value::Object(m)
                });
                // A brush rebuilt from a turned Prop's hull (planes, not a
                // box) within 1e-9: fio-geometry's hull corners are a few
                // ulps from Python's (its plane-intersection solve); exact
                // otherwise.
                let exact = got.as_ref().map(fio_json::dumps_compact) == (!wb[k].is_null()).then(|| fio_json::dumps_compact(&wb[k]));
                let rebuilt = got.as_ref().is_some_and(|g| g.get("geometry").is_some());
                if !exact && !(rebuilt && got.as_ref().is_some_and(|g| close_json(g, &wb[k], 1e-9))) {
                    failures.push(format!("{model} at {id}: brush {k}"));
                }
                if !exact {
                    inexact += 1;
                }
                brushes.extend(b);
            }
            let refs: Vec<&fio_json::Map> = brushes.iter().collect();
            let back = cf::brushes_to_pieces(&refs, &frame, &solver);
            let want_back = points(prop.get("back").unwrap());
            let close = back.len() == want_back.len()
                && back.iter().zip(&want_back).all(|(a, b)| {
                    a.len() == b.len() && a.iter().zip(b).all(|(p, q)| (0..3).all(|k| (p[k] - q[k]).abs() <= 1e-9 * (1.0 + q[k].abs())))
                });
            if !close {
                failures.push(format!("{model} at {id}: pieces taken back"));
            }
        }
    }
    eprintln!(
        "{} models, {} collision files ({inexact} turned piece brushes within 1e-9, not exact)",
        models.len(),
        doc.get("files").unwrap().as_array().unwrap().len()
    );
    for f in failures.iter().take(40) {
        eprintln!("{f}");
    }
    assert!(failures.is_empty(), "{} differences", failures.len());
}
