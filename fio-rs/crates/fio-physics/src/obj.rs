//! A Wavefront OBJ's text, read once for everyone who needs the model: the
//! renderer (`fio-app::model_obj`), collision ([`crate::model_mesh`]) and
//! bounds (`fio_sim::obj_bounds`).
//!
//! Python reference: `engine/obj_loader.py` (`OBJLoader.load_text`,
//! `_resolve_index`, `up_axis_tag`, `scale_tag`, `detect_up_axis`).
//!
//! Precision as Python's: coordinates parse to `f64`, and the up-axis turn
//! and the scale tag apply in `f64`. What each reader narrows, it narrows
//! itself.

use std::collections::HashMap;

use crate::collision_simplify::V3;

/// `MAX_OBJ_TRIANGLES`, `MAX_OBJ_VERTEX_RECORDS`.
pub const MAX_OBJ_TRIANGLES: usize = 4_000_000;
pub const MAX_OBJ_VERTEX_RECORDS: usize = 6_000_000;
/// The most materials drawn (Rust only): each is a draw of its own.
pub const MAX_MATERIALS: usize = fio_format::gltf::MAX_MATERIALS;

fn tag_text(comment: &str) -> String {
    comment
        .trim_start_matches('#')
        .trim()
        .to_lowercase()
        .replace(' ', "")
}

/// `up_axis_tag(comment)`.
pub fn up_axis_tag(comment: &str) -> Option<char> {
    let value = tag_text(comment).strip_prefix("fio:up=")?.chars().next()?;
    matches!(value, 'y' | 'z').then_some(value)
}

/// `scale_tag(comment)`: `[0-9]*\.?[0-9]+(?:[eE][-+]?[0-9]+)?` at the start.
pub fn scale_tag(comment: &str) -> Option<f64> {
    let text = tag_text(comment);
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

/// The lowest and highest of some vertices, axis by axis.
pub type Span = (V3, V3);

/// Widen `span` to hold `v`.
#[inline]
pub fn widen(span: &mut Span, v: &V3) {
    for k in 0..3 {
        span.0[k] = span.0[k].min(v[k]);
        span.1[k] = span.1[k].max(v[k]);
    }
}

/// A span that holds nothing yet.
pub const NOTHING: Span = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);

/// `detect_up_axis(vertices, tag) == 'z'`, from the vertices' span
/// ([`NOTHING`] for none).
pub fn is_z_up(span: &Span, tag: Option<char>) -> bool {
    if let Some(t) = tag {
        return t == 'z';
    }
    let ((_, y_lo, z_lo), (_, y_hi, z_hi)) = (span.0.into(), span.1.into());
    let (y_size, z_size): (f64, f64) = (y_hi - y_lo, z_hi - z_lo);
    if z_size <= 0.0 || y_size <= 0.0 {
        return false;
    }
    let stands_on_z = z_lo.abs() <= 0.01 * z_size;
    let stands_on_y = y_lo.abs() <= 0.01 * y_size;
    let hangs_below_y = y_lo < -0.01 * y_size;
    let deep_along_z = z_size >= 0.5 * y_size;
    stands_on_z && !stands_on_y && hangs_below_y && deep_along_z
}

/// A coordinate, 0 where it is no finite `f32` (Rust only: "nan", "inf" and
/// what is too large for the mesh).
#[inline]
pub fn finite(v: f64) -> f64 {
    if (v as f32).is_finite() {
        v
    } else {
        0.0
    }
}

/// Python's `float(text)`, [`finite`]. (What `parse` takes, Python takes and
/// reads the same; Python also takes digits grouped by `_`.)
#[inline]
fn float(text: &str) -> Option<f64> {
    let v = match text.parse::<f64>() {
        Ok(v) => v,
        Err(_) => fio_geometry::py::py_float_str(text)?,
    };
    Some(finite(v))
}

/// `OBJLoader._resolve_index(value, length)`: 0-based, `-1` when missing,
/// zero or out of range.
fn resolve_index(value: &str, length: usize) -> i32 {
    let index = match value.parse::<i64>() {
        Ok(i) => i,
        Err(_) => match fio_geometry::py::py_int_str(value) {
            Some(i) => i,
            None => return -1,
        },
    };
    let length = length as i64;
    let index = match index {
        i if i > 0 => i - 1,
        i if i < 0 => length + i,
        _ => return -1,
    };
    // (Fits: a table holds at most `MAX_OBJ_VERTEX_RECORDS`.)
    if (0..length).contains(&index) {
        index as i32
    } else {
        -1
    }
}

/// What `OBJLoader.load_text` leaves: the tables (tags applied), the faces
/// packed, and the material library's name.
#[derive(Debug, Default)]
pub struct Obj {
    pub vertices: Vec<V3>,
    pub texcoords: Vec<[f64; 2]>,
    pub normals: Vec<V3>,
    /// `(v, vt, vn)` per corner, flat; -1 where missing.
    pub corners: Vec<[i32; 3]>,
    /// Face k's corners are `starts[k]..starts[k + 1]`.
    pub starts: Vec<u32>,
    /// Per face, its material (an index into `material_names`).
    pub face_material: Vec<u32>,
    /// In order of first use by a face (None: before any `usemtl`).
    pub material_names: Vec<Option<String>>,
    pub mtllib: Option<String>,
    /// More materials than are drawn ([`MAX_MATERIALS`]): it collides, and
    /// its faces' materials are not kept.
    pub too_many_materials: bool,
    /// The vertices' span as the file gives them, before the tags; None
    /// where bounds, which read less than Python's loader does, may see the
    /// file otherwise and must read the text themselves.
    pub span: Option<Span>,
    pub up_tag: Option<char>,
    pub scale: Option<f64>,
}

/// `OBJLoader.load_text`. None where Python's returns False (over a cap).
pub fn parse(text: &str) -> Option<Obj> {
    let mut d = Obj {
        starts: vec![0],
        ..Default::default()
    };
    let mut records = 0usize;
    let mut triangles = 0usize;
    let mut current: Option<String> = None;
    let mut material_id: Option<u32> = None;
    let mut ids: HashMap<Option<String>, u32> = HashMap::new();
    let mut span = NOTHING;
    let mut plain = true;
    // newline=None: \n, \r\n and \r alike.
    for raw in text.split(['\n', '\r']) {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        // Bounds part words at spaces and tabs alone.
        let odd = || raw.bytes().any(|b| b >= 0x80 || b == 0x0B || b == 0x0C);
        if line.starts_with('#') {
            plain = plain && !odd();
            d.up_tag = up_axis_tag(line).or(d.up_tag);
            d.scale = scale_tag(line).or(d.scale);
            continue;
        }
        let mut words = line.split_whitespace();
        let Some(keyword) = words.next() else {
            continue;
        };
        if matches!(keyword, "v" | "vt" | "vn") {
            records += 1;
            if records > MAX_OBJ_VERTEX_RECORDS {
                return None;
            }
        }
        match keyword {
            "v" => {
                plain = plain && !odd();
                let (Some(x), Some(y), Some(z)) = (words.next(), words.next(), words.next()) else {
                    continue;
                };
                // (Bounds have none for a coordinate they cannot read, and
                // do not know `_`.)
                plain = plain && ![x, y, z].iter().any(|t| t.contains('_'));
                d.vertices.push(match (float(x), float(y), float(z)) {
                    (Some(x), Some(y), Some(z)) => [x, y, z],
                    _ => {
                        plain = false;
                        [0.0; 3]
                    }
                });
                widen(&mut span, &d.vertices[d.vertices.len() - 1]);
            }
            "vt" => {
                if let (Some(u), Some(v)) = (words.next(), words.next()) {
                    d.texcoords.push(match (float(u), float(v)) {
                        (Some(u), Some(v)) => [u, v],
                        _ => [0.0; 2],
                    });
                }
            }
            "vn" => {
                if let (Some(x), Some(y), Some(z)) = (words.next(), words.next(), words.next()) {
                    d.normals.push(match (float(x), float(y), float(z)) {
                        (Some(x), Some(y), Some(z)) => [x, y, z],
                        _ => [0.0; 3],
                    });
                }
            }
            "f" => {
                let first = d.corners.len();
                let (nv, nt, nn) = (d.vertices.len(), d.texcoords.len(), d.normals.len());
                for word in words {
                    let mut it = word.split('/');
                    let mut index = |n| match it.next() {
                        Some(t) if !t.is_empty() => resolve_index(t, n),
                        _ => -1,
                    };
                    d.corners.push([index(nv), index(nt), index(nn)]);
                }
                let n = d.corners.len() - first;
                if n < 3 {
                    d.corners.truncate(first);
                    continue;
                }
                triangles += n - 2;
                if triangles > MAX_OBJ_TRIANGLES {
                    return None;
                }
                d.starts.push(d.corners.len() as u32);
                if d.too_many_materials {
                    continue;
                }
                let id = *material_id.get_or_insert_with(|| {
                    *ids.entry(current.clone()).or_insert_with(|| {
                        d.material_names.push(current.clone());
                        (d.material_names.len() - 1) as u32
                    })
                });
                d.face_material.push(id);
                if ids.len() > MAX_MATERIALS {
                    d.too_many_materials = true;
                    d.face_material = Vec::new();
                    d.material_names = Vec::new();
                }
            }
            "usemtl" => {
                let name = words.collect::<Vec<_>>().join(" ");
                if !name.is_empty() {
                    current = Some(name);
                    material_id = None;
                }
            }
            "mtllib" => {
                let name = words.collect::<Vec<_>>().join(" ");
                if !name.is_empty() {
                    d.mtllib = Some(name);
                }
            }
            _ => {}
        }
    }
    d.span = plain.then_some(span);
    if is_z_up(&span, d.up_tag) {
        for v in d.vertices.iter_mut().chain(d.normals.iter_mut()) {
            *v = [v[0], v[2], -v[1]];
        }
    }
    if let Some(s) = d.scale.filter(|s| *s != 1.0) {
        for v in d.vertices.iter_mut() {
            *v = [v[0] * s, v[1] * s, v[2] * s];
        }
    }
    // Held until every reader has had it: no more than it holds.
    d.vertices.shrink_to_fit();
    d.texcoords.shrink_to_fit();
    d.normals.shrink_to_fit();
    d.corners.shrink_to_fit();
    d.starts.shrink_to_fit();
    d.face_material.shrink_to_fit();
    Some(d)
}

impl Obj {
    /// Every face fanned into `(0, k, k + 1)`, in file order, as places in
    /// [`Obj::corners`], with the face they are of.
    pub fn fans(&self) -> impl Iterator<Item = (usize, [usize; 3])> + '_ {
        self.starts.windows(2).enumerate().flat_map(|(k, w)| {
            let (first, end) = (w[0] as usize, w[1] as usize);
            (first + 1..end.saturating_sub(1)).map(move |j| (k, [first, j, j + 1]))
        })
    }

    /// Each triangle's vertices (`-1` where an index does not resolve).
    pub fn vertex_triangles(&self) -> Vec<[i64; 3]> {
        self.fans()
            .map(|(_, t)| t.map(|c| i64::from(self.corners[c][0])))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_and_indices() {
        assert_eq!(scale_tag("# fio:scale=0.5556"), Some(0.5556));
        assert_eq!(scale_tag("# fio:scale=1e-3x"), Some(0.001));
        assert_eq!(scale_tag("# fio:scale=abc"), None);
        assert_eq!(resolve_index("-1", 4), 3);
        assert_eq!(resolve_index("5", 4), -1);
        assert_eq!(resolve_index("", 4), -1);
        // As Python's `int` reads them.
        assert_eq!(resolve_index("+1_0", 12), 9);
        assert_eq!(resolve_index("99999999999999999999", 4), -1);
    }

    /// With more materials than are drawn, the model still collides.
    #[test]
    fn too_many_materials_keep_their_triangles() {
        let mut text = String::from("v 0 0 0\nv 1 0 0\nv 0 1 0\n");
        for i in 0..MAX_MATERIALS + 2 {
            text += &format!("usemtl m{i}\nf 1 2 3\n");
        }
        let d = parse(&text).unwrap();
        assert!(d.too_many_materials && d.material_names.is_empty());
        assert_eq!(d.vertex_triangles().len(), MAX_MATERIALS + 2);
    }
}
