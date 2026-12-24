//! A binary glTF's vertex bounds (`engine/logic_collision.py::
//! _read_model_bounds` for a `.glb`, which is `engine/glb_loader.py::
//! GLBLoader`'s `get_flattened_vertices`).
//!
//! Positions that are floats of the embedded buffer are read where they
//! lie; any other model (integer positions, `data:` buffers) through the
//! whole reader, [`fio_format::gltf::load`]. Not read: buffers in files of
//! their own, whose primitives have no geometry here as in
//! `fio_physics::model_mesh`. [`crate::model_cache::bounds`] keeps the
//! answer per file; `crate::obj_bounds` has the OBJ's.

use fio_format::gltf::Gltf;
use fio_json::Value;

use crate::obj_bounds::Bounds;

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
pub fn glb_bounds(data: &[u8]) -> Option<Bounds> {
    let (doc, blob) = chunks(data)?;
    match embedded_bounds(&doc, blob)? {
        Read::Done(bounds) => bounds,
        Read::Whole => {
            bounds_of(&fio_format::gltf::load(data, "", &mut fio_format::gltf::NoExternal).ok()?)
        }
    }
}

/// [`glb_bounds`] of a `.glb` already read: its document and buffer
/// ([`fio_format::gltf::open`]), and the model made of them, if one was.
pub(crate) fn read_bounds(
    doc: &Value,
    blob: Option<&[u8]>,
    model: Option<&Gltf>,
) -> Option<Bounds> {
    match embedded_bounds(doc, blob.unwrap_or(&[]))? {
        Read::Done(bounds) => bounds,
        Read::Whole => bounds_of(model?),
    }
}

/// The span of a model's positions; None with one that is no number.
fn bounds_of(model: &Gltf) -> Option<Bounds> {
    let mut span = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in model.primitives().flat_map(|p| &p.positions) {
        for (axis, v) in v.iter().enumerate() {
            if !v.is_finite() {
                return None;
            }
            span.0[axis] = span.0[axis].min(f64::from(*v));
            span.1[axis] = span.1[axis].max(f64::from(*v));
        }
    }
    (span.0[0] <= span.1[0]).then_some(span)
}

enum Read {
    Done(Option<Bounds>),
    /// Not all of it is floats of the embedded buffer.
    Whole,
}

/// A `.glb`'s document and buffer; `None`: no `.glb`.
fn chunks(data: &[u8]) -> Option<(Value, &[u8])> {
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
    Some((doc, blob))
}

/// The bounds of the positions that are floats of the embedded buffer
/// `blob`, read where they lie.
fn embedded_bounds(doc: &Value, blob: &[u8]) -> Option<Read> {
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
                return Some(Read::Whole);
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
                return Some(Read::Whole);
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
            let start = view_offset.saturating_add(acc_offset);
            let view_end = blob.len().min(view_offset.saturating_add(view_len));
            if count == 0 || view_end < start.saturating_add(ELEM) {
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
                        return Some(Read::Done(None));
                    }
                    lo[axis] = lo[axis].min(v);
                    hi[axis] = hi[axis].max(v);
                }
            }
            any = true;
        }
    }
    Some(Read::Done(
        any.then(|| (lo.map(f64::from), hi.map(f64::from))),
    ))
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

    /// `KHR_mesh_quantization`: 16-bit positions, padded to 8 bytes.
    #[test]
    fn integer_positions_are_read() {
        let json = br#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":16}],"bufferViews":[{"buffer":0,"byteLength":16,"byteStride":8}],"accessors":[{"bufferView":0,"componentType":5122,"count":2,"type":"VEC3"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]}  "#;
        let json = &json[..json.len() / 4 * 4];
        let bin: Vec<u8> = [-3i16, 0, 7, 0, 5, -9, 1, 0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let mut out = b"glTF".to_vec();
        for v in [
            2,
            (28 + json.len() + bin.len()) as u32,
            json.len() as u32,
            0x4E4F_534A,
        ] {
            out.extend(v.to_le_bytes());
        }
        out.extend(json);
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(0x004E_4942u32.to_le_bytes());
        out.extend(bin);
        assert_eq!(glb_bounds(&out), Some(([-3.0, -9.0, 1.0], [5.0, 0.0, 7.0])));
    }

    /// The shipped tape reel is a disc in its X-Y plane: thinnest along Z.
    #[test]
    fn shipped_reel_is_thinnest_along_z() {
        let mut assets = crate::assets::Assets::new(&crate::assets::default_project_root());
        let reel = "assets/models/tape_reel_cream.glb";
        let Some((lo, hi)) = crate::model_cache::bounds(&mut assets, reel) else {
            return;
        };
        let extent = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
        assert!(extent[2] < extent[0] && extent[2] < extent[1], "{extent:?}");
    }
}
