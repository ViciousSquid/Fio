//! Shared test helpers: the Python suite's `tests/helpers/worlds.py`
//! factories, a deterministic PRNG, and comparison helpers.
#![allow(dead_code)]

use fio_geometry::planes::FACE_TAGS;
use fio_geometry::*;
use fio_json::{Map, Value};
use fio_math::DVec3;

pub fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

pub fn fl3(p: DVec3) -> Value {
    Value::Array(vec![Value::Float(p.x), Value::Float(p.y), Value::Float(p.z)])
}

/// `worlds.box_brush(name, pos, size, **props)`.
pub fn box_brush(name: &str, pos: DVec3, size: DVec3) -> Map {
    let mut b = Map::new();
    b.insert("id", Value::Str(format!("id-{name}")));
    b.insert("name", Value::Str(name.into()));
    b.insert("pos", fl3(pos));
    b.insert("size", fl3(size));
    let mut t = Map::new();
    for tag in FACE_TAGS {
        t.insert(tag, Value::Str("Dev/512.jpg".into()));
    }
    b.insert("textures", Value::Object(t));
    b
}

pub fn box_brush_with(name: &str, pos: DVec3, size: DVec3, props: &[(&str, Value)]) -> Map {
    let mut b = box_brush(name, pos, size);
    for (k, val) in props {
        b.insert(*k, val.clone());
    }
    b
}

/// `worlds.angled_brush(name, pos, size, clip_normal)`: a box clipped once
/// through a point a quarter of the way out from its centre.
pub fn angled_brush(name: &str, pos: DVec3, size: DVec3, clip_normal: DVec3) -> Map {
    angled_brush_with(name, pos, size, clip_normal, &[])
}

pub fn angled_brush_with(name: &str, pos: DVec3, size: DVec3, clip_normal: DVec3, props: &[(&str, Value)]) -> Map {
    let mut b = box_brush_with(name, pos, size, props);
    let n = clip_normal / clip_normal.length();
    let quarter = pos + n * (size.min_element() * 0.25);
    let d = kernel::dot(n, quarter);
    assert!(clip_brush(&mut b, n, d, false, None, None), "fixture clip did not cut {name}");
    b
}

pub fn default_angled(name: &str) -> Map {
    angled_brush(name, DVec3::ZERO, DVec3::splat(64.0), v(1.0, 1.0, 0.0))
}

/// `worlds.corners_of(pos, size)`.
pub fn corners_of(pos: DVec3, size: DVec3) -> Vec<DVec3> {
    let h = size * 0.5;
    let mut out = Vec::new();
    for sx in [-1.0, 1.0] {
        for sy in [-1.0, 1.0] {
            for sz in [-1.0, 1.0] {
                out.push(v(pos.x + sx * h.x, pos.y + sy * h.y, pos.z + sz * h.z));
            }
        }
    }
    out
}

/// `worlds.tetrahedron_planes(scale)`.
pub fn tetrahedron_planes(s: f64) -> Vec<Map> {
    vec![
        make_plane(v(-1.0, 0.0, 0.0), DVec3::ZERO, None, None, None),
        make_plane(v(0.0, -1.0, 0.0), DVec3::ZERO, None, None, None),
        make_plane(v(0.0, 0.0, -1.0), DVec3::ZERO, None, None, None),
        make_plane(v(1.0, 1.0, 1.0), v(s, 0.0, 0.0), None, None, None),
    ]
}

pub fn bp(pos: DVec3, size: DVec3) -> Vec<Map> {
    box_planes(pos, size, None, None)
}

pub fn unit(n: DVec3) -> DVec3 {
    n / n.length()
}

/// The geometry planes of a brush.
pub fn planes(b: &Map) -> Vec<Map> {
    brush::planes_of(b)
}

pub fn convex(b: &Map) -> std::sync::Arc<ConvexGeometry> {
    get_convex(b, &Solve).expect("brush has geometry")
}

pub fn pos(b: &Map) -> DVec3 {
    fio_geometry::py::vec3(b.get("pos").unwrap()).unwrap()
}

pub fn size(b: &Map) -> DVec3 {
    fio_geometry::py::vec3(b.get("size").unwrap()).unwrap()
}

pub fn approx(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

/// pytest.approx default: rel 1e-6 or abs 1e-12.
pub fn papprox(a: f64, b: f64) -> bool {
    (a - b).abs() <= (1e-6 * b.abs()).max(1e-12)
}

pub fn vapprox(a: DVec3, b: DVec3, tol: f64) -> bool {
    (a - b).abs().max_element() <= tol
}

/// Corners sorted lexicographically after rounding to `nd` decimals.
pub fn sorted_rounded(verts: &[DVec3], nd: usize) -> Vec<[f64; 3]> {
    let mut out: Vec<[f64; 3]> =
        verts.iter().map(|p| [py::py_round(p.x, nd), py::py_round(p.y, nd), py::py_round(p.z, nd)]).collect();
    out.sort_by(|a, b| a.partial_cmp(b).unwrap());
    out
}

/// `np.sort(points, axis=0)`: each coordinate column sorted on its own.
pub fn column_sorted(verts: &[DVec3]) -> Vec<[f64; 3]> {
    let mut cols: [Vec<f64>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for p in verts {
        for k in 0..3 {
            cols[k].push(p[k]);
        }
    }
    for c in &mut cols {
        c.sort_by(|a, b| a.partial_cmp(b).unwrap());
    }
    (0..verts.len()).map(|i| [cols[0][i], cols[1][i], cols[2][i]]).collect()
}

/// `np.argmax`: the first maximum.
pub fn argmax(xs: &[f64]) -> usize {
    let mut best = 0;
    for (i, x) in xs.iter().enumerate() {
        if *x > xs[best] {
            best = i;
        }
    }
    best
}

/// Euler characteristic V - E + F.
pub fn euler(c: &ConvexGeometry) -> i64 {
    c.verts().len() as i64 - c.edges().len() as i64 + c.face_count() as i64
}

/// Worst `n . p - d` of any corner against any plane (raw arrays).
pub fn worst_outside(c: &ConvexGeometry) -> f64 {
    let mut worst = f64::NEG_INFINITY;
    for p in c.verts() {
        for (n, d) in c.normals.iter().zip(&c.offsets) {
            worst = worst.max(kernel::dot(*n, *p) - d);
        }
    }
    worst
}

/// Deterministic PRNG (SplitMix64) with uniform and normal draws.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in [0, 1).
    pub fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn uniform(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f64()
    }
    pub fn int(&mut self, lo: i64, hi_excl: i64) -> i64 {
        lo + (self.next_u64() % (hi_excl - lo) as u64) as i64
    }
    /// Standard normal (Box-Muller).
    pub fn normal(&mut self) -> f64 {
        let u1 = self.f64().max(1e-300);
        let u2 = self.f64();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
    pub fn normal3(&mut self) -> DVec3 {
        v(self.normal(), self.normal(), self.normal())
    }
}

pub fn repo_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// Every shipped map as `(file name, document)`.
pub fn shipped_maps() -> Vec<(String, Map)> {
    let dir = repo_root().join("maps");
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let value = fio_json::parse_bytes(&bytes).unwrap();
        if let Value::Object(m) = value {
            out.push((path.file_name().unwrap().to_string_lossy().to_string(), m));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub fn brushes_of(level: &Map) -> Vec<Map> {
    level.get("brushes").and_then(Value::as_array).map(|a| a.iter().filter_map(|b| b.as_object().cloned()).collect()).unwrap_or_default()
}
