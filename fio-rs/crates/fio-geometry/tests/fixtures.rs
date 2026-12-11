//! Differential test against fixtures written by the Python engine
//! (`fio-rs/diff/python/test_emit_geometry_fixtures.py`). Skips when
//! `fio-rs/diff/fixtures/geometry/` does not exist.
//!
//! Comparison rules:
//! * topology (face plane indices, ring indices, edges, validity, list and
//!   key structure) must match **exactly**;
//! * floats must agree to `|a - b| <= TOL * max(1, |b|)` with `TOL = 1e-9`
//!   (NumPy's BLAS-backed dot products may sum or fuse differently from
//!   the sequential `a0*b0 + a1*b1 + a2*b2` used here). The number of
//!   bit-identical floats is reported, so drift is visible even when within
//!   tolerance.

mod common;

use fio_geometry::*;
use fio_json::{Map, Value};
use fio_math::DVec3;

const TOL: f64 = 1e-9;

#[derive(Default)]
struct Tally {
    floats: usize,
    exact: usize,
    worst: f64,
    failures: Vec<String>,
}

impl Tally {
    fn num(&mut self, what: &str, got: f64, want: f64) {
        self.floats += 1;
        if got.to_bits() == want.to_bits() || (got == want) {
            self.exact += 1;
            return;
        }
        let err = (got - want).abs() / want.abs().max(1.0);
        if err > self.worst {
            self.worst = err;
        }
        if !(err <= TOL) && self.failures.len() < 40 {
            self.failures.push(format!("{what}: rust {got:?} python {want:?}"));
        }
    }
    fn fail(&mut self, msg: String) {
        if self.failures.len() < 40 {
            self.failures.push(msg);
        }
    }
    /// Structural comparison of JSON values, floats within tolerance.
    fn value(&mut self, what: &str, got: &Value, want: &Value) {
        match (got, want) {
            (Value::Float(_) | Value::Int(_), Value::Float(_) | Value::Int(_))
                if matches!(got, Value::Float(_)) || matches!(want, Value::Float(_)) =>
            {
                self.num(what, py::num(got).unwrap(), py::num(want).unwrap())
            }
            (Value::Array(a), Value::Array(b)) => {
                if a.len() != b.len() {
                    return self.fail(format!("{what}: length {} vs {}", a.len(), b.len()));
                }
                for (i, (x, y)) in a.iter().zip(b).enumerate() {
                    self.value(&format!("{what}[{i}]"), x, y);
                }
            }
            (Value::Object(a), Value::Object(b)) => {
                let ka: Vec<_> = a.keys().collect();
                let kb: Vec<_> = b.keys().collect();
                if ka != kb {
                    return self.fail(format!("{what}: keys {ka:?} vs {kb:?}"));
                }
                for (k, x) in a.iter() {
                    self.value(&format!("{what}.{k}"), x, b.get(k).unwrap());
                }
            }
            _ => {
                if got != want {
                    self.fail(format!("{what}: {got:?} vs {want:?}"));
                }
            }
        }
    }
    fn vec(&mut self, what: &str, got: DVec3, want: &Value) {
        let w = py::vec3(want).unwrap();
        for k in 0..3 {
            self.num(what, got[k], w[k]);
        }
    }
}

fn plane_list(v: &Value) -> Vec<Map> {
    v.as_array().unwrap().iter().map(|p| p.as_object().cloned().unwrap()).collect()
}

fn planes_value(ps: &[Map]) -> Value {
    Value::Array(ps.iter().cloned().map(Value::Object).collect())
}

fn ints(v: &Value) -> Vec<i64> {
    v.as_array().unwrap().iter().map(|x| x.as_i64().unwrap()).collect()
}

fn check_case(t: &mut Tally, case: &Map) {
    let name = case.get("name").and_then(Value::as_str).unwrap_or("?").to_string();
    let planes = plane_list(case.get("planes").unwrap());
    let c = ConvexGeometry::from_planes(&planes);

    // compute_windings
    let want_verts = case.get("verts").unwrap().as_array().unwrap();
    if want_verts.len() != c.verts().len() {
        return t.fail(format!("{name}: {} corners vs {}", c.verts().len(), want_verts.len()));
    }
    for (i, (g, w)) in c.verts().iter().zip(want_verts).enumerate() {
        t.vec(&format!("{name} vert {i}"), *g, w);
    }
    let want_faces = case.get("faces").unwrap().as_array().unwrap();
    if want_faces.len() != c.face_count() {
        return t.fail(format!("{name}: {} faces vs {}", c.face_count(), want_faces.len()));
    }
    for (f, w) in c.faces().zip(want_faces) {
        if f.plane as i64 != w.get("plane").unwrap().as_i64().unwrap() {
            t.fail(format!("{name}: face {} plane", f.index));
        }
        let idx: Vec<i64> = f.indices.iter().map(|&i| i as i64).collect();
        if idx != ints(w.get("indices").unwrap()) {
            t.fail(format!("{name}: face {} ring {idx:?} vs {:?}", f.index, ints(w.get("indices").unwrap())));
        }
        t.vec(&format!("{name} face {} normal", f.index), f.normal, w.get("normal").unwrap());
    }

    // ConvexGeometry
    if c.is_valid() != (case.get("is_valid") == Some(&Value::Bool(true))) {
        t.fail(format!("{name}: is_valid"));
    }
    let b = case.get("bounds").unwrap().as_array().unwrap();
    t.vec(&format!("{name} lo"), c.bounds().0, &b[0]);
    t.vec(&format!("{name} hi"), c.bounds().1, &b[1]);
    for (k, w) in c.shape_box().iter().zip(case.get("shape_box").unwrap().as_array().unwrap()) {
        t.num(&format!("{name} shape_box"), *k, py::num(w).unwrap());
    }
    let edges: Vec<Value> = c.edges().iter().map(|(a, b)| Value::Array(vec![Value::Int(*a as i64), Value::Int(*b as i64)])).collect();
    t.value(&format!("{name} edges"), &Value::Array(edges), case.get("edges").unwrap());
    let sil = case.get("silhouettes").unwrap().as_object().unwrap();
    for (key, want) in sil.iter() {
        let axes: Vec<usize> = key.split(',').map(|s| s.parse().unwrap()).collect();
        let got: Vec<Value> = c.silhouette(axes[0], axes[1]).into_iter().map(|(x, y)| Value::Array(vec![Value::Float(x), Value::Float(y)])).collect();
        t.value(&format!("{name} silhouette {key}"), &Value::Array(got), want);
    }
    let cp: Vec<Value> = c.collision_shape().planes.iter().map(|p| Value::Array(p.iter().map(|x| Value::Float(*x)).collect())).collect();
    t.value(&format!("{name} collision planes"), &Value::Array(cp), case.get("collision_planes").unwrap());

    // face_uv_projection
    for (f, w) in c.faces().zip(case.get("uv").unwrap().as_array().unwrap()) {
        let pr = face_uv_projection_of(&c, f.index);
        let mut got = Map::new();
        got.insert("us", Value::Array(pr.us.iter().map(|x| Value::Float(*x)).collect()));
        got.insert("vs", Value::Array(pr.vs.iter().map(|x| Value::Float(*x)).collect()));
        got.insert("u0", Value::Float(pr.u0));
        got.insert("eu", Value::Float(pr.eu));
        got.insert("v0", Value::Float(pr.v0));
        got.insert("ev", Value::Float(pr.ev));
        t.value(&format!("{name} uv {}", f.index), &Value::Object(got), w);
    }

    // clip_planes
    for (k, clip) in case.get("clips").unwrap().as_array().unwrap().iter().enumerate() {
        let n = py::vec3(clip.get("normal").unwrap()).unwrap();
        let d = py::num(clip.get("d").unwrap()).unwrap();
        let keep = clip.get("keep_positive") == Some(&Value::Bool(true));
        let result = clip_planes(&planes, n, d, keep, None, None, None);
        t.value(&format!("{name} clip {k} planes"), &planes_value(&result), clip.get("planes").unwrap());
        let cc = ConvexGeometry::from_planes(&result);
        let verts: Vec<Value> = cc.verts().iter().map(|p| py::vval(*p)).collect();
        t.value(&format!("{name} clip {k} verts"), &Value::Array(verts), clip.get("verts").unwrap());
        let faces: Vec<Value> = cc
            .faces()
            .map(|f| Value::Array(std::iter::once(f.plane as i64).chain(f.indices.iter().map(|&i| i as i64)).map(Value::Int).collect()))
            .collect();
        t.value(&format!("{name} clip {k} faces"), &Value::Array(faces), clip.get("faces").unwrap());
    }

    // transforms, plane JSON, hull
    t.value(&format!("{name} rotated"), &planes_value(&rotate_planes(&planes, 37.0, DVec3::new(0.3, 1.0, -0.6), DVec3::new(12.0, -4.0, 5.0))), case.get("rotated").unwrap());
    t.value(&format!("{name} scaled"), &planes_value(&scale_planes(&planes, DVec3::new(3.0, 0.5, 1.25), DVec3::new(10.0, 0.0, -4.0))), case.get("scaled").unwrap());
    t.value(&format!("{name} translated"), &planes_value(&translate_planes(&planes, DVec3::new(137.5, -42.25, 918.0))), case.get("translated").unwrap());
    let pj: Vec<Map> = planes.iter().map(plane_to_json).collect();
    t.value(&format!("{name} plane_json"), &planes_value(&pj), case.get("plane_json").unwrap());
    if let Some(h) = case.get("hull") {
        t.value(&format!("{name} hull"), &planes_value(&convex_hull_planes(c.verts(), EPS)), h);
    }
}

#[test]
fn python_geometry_fixtures_match() {
    let dir = common::repo_root().join("fio-rs/diff/fixtures/geometry");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("no fixtures at {}; skipping (generate with `pytest fio-rs/diff/python -q`)", dir.display());
        return;
    };
    let mut t = Tally::default();
    let mut cases = 0;
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let doc = fio_json::parse_bytes(&std::fs::read(&path).unwrap()).unwrap();
        for case in doc.get("cases").and_then(Value::as_array).unwrap() {
            check_case(&mut t, case.as_object().unwrap());
            cases += 1;
        }
    }
    eprintln!(
        "geometry fixtures: {cases} cases, {} floats, {} bit-identical, worst relative error {:e}",
        t.floats, t.exact, t.worst
    );
    assert!(t.failures.is_empty(), "{} mismatches:\n{}", t.failures.len(), t.failures.join("\n"));
}
