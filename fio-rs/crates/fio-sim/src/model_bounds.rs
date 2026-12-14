//! A model file's vertex bounds, for the one thing Play's entity columns
//! need of a model: which of its own axes is thinnest (the Rotate
//! animation's `auto` axis, [`crate::model_rotate`]).
//!
//! Python reference: `engine/logic_collision.py::LogicCollision.
//! compute_model_bounds` / `_read_model_bounds` for `.glb`, which is
//! `engine/glb_loader.py::GLBLoader` (`_parse_glb`, `_read_accessor`,
//! `_parse_primitive`, `_apply_scale_tag`, `get_flattened_vertices`) read
//! through `engine/asset_archives.py` (a loose file wins, else the member
//! of an `assets/*.fiopak`).
//!
//! Ported: binary glTF (`.glb`) whose POSITION accessors read from the
//! embedded BIN chunk. Not ported: `.obj` bounds (`obj_vertices` with its
//! up-axis / scale tags and recentring), `.gltf`, external or data-URI
//! buffers — [`model_bounds`] returns `None` for those, where Python would
//! have bounds.

use std::path::{Path, PathBuf};

use fio_format::zip::ZipArchive;
use fio_json::Value;

/// `MAX_GLB_FILE_BYTES`-style guard: nothing larger is read.
const MAX_MODEL_BYTES: u64 = 256 * 1024 * 1024;

/// The project root: `$FIO_ROOT`, else the nearest ancestor of the working
/// directory that has both `assets/` and `maps/` (Python resolves asset
/// paths against the working directory, the repository root).
pub fn project_root() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("FIO_ROOT") {
        return Some(PathBuf::from(root));
    }
    let cwd = std::env::current_dir().ok()?;
    cwd.ancestors()
        .find(|dir| dir.join("assets").is_dir() && dir.join("maps").is_dir())
        .map(Path::to_path_buf)
}

/// The bytes of asset `rel` (`assets/...`, forward slashes) under `root`:
/// the loose file, else the member of an `assets/*.fiopak`.
fn asset_bytes(root: &Path, rel: &str) -> Option<Vec<u8>> {
    let loose = root.join(rel);
    if loose.is_file() {
        if loose.metadata().ok()?.len() > MAX_MODEL_BYTES {
            return None;
        }
        return std::fs::read(loose).ok();
    }
    if !rel.starts_with("assets/") {
        return None;
    }
    let mut packs: Vec<PathBuf> = std::fs::read_dir(root.join("assets"))
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "fiopak"))
        .collect();
    packs.sort();
    for pack in packs {
        let Ok(file) = std::fs::File::open(&pack) else {
            continue;
        };
        let Ok(mut archive) = ZipArchive::new(std::io::BufReader::new(file)) else {
            continue;
        };
        if archive.entry(rel).is_some() {
            return archive.read(rel).ok();
        }
    }
    None
}

/// `compute_model_bounds(model_path)`: `(min, max)` over every vertex of
/// the model file, or `None` when it cannot be read (see the module notes
/// for what is not ported).
pub fn model_bounds(root: &Path, model_path: &str) -> Option<([f64; 3], [f64; 3])> {
    let model_path = model_path.replace('\\', "/");
    if model_path.is_empty() || !model_path.to_lowercase().ends_with(".glb") {
        return None;
    }
    // `assets/models/<path>` when that exists, else the path as authored.
    let data = asset_bytes(root, &format!("assets/models/{model_path}"))
        .or_else(|| asset_bytes(root, &model_path))?;
    glb_bounds(&data)
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// `_non_negative_int(value)`.
fn index(v: Option<&Value>) -> Option<usize> {
    match v? {
        Value::Int(i) if *i >= 0 => Some(*i as usize),
        _ => None,
    }
}

/// `_non_negative_int(mapping.get(key, 0))`.
fn index_or_zero(map: &Value, key: &str) -> Option<usize> {
    match map.get(key) {
        None => Some(0),
        v => index(v),
    }
}

/// The bounds of every primitive's POSITION accessor in a `.glb`.
pub fn glb_bounds(data: &[u8]) -> Option<([f64; 3], [f64; 3])> {
    const JSON: u32 = 0x4E4F_534A;
    const BIN: u32 = 0x004E_4942;
    let total = u32_at(data, 8)? as usize;
    let json_len = u32_at(data, 12)? as usize;
    if u32_at(data, 16)? != JSON {
        return None;
    }
    let doc = fio_json::parse_bytes(data.get(20..20 + json_len)?).ok()?;
    let mut offset = 20 + json_len;
    if json_len % 4 != 0 {
        offset += 4 - json_len % 4;
    }
    let mut blob: &[u8] = &[];
    if offset < total {
        if let (Some(len), Some(BIN)) = (u32_at(data, offset), u32_at(data, offset + 4)) {
            blob = data.get(offset + 8..offset + 8 + len as usize)?;
        }
    }
    let empty = Vec::new();
    let list = |key: &str| doc.get(key).and_then(Value::as_array).unwrap_or(&empty);
    let (accessors, views, buffers) = (list("accessors"), list("bufferViews"), list("buffers"));
    // `asset.extras.fio_scale`
    let scale = match doc
        .get("asset")
        .and_then(|a| a.get("extras"))
        .and_then(|e| e.get("fio_scale"))
    {
        Some(v) => match fio_geometry::py::py_float(v) {
            Some(f) if f.is_finite() && 0.0 < f && f < 1e6 => f,
            _ => 1.0,
        },
        None => 1.0,
    };
    let scale32 = scale as f32;

    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let mut any = false;
    for mesh in list("meshes") {
        let Some(primitives) = mesh.get("primitives").and_then(Value::as_array) else {
            continue;
        };
        for primitive in primitives {
            let Some(acc) = index(primitive.get("attributes").and_then(|a| a.get("POSITION")))
            else {
                continue;
            };
            let Some(acc) = accessors.get(acc) else {
                continue;
            };
            // A float VEC3 accessor in the embedded buffer.
            let component = acc
                .get("componentType")
                .and_then(Value::as_i64)
                .unwrap_or(5126);
            let is_vec3 = matches!(acc.get("type"), Some(Value::Str(s)) if s == "VEC3");
            if component != 5126 || !is_vec3 {
                return None; // not ported: integer or non-VEC3 positions
            }
            let Some(view) = index(acc.get("bufferView")).and_then(|i| views.get(i)) else {
                continue;
            };
            let Some(buffer) =
                index_or_zero(view, "buffer").and_then(|i| buffers.get(i).map(|b| (i, b)))
            else {
                continue;
            };
            if buffer.0 != 0 || buffer.1.get("uri").is_some() {
                return None; // not ported: external buffers
            }
            let (Some(view_offset), Some(view_len), Some(acc_offset), Some(count), Some(stride)) = (
                index_or_zero(view, "byteOffset"),
                index(view.get("byteLength")),
                index_or_zero(acc, "byteOffset"),
                index_or_zero(acc, "count"),
                index_or_zero(view, "byteStride"),
            ) else {
                continue;
            };
            const ELEM: usize = 12;
            let stride = if stride == 0 { ELEM } else { stride };
            if stride < ELEM {
                continue;
            }
            let start = view_offset + acc_offset;
            let view_end = blob.len().min(view_offset + view_len);
            if count == 0 || view_end < start + ELEM {
                continue;
            }
            let count = count.min((view_end - start - ELEM) / stride + 1);
            for i in 0..count {
                let at = start + i * stride;
                for axis in 0..3 {
                    let raw =
                        f32::from_le_bytes(blob[at + axis * 4..at + axis * 4 + 4].try_into().ok()?);
                    let v = if scale == 1.0 { raw } else { raw * scale32 };
                    if !v.is_finite() {
                        return None;
                    }
                    lo[axis] = lo[axis].min(v);
                    hi[axis] = hi[axis].max(v);
                }
            }
            any = true;
        }
    }
    any.then(|| (lo.map(f64::from), hi.map(f64::from)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-triangle `.glb`, built as the format lays it out.
    fn glb(positions: &[[f32; 3]]) -> Vec<u8> {
        let mut bin = Vec::new();
        for p in positions {
            for v in p {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        let mut json = format!(
            "{{\"asset\":{{\"version\":\"2.0\"}},\"buffers\":[{{\"byteLength\":{0}}}],\
             \"bufferViews\":[{{\"buffer\":0,\"byteLength\":{0}}}],\
             \"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":{1},\"type\":\"VEC3\"}}],\
             \"meshes\":[{{\"primitives\":[{{\"attributes\":{{\"POSITION\":0}}}}]}}]}}",
            bin.len(),
            positions.len()
        )
        .into_bytes();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&((12 + 8 + json.len() + 8 + bin.len()) as u32).to_le_bytes());
        out.extend_from_slice(&(json.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        out.extend_from_slice(&json);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        out.extend_from_slice(&bin);
        out
    }

    #[test]
    fn glb_bounds_span_the_positions() {
        let data = glb(&[[-1.0, 0.0, 0.25], [2.0, 3.0, -0.25], [0.0, -4.0, 0.0]]);
        assert_eq!(
            glb_bounds(&data),
            Some(([-1.0, -4.0, -0.25], [2.0, 3.0, 0.25]))
        );
        assert_eq!(glb_bounds(b"not a glb"), None);
    }

    /// The shipped tape reel is a disc in its X-Y plane: thinnest along Z.
    #[test]
    fn shipped_reel_is_thinnest_along_z() {
        let Some(root) = project_root() else { return };
        let Some((lo, hi)) = model_bounds(&root, "assets/models/tape_reel_cream.glb") else {
            return;
        };
        let extent = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
        assert!(extent[2] < extent[0] && extent[2] < extent[1], "{extent:?}");
    }
}
