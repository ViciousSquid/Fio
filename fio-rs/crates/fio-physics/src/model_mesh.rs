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
//! Not ported: GLB buffers outside the file (external `.bin` files and
//! base64 data URIs read as empty: their primitives have no geometry), the
//! loaders' decode budgets (`MAX_DECODED_BYTES`).

use fio_json::Value;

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
    let text: String = comment.trim_start_matches('#').trim().to_lowercase().replace(' ', "");
    let value = text.strip_prefix("fio:up=")?.chars().next()?;
    matches!(value, 'y' | 'z').then_some(value)
}

/// `scale_tag(comment)`: `[0-9]*\.?[0-9]+(?:[eE][-+]?[0-9]+)?` at the start.
pub fn scale_tag(comment: &str) -> Option<f64> {
    let text: String = comment.trim_start_matches('#').trim().to_lowercase().replace(' ', "");
    let rest = text.strip_prefix("fio:scale=")?.as_bytes();
    let digits = |from: usize| rest[from.min(rest.len())..].iter().take_while(|b| b.is_ascii_digit()).count();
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
    let (mut ylo, mut yhi, mut zlo, mut zhi) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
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
        let Some(&keyword) = parts.first() else { continue };
        if matches!(keyword, "v" | "vt" | "vn") {
            records += 1;
            if records > MAX_OBJ_VERTEX_RECORDS {
                return None;
            }
        }
        let float = |s: &str| fio_geometry::py::py_float_str(s);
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
            lo[k] = if v[k].is_nan() || lo[k].is_nan() { f32::NAN } else { lo[k].min(v[k]) };
            hi[k] = if v[k].is_nan() || hi[k].is_nan() { f32::NAN } else { hi[k].max(v[k]) };
        }
    }
    let mut offset = [0.0f32; 3];
    for k in 0..3 {
        let centre = (lo[k] + hi[k]) * 0.5f32;
        let span = (hi[k] - lo[k]) * 2.0f32;
        let threshold = if span.is_nan() { f32::NAN } else { span.max(2.0f32) };
        offset[k] = if centre.abs() > threshold { centre } else { 0.0 };
    }
    finish(src.iter().map(|v| [(v[0] - offset[0]) as f64, (v[1] - offset[1]) as f64, (v[2] - offset[2]) as f64]).collect(), tris)
}

fn finish(vertices: Vec<V3>, triangles: Vec<[i64; 3]>) -> Option<ModelMesh> {
    if vertices.is_empty() || triangles.is_empty() {
        return None;
    }
    let n = vertices.len() as i64;
    let triangles: Vec<[i64; 3]> = triangles.into_iter().filter(|t| t.iter().all(|&i| 0 <= i && i < n)).collect();
    Some(ModelMesh { vertices, triangles })
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// `_non_negative_int(value)`.
fn non_negative(v: Option<&Value>) -> Option<usize> {
    match v {
        Some(Value::Int(i)) if *i >= 0 => Some(*i as usize),
        _ => None,
    }
}

/// `_read_accessor`'s decoded rows, as `f64`: `(count, components)`.
struct Accessor {
    rows: Vec<f64>,
    comps: usize,
}

fn read_accessor(doc: &Value, buffers: &[&[u8]], index: Option<&Value>, is_index: bool) -> Option<Accessor> {
    let empty = Vec::new();
    let list = |key: &str| doc.get(key).and_then(Value::as_array).unwrap_or(&empty);
    let acc = list("accessors").get(non_negative(index)?)?;
    let bv = list("bufferViews").get(non_negative(acc.get("bufferView"))?)?;
    let buf = *buffers.get(match bv.get("buffer") {
        None => 0,
        v => non_negative(v)?,
    })?;
    let or_zero = |m: &Value, k: &str| match m.get(k) {
        None => Some(0),
        v => non_negative(v),
    };
    let bv_offset = or_zero(bv, "byteOffset")?;
    let bv_length = non_negative(bv.get("byteLength"))?;
    let acc_offset = or_zero(acc, "byteOffset")?;
    let count = or_zero(acc, "count")?;
    let byte_offset = bv_offset + acc_offset;
    // Unknown component types read as FLOAT.
    let (size, kind) = match acc.get("componentType").and_then(Value::as_i64).unwrap_or(5126) {
        5120 => (1, 'b'),
        5121 => (1, 'B'),
        5122 => (2, 'h'),
        5123 => (2, 'H'),
        5125 => (4, 'I'),
        _ => (4, 'f'),
    };
    let comps = match acc.get("type").and_then(Value::as_str).unwrap_or("SCALAR") {
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" | "MAT2" => 4,
        "MAT3" => 9,
        "MAT4" => 16,
        _ => 1,
    };
    let elem = comps * size;
    let stride = match or_zero(bv, "byteStride")? {
        0 => elem,
        s if s < elem => return None,
        s => s,
    };
    let view_end = buf.len().min(bv_offset + bv_length);
    if view_end < byte_offset + elem || count == 0 {
        return None;
    }
    let count = count.min((view_end - byte_offset - elem) / stride + 1);
    let mut rows = Vec::with_capacity(count * comps);
    for i in 0..count {
        for c in 0..comps {
            let at = byte_offset + i * stride + c * size;
            let b = &buf[at..at + size];
            rows.push(match kind {
                'b' => b[0] as i8 as f64,
                'B' => b[0] as f64,
                'h' => i16::from_le_bytes([b[0], b[1]]) as f64,
                'H' => u16::from_le_bytes([b[0], b[1]]) as f64,
                // UNSIGNED_INT: int64 for indices; `astype(int32)` wraps it
                // as data.
                'I' => {
                    let u = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                    if is_index {
                        u as f64
                    } else {
                        u as i32 as f64
                    }
                }
                _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
            });
        }
    }
    Some(Accessor { rows, comps })
}

/// `_read_model_file_mesh` for a `.glb`'s bytes: every primitive's
/// POSITION (scaled by `asset.extras.fio_scale`), the triangles of its
/// indices (or its vertices in threes), offset by the vertices before it.
pub fn glb_mesh(data: &[u8]) -> Option<ModelMesh> {
    const JSON: u32 = 0x4E4F_534A;
    const BIN: u32 = 0x004E_4942;
    if u32_at(data, 0)? != 0x4654_6C67 {
        return None;
    }
    let total = u32_at(data, 8)? as usize;
    let json_len = u32_at(data, 12)? as usize;
    if u32_at(data, 16)? != JSON || 20 + json_len > data.len() {
        return None;
    }
    let doc = fio_json::parse_bytes(&data[20..20 + json_len]).ok()?;
    doc.as_object()?;
    let mut offset = 20 + json_len;
    if json_len % 4 != 0 {
        offset += 4 - json_len % 4;
    }
    let mut blob: Option<&[u8]> = None;
    if offset < total {
        let len = u32_at(data, offset)? as usize;
        let kind = u32_at(data, offset + 4)?;
        let end = offset + 8 + len;
        if end > data.len() {
            return None;
        }
        if kind == BIN {
            blob = Some(&data[offset + 8..end]);
        }
    }
    let empty = Vec::new();
    let buffers_json = doc.get("buffers").and_then(Value::as_array).unwrap_or(&empty);
    let buffers: Vec<&[u8]> = buffers_json
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let uri = b.get("uri").and_then(Value::as_str).unwrap_or("");
            match blob {
                Some(blob) if uri.is_empty() && i == 0 => {
                    let n = non_negative(b.get("byteLength")).unwrap_or(0);
                    &blob[..n.min(blob.len())]
                }
                _ => &[][..],
            }
        })
        .collect();
    let scale = match doc.get("asset").and_then(|a| a.get("extras")).and_then(|e| e.get("fio_scale")) {
        Some(v @ (Value::Int(_) | Value::Float(_))) => {
            let f = fio_geometry::py::py_float(v).unwrap_or(1.0);
            if f.is_finite() && 0.0 < f && f < 1e6 {
                f
            } else {
                1.0
            }
        }
        _ => 1.0,
    };
    let mut vertices: Vec<V3> = Vec::new();
    let mut triangles: Vec<[i64; 3]> = Vec::new();
    for mesh in doc.get("meshes").and_then(Value::as_array).unwrap_or(&empty) {
        for prim in mesh.get("primitives").and_then(Value::as_array).unwrap_or(&empty) {
            let attrs = prim.get("attributes");
            let Some(pos) = attrs.and_then(|a| a.get("POSITION")) else { continue };
            let Some(positions) = read_accessor(&doc, &buffers, Some(pos), false) else { continue };
            if positions.comps != 3 || positions.rows.is_empty() {
                continue;
            }
            let n_verts = positions.rows.len() / 3;
            let indices = match prim.get("indices") {
                None => None,
                Some(i) => match read_accessor(&doc, &buffers, Some(i), true) {
                    Some(acc) => {
                        if acc.rows.iter().any(|&v| v < 0.0 || v >= n_verts as f64) {
                            continue; // out-of-range indices: the primitive is dropped
                        }
                        Some(acc.rows)
                    }
                    None => None,
                },
            };
            let base = vertices.len() as i64;
            let scale32 = scale as f32;
            for p in positions.rows.chunks(3) {
                // float32, then `* np.float32(scale)` when scaled.
                let v = [p[0] as f32, p[1] as f32, p[2] as f32];
                let v = if scale == 1.0 { v } else { [v[0] * scale32, v[1] * scale32, v[2] * scale32] };
                vertices.push([v[0] as f64, v[1] as f64, v[2] as f64]);
            }
            let tri: Vec<i64> = match indices {
                Some(rows) => rows.iter().map(|&v| v as i64).collect(),
                None => (0..n_verts as i64).collect(),
            };
            for t in tri.chunks_exact(3) {
                triangles.push([t[0] + base, t[1] + base, t[2] + base]);
            }
        }
    }
    finish(vertices, triangles)
}

/// `_read_model_file_mesh(model_path)` on the file's bytes, by the path's
/// extension (`.obj` or `.glb`; anything else has none).
pub fn model_mesh(model_path: &str, data: &[u8]) -> Option<ModelMesh> {
    let ext = model_path.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "obj" => obj_mesh(std::str::from_utf8(data).ok()?),
        "glb" => glb_mesh(data),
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
pub fn simple_collision(file_pieces: Option<&[Vec<V3>]>, model: Option<&ModelMesh>) -> SimpleCollision {
    use std::sync::Arc;
    if let Some(pieces) = file_pieces.filter(|p| !p.is_empty()) {
        if let Some(mesh) = crate::collision_file::pieces_mesh(pieces) {
            let mesh = Arc::new(mesh);
            return SimpleCollision { mesh: Some(mesh.clone()), source: SimpleSource::File, candidate: Some(mesh) };
        }
    }
    let none = SimpleCollision { mesh: None, source: SimpleSource::None, candidate: None };
    let Some(model) = model else { return none };
    let Some(simple) = crate::collision_simplify::simplify(&model.vertices, &model.triangles) else {
        return none;
    };
    let simple = Arc::new(simple);
    if simple.usable() {
        SimpleCollision { mesh: Some(simple.clone()), source: SimpleSource::Generated, candidate: Some(simple) }
    } else {
        SimpleCollision { mesh: None, source: SimpleSource::Unusable, candidate: Some(simple) }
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
    pub fn place(vertices: &[V3], triangles: &[[usize; 3]], pos: V3, basis: &crate::collision_file::Mat3) -> Option<PlacedMesh> {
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
    pub fn of_model(model: &ModelMesh, pos: V3, basis: &crate::collision_file::Mat3) -> Option<PlacedMesh> {
        let tris: Vec<[usize; 3]> = model.triangles.iter().map(|t| [t[0] as usize, t[1] as usize, t[2] as usize]).collect();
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
        let m = obj_mesh("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1/1/1 2 3 4\nf 1 2 9\nf -1 -2 -3\n").unwrap();
        assert_eq!(m.triangles, vec![[0, 1, 2], [0, 2, 3], [3, 2, 1]]);
        assert_eq!(m.vertices.len(), 4);
    }

    #[test]
    fn far_off_origins_are_removed_in_float32() {
        let m = obj_mesh("v 1000 0 0\nv 1002 0 1\nv 1001 2 0\nf 1 2 3\n").unwrap();
        assert_eq!(m.vertices[0], [-1.0, 0.0, 0.0]);
    }
}
