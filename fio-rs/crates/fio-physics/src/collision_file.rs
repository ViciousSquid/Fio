//! A model's own collision file (`<model>.collision.json`), its pieces as
//! one mesh, and the brushes the pieces are edited as.
//!
//! Python reference: `engine/collision_file.py` (`load_pieces`,
//! `save_pieces`, `hull`, `pieces_mesh`, `prop_transform`, `to_world`,
//! `to_model`, `piece_brush`, `_same_points`, `brush_world_points`,
//! `brushes_to_pieces`, `is_piece`) and `engine/logic_collision.py`
//! (`model_basis`).
//!
//! The pieces are in the model's own space, each the corner points of a
//! convex hull:
//!
//! ```text
//! {"version": 1, "model": "catwalk_straight_160.obj",
//!  "pieces": [{"points": [[x, y, z], ...]}, ...]}
//! ```
//!
//! Finding the file (an asset, loose or in a `.fiopak`) is the caller's
//! (`fio-sim::model_collision`); everything here is pure.
//!
//! Precision: `model_basis` and `to_world` are NumPy matmuls (OpenBLAS'
//! summation, [`crate::rigid::bodies::gemm_row`]). `to_model` inverts the
//! basis by cofactors where Python calls LAPACK (`np.linalg.inv`): within
//! an ulp or two of Python's, not bit-identical (the editor rounds pieces to
//! four decimals when saving them).

use fio_geometry::brush::{get_shape, rebuild_brush_from_points, Solver};
use fio_geometry::convex::ConvexGeometry;
use fio_geometry::kernel::EPS;
use fio_geometry::planes::convex_hull_planes;
use fio_geometry::tool_textures::CLIP;
use fio_json::{Map, Value};
use fio_math::det;
use fio_math::DVec3;

use crate::collision_simplify::{SimpleMesh, V3};
use crate::rigid::bodies::gemm_row;

/// On a piece's brush: the id of the Prop whose collision it is.
pub const PIECE_KEY: &str = "collision_of";
/// The collision file's name after the model's own, without its extension.
pub const SUFFIX: &str = ".collision.json";
pub const VERSION: i64 = 1;
const BOX_FACES: [&str; 6] = ["north", "south", "east", "west", "top", "down"];

pub type Mat3 = [[f64; 3]; 3];

/// `os.path.splitext(path)[0]`.
pub fn strip_extension(path: &str) -> &str {
    let name_at = path.rfind('/').map_or(0, |i| i + 1);
    let name = &path[name_at..];
    let leading = name.len() - name.trim_start_matches('.').len();
    match name[leading..].rfind('.') {
        Some(dot) => &path[..name_at + leading + dot],
        None => path,
    }
}

/// `collision_path(model_path)` given the model's resolved path.
pub fn collision_path_of(resolved_model_path: &str) -> String {
    format!("{}{SUFFIX}", strip_extension(resolved_model_path))
}

/// `np.asarray(value, dtype=float64).reshape(-1, 3)` for the shapes a file
/// holds (a list of points, or a flat list of numbers); `None` where NumPy
/// raises.
fn points_of(value: &Value) -> Option<Vec<V3>> {
    let list = value.as_array()?;
    let number = |v: &Value| match v {
        Value::Int(_) | Value::Float(_) | Value::Bool(_) => fio_geometry::py::py_float(v),
        _ => None,
    };
    let mut flat: Vec<f64> = Vec::new();
    if list.iter().all(|v| v.as_array().is_some()) {
        let width = list.first().map_or(0, |v| v.as_array().unwrap().len());
        for row in list {
            let row = row.as_array()?;
            if row.len() != width {
                return None;
            }
            for v in row {
                flat.push(number(v)?);
            }
        }
    } else {
        for v in list {
            flat.push(number(v)?);
        }
    }
    if flat.len() % 3 != 0 {
        return None;
    }
    Some(flat.chunks(3).map(|c| [c[0], c[1], c[2]]).collect())
}

/// `load_pieces` on the file's bytes: the pieces with at least four finite
/// points, or `None` (none, or the file cannot be read: `Err` with
/// Python's reason).
pub fn parse_pieces(data: &[u8]) -> Result<Option<Vec<Vec<V3>>>, String> {
    let text = std::str::from_utf8(data).map_err(|e| e.to_string())?;
    let record = fio_json::parse(text).map_err(|e| format!("{e:?}"))?;
    let record = record
        .as_object()
        .ok_or("'list' object has no attribute 'get'")?;
    let mut pieces = Vec::new();
    if let Some(list) = record.get("pieces") {
        let list = list.as_array().ok_or("pieces is not a list")?;
        for p in list {
            let points = p
                .as_object()
                .and_then(|o| o.get("points"))
                .ok_or("'points'")?;
            pieces.push(points_of(points).ok_or("could not convert the points")?);
        }
    }
    pieces.retain(|p| p.len() >= 4 && p.iter().flatten().all(|v| v.is_finite()));
    Ok((!pieces.is_empty()).then_some(pieces))
}

/// What `save_pieces` writes: `json.dump(record, indent=1)`, each
/// coordinate rounded to four decimals. `model_name` is the model file's
/// base name.
pub fn pieces_text(model_name: &str, pieces: &[Vec<V3>]) -> String {
    let mut record = Map::new();
    record.insert("version", Value::Int(VERSION));
    record.insert("model", Value::Str(model_name.into()));
    let list = pieces
        .iter()
        .map(|piece| {
            let mut p = Map::new();
            p.insert(
                "points",
                Value::Array(
                    piece
                        .iter()
                        .map(|pt| {
                            Value::Array(
                                pt.iter()
                                    .map(|v| Value::Float(fio_geometry::py::py_round(*v, 4)))
                                    .collect(),
                            )
                        })
                        .collect(),
                ),
            );
            Value::Object(p)
        })
        .collect();
    record.insert("pieces", Value::Array(list));
    fio_json::dumps_indent(&Value::Object(record), 1)
}

fn dv(p: V3) -> DVec3 {
    DVec3::new(p[0], p[1], p[2])
}

fn arr(p: DVec3) -> V3 {
    [p.x, p.y, p.z]
}

/// `hull(points)`: the convex solid around the points, or `None` when they
/// enclose nothing.
pub fn hull(points: &[V3]) -> Option<ConvexGeometry> {
    let pts: Vec<DVec3> = points.iter().map(|&p| dv(p)).collect();
    let planes = convex_hull_planes(&pts, EPS);
    if planes.is_empty() {
        return None;
    }
    let shape = ConvexGeometry::new(planes);
    (shape.is_valid() && shape.verts().len() >= 4).then_some(shape)
}

/// `pieces_mesh(pieces)`: each piece's hull, its faces fanned into
/// triangles wound outward; `None` when no piece encloses anything.
pub fn pieces_mesh(pieces: &[Vec<V3>]) -> Option<SimpleMesh> {
    let mut vertices: Vec<V3> = Vec::new();
    let mut triangles: Vec<[usize; 3]> = Vec::new();
    let mut kept: Vec<Vec<V3>> = Vec::new();
    for piece in pieces {
        let Some(shape) = hull(piece) else { continue };
        let base = vertices.len();
        let verts: Vec<V3> = shape.verts().iter().map(|&v| arr(v)).collect();
        // `verts.mean(axis=0)`: a running sum down the rows, then divided.
        let mut centre = [0.0; 3];
        for v in &verts {
            for k in 0..3 {
                centre[k] += v[k];
            }
        }
        let count = verts.len() as f64;
        let centre = centre.map(|c| c / count);
        for face in shape.faces() {
            let ring = face.indices;
            for k in 1..ring.len().saturating_sub(1) {
                let mut tri = [ring[0] as usize, ring[k] as usize, ring[k + 1] as usize];
                let (a, b, c) = (verts[tri[0]], verts[tri[1]], verts[tri[2]]);
                let n = crate::collision_simplify::cross(
                    [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                    [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
                );
                let out = [a[0] - centre[0], a[1] - centre[1], a[2] - centre[2]];
                if n[0] * out[0] + n[1] * out[1] + n[2] * out[2] < 0.0 {
                    tri = [tri[0], tri[2], tri[1]];
                }
                triangles.push([base + tri[0], base + tri[1], base + tri[2]]);
            }
        }
        vertices.extend_from_slice(&verts);
        kept.push(verts);
    }
    if kept.is_empty() {
        return None;
    }
    Some(SimpleMesh {
        vertices,
        triangles,
        boxes: 0,
        pieces: kept,
        buried: 0.0,
    })
}

// -- the Prop's transform -------------------------------------------------------

/// `A @ B` of two 3x3 matrices, as NumPy (OpenBLAS) sums each entry.
pub fn matmul3(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = gemm_row(a[i], [b[0][j], b[1][j], b[2][j]], false, 3);
        }
    }
    out
}

/// `model_basis(rotation, scale)`: `Ry(yaw) @ Rx(pitch) @ Rz(roll) @
/// diag(scale)`, the renderer's own model transform. `rotation` is
/// `[pitch, yaw, roll]` in degrees (`None`: unturned, as Python's
/// conversion failing).
pub fn model_basis(rotation: Option<[f64; 3]>, scale: [f64; 3]) -> Mat3 {
    let [pitch, yaw, roll] = rotation.unwrap_or([0.0; 3]).map(f64::to_radians);
    let (cy, sy) = (det::cos(yaw), det::sin(yaw));
    let (cp, sp) = (det::cos(pitch), det::sin(pitch));
    let (cr, sr) = (det::cos(roll), det::sin(roll));
    let ry = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
    let rx = [[1.0, 0.0, 0.0], [0.0, cp, -sp], [0.0, sp, cp]];
    let rz = [[cr, -sr, 0.0], [sr, cr, 0.0], [0.0, 0.0, 1.0]];
    let s = [
        [scale[0], 0.0, 0.0],
        [0.0, scale[1], 0.0],
        [0.0, 0.0, scale[2]],
    ];
    matmul3(&matmul3(&matmul3(&ry, &rx), &rz), &s)
}

/// `points @ basis.T + pos` for `points.len()` rows.
pub fn place(points: &[V3], basis: &Mat3, pos: V3) -> Vec<V3> {
    let m = points.len();
    points
        .iter()
        .map(|p| {
            let r = [
                gemm_row(*p, basis[0], true, m),
                gemm_row(*p, basis[1], true, m),
                gemm_row(*p, basis[2], true, m),
            ];
            [r[0] + pos[0], r[1] + pos[1], r[2] + pos[2]]
        })
        .collect()
}

/// A Prop as `prop_transform` reads it: its basis and position, and its id.
#[derive(Clone, Debug, PartialEq)]
pub struct PropFrame {
    pub basis: Mat3,
    pub pos: V3,
    pub id: String,
}

impl PropFrame {
    /// `prop_transform(thing)`: `rotation` and `scale` from the properties
    /// (a number scale is uniform).
    pub fn of(pos: V3, props: &Map) -> PropFrame {
        let f = |v: &Value| fio_geometry::py::py_float(v);
        let scale = match props.get("scale") {
            None => [1.0; 3],
            Some(v @ (Value::Int(_) | Value::Float(_) | Value::Bool(_))) => {
                [f(v).unwrap_or(1.0); 3]
            }
            Some(v) => v
                .as_array()
                .filter(|a| a.len() >= 3)
                .and_then(|a| Some([f(&a[0])?, f(&a[1])?, f(&a[2])?]))
                .unwrap_or([1.0; 3]),
        };
        let rotation = match props.get("rotation") {
            None => Some([0.0; 3]),
            Some(v) => v
                .as_array()
                .filter(|a| a.len() >= 3)
                .and_then(|a| Some([f(&a[0])?, f(&a[1])?, f(&a[2])?])),
        };
        let id = match props.get("id") {
            Some(v) if v.truthy() => match v {
                Value::Str(s) => s.to_string(),
                other => fio_json::dumps_compact(other),
            },
            _ => String::new(),
        };
        PropFrame {
            basis: model_basis(rotation, scale),
            pos,
            id,
        }
    }

    /// `to_world(points, thing)`.
    pub fn to_world(&self, points: &[V3]) -> Vec<V3> {
        place(points, &self.basis, self.pos)
    }

    /// `to_model(points, thing)`: `None` when the transform cannot be
    /// undone (a zero scale).
    pub fn to_model(&self, points: &[V3]) -> Option<Vec<V3>> {
        let m = &self.basis;
        let cof = |r0: usize, r1: usize, c0: usize, c1: usize| {
            m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0]
        };
        let det = m[0][0] * cof(1, 2, 1, 2) - m[0][1] * cof(1, 2, 0, 2) + m[0][2] * cof(1, 2, 0, 1);
        if !(det.abs() >= 1e-12) {
            return None;
        }
        // inv[i][j] = cofactor(j, i) / det.
        let inv = [
            [
                cof(1, 2, 1, 2) / det,
                -cof(0, 2, 1, 2) / det,
                cof(0, 1, 1, 2) / det,
            ],
            [
                -cof(1, 2, 0, 2) / det,
                cof(0, 2, 0, 2) / det,
                -cof(0, 1, 0, 2) / det,
            ],
            [
                cof(1, 2, 0, 1) / det,
                -cof(0, 2, 0, 1) / det,
                cof(0, 1, 0, 1) / det,
            ],
        ];
        let local: Vec<V3> = points
            .iter()
            .map(|p| [p[0] - self.pos[0], p[1] - self.pos[1], p[2] - self.pos[2]])
            .collect();
        Some(place(&local, &inv, [0.0; 3]))
    }
}

// -- pieces as brushes -------------------------------------------------------------

/// `is_piece(brush, thing)`: a collision piece (of the Prop with `prop_id`,
/// when given).
pub fn is_piece(brush: &Map, prop_id: Option<&str>) -> bool {
    let Some(of) = brush.get(PIECE_KEY).filter(|v| v.truthy()) else {
        return false;
    };
    prop_id.is_none_or(|id| of.as_str() == Some(id))
}

/// `_same_points(a, b)`: as many points, each of `a` within `eps` of one of `b`.
fn same_points(a: &[V3], b: &[V3], eps: f64) -> bool {
    a.len() == b.len()
        && a.iter().all(|p| {
            b.iter().any(|q| {
                let d = [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
                (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() < eps
            })
        })
}

/// `piece_brush(world_points, thing, name)`: a brush around the points (a
/// convex hull) for editing a piece of the Prop's collision: clip on every
/// face, marked [`PIECE_KEY`]. `None` when they enclose nothing.
pub fn piece_brush(world_points: &[V3], prop_id: &str, name: Option<&str>) -> Option<Map> {
    if world_points.len() < 4 {
        return None;
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in world_points {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let floats = |v: [f64; 3]| Value::Array(v.iter().map(|x| Value::Float(*x)).collect());
    let mut brush = Map::new();
    brush.insert(
        "pos",
        floats([
            (lo[0] + hi[0]) * 0.5,
            (lo[1] + hi[1]) * 0.5,
            (lo[2] + hi[2]) * 0.5,
        ]),
    );
    brush.insert(
        "size",
        floats([
            (hi[0] - lo[0]).max(1e-3),
            (hi[1] - lo[1]).max(1e-3),
            (hi[2] - lo[2]).max(1e-3),
        ]),
    );
    brush.insert("operation", Value::Str("add".into()));
    let mut textures = Map::new();
    for face in BOX_FACES {
        textures.insert(face, Value::Str(CLIP.into()));
    }
    brush.insert("textures", Value::Object(textures));
    brush.insert(PIECE_KEY, Value::Str(prop_id.into()));
    brush.insert(
        "name",
        Value::Str(name.filter(|n| !n.is_empty()).unwrap_or("collision").into()),
    );
    let shape = hull(world_points)?;
    let corners: Vec<V3> = (0..8)
        .map(|b| {
            [
                if b & 4 != 0 { hi[0] } else { lo[0] },
                if b & 2 != 0 { hi[1] } else { lo[1] },
                if b & 1 != 0 { hi[2] } else { lo[2] },
            ]
        })
        .collect();
    let verts: Vec<V3> = shape.verts().iter().map(|&v| arr(v)).collect();
    if !same_points(&verts, &corners, 1e-4) && !rebuild_brush_from_points(&mut brush, shape.verts())
    {
        return None;
    }
    Some(brush)
}

/// `brush_world_points(brush)`: a piece brush's corners in world space.
pub fn brush_world_points(brush: &Map, solver: &dyn Solver) -> Option<Vec<V3>> {
    let shape = get_shape(brush, solver)?;
    shape
        .is_valid()
        .then(|| shape.verts().iter().map(|&v| arr(v)).collect())
}

/// `brushes_to_pieces(brushes, thing)`: the pieces the brushes make, in the
/// Prop's model space.
pub fn brushes_to_pieces(brushes: &[&Map], frame: &PropFrame, solver: &dyn Solver) -> Vec<Vec<V3>> {
    brushes
        .iter()
        .filter_map(|b| brush_world_points(b, solver))
        .filter(|w| w.len() >= 4)
        .filter_map(|w| frame.to_model(&w))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collision_paths_follow_the_model() {
        assert_eq!(
            collision_path_of("assets/models/a/chair.obj"),
            "assets/models/a/chair.collision.json"
        );
        assert_eq!(collision_path_of("x.y/model"), "x.y/model.collision.json");
        assert_eq!(collision_path_of(".hidden"), ".hidden.collision.json");
    }

    #[test]
    fn a_cube_piece_round_trips() {
        let cube: Vec<V3> = (0..8)
            .map(|b| {
                [
                    if b & 4 != 0 { 1.0 } else { 0.0 },
                    if b & 2 != 0 { 2.0 } else { 0.0 },
                    if b & 1 != 0 { 3.0 } else { 0.0 },
                ]
            })
            .collect();
        let mesh = pieces_mesh(&[cube.clone()]).unwrap();
        assert_eq!(mesh.vertices.len(), 8);
        assert_eq!(mesh.triangles.len(), 12);
        let text = pieces_text("m.obj", &[cube.clone()]);
        let back = parse_pieces(text.as_bytes()).unwrap().unwrap();
        assert_eq!(back, vec![cube]);
        assert!(parse_pieces(b"[1]").is_err());
        assert_eq!(
            parse_pieces(b"{\"pieces\": [{\"points\": [[0,0,0]]}]}").unwrap(),
            None
        );
    }
}
