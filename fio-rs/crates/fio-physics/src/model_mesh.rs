//! A model file's collision geometry in its own space: `(vertices,
//! triangles)` from an OBJ's text or a GLB's bytes.
//!
//! Python reference: `engine/logic_collision.py::LogicCollision.
//! _read_model_file_mesh` (the OBJ origin repair, the GLB arrays, dropping
//! triangles that name a vertex that is not there), `engine/obj_loader.py`
//! (`OBJLoader.load_text`, `_resolve_index`, `up_axis_tag`, `scale_tag`,
//! `detect_up_axis`, `obj_collision_mesh`: the bulk reader gives what the
//! full loader gives for every file it accepts) and `engine/glb_loader.py`
//! (`_parse_glb`, `_read_accessor`, `_parse_primitive`, `_apply_scale_tag`,
//! `get_flattened_vertices` / `get_flattened_triangles`).
//!
//! Finding the file (loose, or in a `.fiopak`) is the caller's; this is
//! pure parsing, usable by Play and the editor alike.
//!
//! Precision as Python's: OBJ coordinates parse to `f64`, the up-axis swap
//! and scale tag apply in `f64`, the vertices are narrowed to `float32` and
//! a far-off import origin is subtracted in `float32`; GLB positions are
//! `float32` (scaled in `float32`). Both are widened to `f64` at the end.
//!
//! GLB parsing is `fio_format::gltf` (shared with the renderer); a caller
//! that can read the model's neighbours passes them to [`glb_mesh_with`],
//! otherwise buffers outside the file read as empty.

use crate::collision_simplify::{SimpleMesh, V3};

/// `MAX_OBJ_TRIANGLES`, `MAX_OBJ_VERTEX_RECORDS`.
pub const MAX_OBJ_TRIANGLES: usize = 4_000_000;
pub const MAX_OBJ_VERTEX_RECORDS: usize = 6_000_000;

/// A model's collision geometry: vertices and triangles (vertex indices,
/// every one in range).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelMesh {
    pub vertices: Vec<V3>,
    pub triangles: Vec<[i64; 3]>,
}

/// `up_axis_tag(comment)`.
pub fn up_axis_tag(comment: &str) -> Option<char> {
    let text: String = comment
        .trim_start_matches('#')
        .trim()
        .to_lowercase()
        .replace(' ', "");
    let value = text.strip_prefix("fio:up=")?.chars().next()?;
    matches!(value, 'y' | 'z').then_some(value)
}

/// `scale_tag(comment)`: `[0-9]*\.?[0-9]+(?:[eE][-+]?[0-9]+)?` at the start.
pub fn scale_tag(comment: &str) -> Option<f64> {
    let text: String = comment
        .trim_start_matches('#')
        .trim()
        .to_lowercase()
        .replace(' ', "");
    let rest = text.strip_prefix("fio:scale=")?.as_bytes();
    let digits = |from: usize| {
        rest[from.min(rest.len())..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    let int = digits(0);
    let mut end = int;
    if rest.get(int) == Some(&b'.') && digits(int + 1) > 0 {
        end = int + 1 + digits(int + 1);
    } else if int == 0 {
        return None;
    }
    if matches!(rest.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(rest.get(end + 1), Some(b'+' | b'-')));
        let exp = digits(end + 1 + sign);
        if exp > 0 {
            end += 1 + sign + exp;
        }
    }
    let value: f64 = std::str::from_utf8(&rest[..end]).ok()?.parse().ok()?;
    (0.0 < value && value < 1e6 && value.is_finite()).then_some(value)
}

/// `detect_up_axis(vertices, tag) == 'z'`.
pub fn is_z_up(vertices: &[V3], tag: Option<char>) -> bool {
    if let Some(t) = tag {
        return t == 'z';
    }
    if vertices.is_empty() {
        return false;
    }
    let (mut ylo, mut yhi, mut zlo, mut zhi) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for v in vertices {
        ylo = ylo.min(v[1]);
        yhi = yhi.max(v[1]);
        zlo = zlo.min(v[2]);
        zhi = zhi.max(v[2]);
    }
    let (y_size, z_size) = (yhi - ylo, zhi - zlo);
    if z_size <= 0.0 || y_size <= 0.0 {
        return false;
    }
    let stands_on_z = zlo.abs() <= 0.01 * z_size;
    let stands_on_y = ylo.abs() <= 0.01 * y_size;
    let hangs_below_y = ylo < -0.01 * y_size;
    let deep_along_z = z_size >= 0.5 * y_size;
    stands_on_z && !stands_on_y && hangs_below_y && deep_along_z
}

/// `OBJLoader._resolve_index(value, length)`: 0-based, `-1` when missing,
/// zero or out of range.
fn resolve_index(value: &str, length: usize) -> i64 {
    let Some(index) = fio_geometry::py::py_int_str(value) else {
        return -1;
    };
    let length = length as i64;
    let index = if index > 0 {
        index - 1
    } else if index < 0 {
        length + index
    } else {
        return -1;
    };
    if 0 <= index && index < length {
        index
    } else {
        -1
    }
}

/// An OBJ's text as `OBJLoader.load_text` reads it for collision: its
/// vertices (tags applied, `f64`) and each face fanned into triangles of
/// resolved indices (`-1` where an index does not resolve). `None` past
/// the caps.
pub fn obj_faces(text: &str) -> Option<(Vec<V3>, Vec<[i64; 3]>)> {
    let mut vertices: Vec<V3> = Vec::new();
    let mut tris: Vec<[i64; 3]> = Vec::new();
    let (mut n_vt, mut n_vn) = (0usize, 0usize);
    let mut records = 0usize;
    let mut triangles = 0usize;
    let (mut up_tag, mut scale) = (None, None);
    let mut corners: Vec<i64> = Vec::new();
    // newline=None: \n, \r\n and \r all end a line.
    for raw in text.split('\n').flat_map(|l| l.split('\r')) {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            up_tag = up_axis_tag(line).or(up_tag);
            scale = scale_tag(line).or(scale);
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let Some(&keyword) = parts.first() else {
            continue;
        };
        if matches!(keyword, "v" | "vt" | "vn") {
            records += 1;
            if records > MAX_OBJ_VERTEX_RECORDS {
                return None;
            }
        }
        // "nan", "inf" and what is too large for the mesh are 0 (Rust only).
        let finite = |v: f64| if (v as f32).is_finite() { v } else { 0.0 };
        let float = |s: &str| fio_geometry::py::py_float_str(s).map(finite);
        match keyword {
            "v" if parts.len() >= 4 => {
                vertices.push(match (float(parts[1]), float(parts[2]), float(parts[3])) {
                    (Some(x), Some(y), Some(z)) => [x, y, z],
                    _ => [0.0; 3],
                });
            }
            "vt" if parts.len() >= 3 => n_vt += 1,
            "vn" if parts.len() >= 4 => n_vn += 1,
            "f" if parts.len() >= 4 => {
                triangles += parts.len() - 3;
                if triangles > MAX_OBJ_TRIANGLES {
                    return None;
                }
                corners.clear();
                for fp in &parts[1..] {
                    let first = fp.split('/').next().unwrap_or("");
                    corners.push(resolve_index(first, vertices.len()));
                }
                for k in 1..corners.len() - 1 {
                    tris.push([corners[0], corners[k], corners[k + 1]]);
                }
            }
            _ => {}
        }
    }
    let _ = (n_vt, n_vn);
    if is_z_up(&vertices, up_tag) {
        for v in vertices.iter_mut() {
            *v = [v[0], v[2], -v[1]];
        }
    }
    if let Some(s) = scale.filter(|s| *s != 1.0) {
        for v in vertices.iter_mut() {
            *v = [v[0] * s, v[1] * s, v[2] * s];
        }
    }
    Some((vertices, tris))
}

/// `_read_model_file_mesh` for an OBJ's text: the vertices narrowed to
/// `float32` with a far-off import origin removed, triangles naming no
/// vertex dropped; `None` for no geometry.
pub fn obj_mesh(text: &str) -> Option<ModelMesh> {
    let (source, tris) = obj_faces(text)?;
    if source.is_empty() {
        return None;
    }
    let src: Vec<[f32; 3]> = source.iter().map(|v| v.map(|c| c as f32)).collect();
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for v in &src {
        for k in 0..3 {
            // NumPy's min/max propagate NaN; a NaN vertex poisons the
            // repair as it does Python's.
            lo[k] = if v[k].is_nan() || lo[k].is_nan() {
                f32::NAN
            } else {
                lo[k].min(v[k])
            };
            hi[k] = if v[k].is_nan() || hi[k].is_nan() {
                f32::NAN
            } else {
                hi[k].max(v[k])
            };
        }
    }
    let mut offset = [0.0f32; 3];
    for k in 0..3 {
        let centre = (lo[k] + hi[k]) * 0.5f32;
        let span = (hi[k] - lo[k]) * 2.0f32;
        let threshold = if span.is_nan() {
            f32::NAN
        } else {
            span.max(2.0f32)
        };
        offset[k] = if centre.abs() > threshold {
            centre
        } else {
            0.0
        };
    }
    finish(
        src.iter()
            .map(|v| {
                [
                    (v[0] - offset[0]) as f64,
                    (v[1] - offset[1]) as f64,
                    (v[2] - offset[2]) as f64,
                ]
            })
            .collect(),
        tris,
    )
}

fn finish(vertices: Vec<V3>, triangles: Vec<[i64; 3]>) -> Option<ModelMesh> {
    if vertices.is_empty() || triangles.is_empty() {
        return None;
    }
    let n = vertices.len() as i64;
    let triangles: Vec<[i64; 3]> = triangles
        .into_iter()
        .filter(|t| t.iter().all(|&i| 0 <= i && i < n))
        .collect();
    Some(ModelMesh {
        vertices,
        triangles,
    })
}

/// `_read_model_file_mesh` for a `.glb`'s bytes: `GLBLoader`'s
/// `get_flattened_vertices` / `get_flattened_triangles` (positions scaled by
/// `asset.extras.fio_scale`; each primitive's indices, or its vertices, in
/// threes, offset by the vertices before it). Buffers outside the file read
/// as empty: see [`glb_mesh_with`].
pub fn glb_mesh(data: &[u8]) -> Option<ModelMesh> {
    glb_mesh_with(data, "", &mut fio_format::gltf::NoExternal)
}

/// [`glb_mesh`] for the model at `source` (a `.glb`, or a `.gltf` by its
/// extension), its external buffers read through `external`.
pub fn glb_mesh_with(
    data: &[u8],
    source: &str,
    external: &mut dyn fio_format::gltf::External,
) -> Option<ModelMesh> {
    let g = fio_format::gltf::load(data, source, external).ok()?;
    let vertices = g
        .vertex_array()
        .into_iter()
        .map(|v| [v[0] as f64, v[1] as f64, v[2] as f64])
        .collect();
    finish(vertices, g.triangle_array())
}

/// `_read_model_file_mesh(model_path)` on the file's bytes, by the path's
/// extension (`.obj` or `.glb`; anything else has none).
pub fn model_mesh(model_path: &str, data: &[u8]) -> Option<ModelMesh> {
    let ext = model_path
        .rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "obj" => obj_mesh(std::str::from_utf8(data).ok()?),
        "glb" => glb_mesh(data),
        "gltf" => glb_mesh_with(data, model_path, &mut fio_format::gltf::NoExternal),
        _ => None,
    }
}

/// Where a model's simplified collision came from (`simple_collision`'s
/// *source*).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimpleSource {
    /// Its collision file.
    File,
    /// Generated, and usable.
    Generated,
    /// Generated, but it would bury a walkable surface: the model's own
    /// triangles collide instead.
    Unusable,
    /// No simpler mesh, or no model to read.
    None,
}

impl SimpleSource {
    pub fn as_str(self) -> &'static str {
        match self {
            SimpleSource::File => "file",
            SimpleSource::Generated => "generated",
            SimpleSource::Unusable => "unusable",
            SimpleSource::None => "none",
        }
    }
}

/// `LogicCollision.simple_collision`'s answer: the mesh a Simplified Prop
/// collides as (`None`: its model's own triangles), where it came from,
/// and the candidate read or generated even when unusable (what the
/// collision editor starts from).
#[derive(Clone, Debug, PartialEq)]
pub struct SimpleCollision {
    pub mesh: Option<std::sync::Arc<SimpleMesh>>,
    pub source: SimpleSource,
    pub candidate: Option<std::sync::Arc<SimpleMesh>>,
}

/// `_read_simple_mesh`: the collision file's pieces (`file_pieces`, as
/// [`crate::collision_file::parse_pieces`] read them) when they make a
/// mesh, else the model's own geometry simplified.
pub fn simple_collision(
    file_pieces: Option<&[Vec<V3>]>,
    model: Option<&ModelMesh>,
) -> SimpleCollision {
    use std::sync::Arc;
    if let Some(pieces) = file_pieces.filter(|p| !p.is_empty()) {
        if let Some(mesh) = crate::collision_file::pieces_mesh(pieces) {
            let mesh = Arc::new(mesh);
            return SimpleCollision {
                mesh: Some(mesh.clone()),
                source: SimpleSource::File,
                candidate: Some(mesh),
            };
        }
    }
    let none = SimpleCollision {
        mesh: None,
        source: SimpleSource::None,
        candidate: None,
    };
    let Some(model) = model else { return none };
    let Some(simple) = crate::collision_simplify::simplify(&model.vertices, &model.triangles)
    else {
        return none;
    };
    let simple = Arc::new(simple);
    if simple.usable() {
        SimpleCollision {
            mesh: Some(simple.clone()),
            source: SimpleSource::Generated,
            candidate: Some(simple),
        }
    } else {
        SimpleCollision {
            mesh: None,
            source: SimpleSource::Unusable,
            candidate: Some(simple),
        }
    }
}

/// A model's triangles put where a Prop is (`compute_model_collision_mesh`):
/// each sound triangle's world corners and unit face normal.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacedMesh {
    pub corners: Vec<[V3; 3]>,
    pub normals: Vec<V3>,
}

impl PlacedMesh {
    /// `compute_model_collision_mesh(model_path, pos, scale, rotation,
    /// mesh)`: `vertices @ model_basis(rotation, scale).T + pos`, the
    /// normals from the world edges; zero-area (or non-finite) triangles
    /// dropped; `None` when none is left.
    pub fn place(
        vertices: &[V3],
        triangles: &[[usize; 3]],
        pos: V3,
        basis: &crate::collision_file::Mat3,
    ) -> Option<PlacedMesh> {
        let world = crate::collision_file::place(vertices, basis, pos);
        let mut out = PlacedMesh::default();
        for t in triangles {
            let c = [world[t[0]], world[t[1]], world[t[2]]];
            let e1 = [c[1][0] - c[0][0], c[1][1] - c[0][1], c[1][2] - c[0][2]];
            let e2 = [c[2][0] - c[0][0], c[2][1] - c[0][1], c[2][2] - c[0][2]];
            let nx = e1[1] * e2[2] - e1[2] * e2[1];
            let ny = e1[2] * e2[0] - e1[0] * e2[2];
            let nz = e1[0] * e2[1] - e1[1] * e2[0];
            let length = (nx * nx + ny * ny + nz * nz).sqrt();
            if !(length.is_finite() && length > 1e-8) {
                continue;
            }
            out.corners.push(c);
            out.normals.push([nx / length, ny / length, nz / length]);
        }
        (!out.corners.is_empty()).then_some(out)
    }

    /// [`place`](Self::place) for a model read from its file.
    pub fn of_model(
        model: &ModelMesh,
        pos: V3,
        basis: &crate::collision_file::Mat3,
    ) -> Option<PlacedMesh> {
        let tris: Vec<[usize; 3]> = model
            .triangles
            .iter()
            .map(|t| [t[0] as usize, t[1] as usize, t[2] as usize])
            .collect();
        Self::place(&model.vertices, &tris, pos, basis)
    }

    /// `compute_mesh_bounds`: `(lo, hi)` over every corner.
    pub fn bounds(&self) -> (V3, V3) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for c in &self.corners {
            for p in c {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        (lo, hi)
    }

    pub fn len(&self) -> usize {
        self.corners.len()
    }

    pub fn is_empty(&self) -> bool {
        self.corners.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_fan_and_bad_indices_drop() {
        let m =
            obj_mesh("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1/1/1 2 3 4\nf 1 2 9\nf -1 -2 -3\n")
                .unwrap();
        assert_eq!(m.triangles, vec![[0, 1, 2], [0, 2, 3], [3, 2, 1]]);
        assert_eq!(m.vertices.len(), 4);
    }

    #[test]
    fn far_off_origins_are_removed_in_float32() {
        let m = obj_mesh("v 1000 0 0\nv 1002 0 1\nv 1001 2 0\nf 1 2 3\n").unwrap();
        assert_eq!(m.vertices[0], [-1.0, 0.0, 0.0]);
    }
}
