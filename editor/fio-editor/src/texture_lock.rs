//! Texture Lock (Rust only). On, as Fio has always been, a brush's textures
//! go with it: they move, turn and stretch as it does. Off, they keep their
//! place in the world while the brush is moved or resized over them.
//!
//! A face is drawn with `uv = scale * turn(base - 1/2) + scale/2 + shift`,
//! where `base` runs 0 to 1 across the face. So the mapping that draws every
//! point of the plane as before is worked out from the face's old and new
//! base alone, whatever changed the brush.

use crate::editor::Editor;
use crate::face_texture::{get_transform, is_tool_face, set_transform, Set, DEFAULT_TEXTURE_SIZE};
use fio_geometry::brush::{self, Solve};
use fio_geometry::planes::render_uv_axes;
use fio_geometry::py;
use fio_json::Map;
use fio_math::DVec3;
use fio_world::Handle;
use std::collections::HashMap;

/// Texture name -> its pixels, for the faces at natural size.
pub type Sizes = HashMap<String, (f64, f64)>;

/// A face's base coordinates as functions of a point:
/// `(dot(p, a) + a0, dot(p, b) + b0)`; `a` and `b` are at right angles.
struct Base {
    a: DVec3,
    a0: f64,
    b: DVec3,
    b0: f64,
}

/// Every face's base, by its key (as `mapview::brush_mesh` has them).
fn bases(rec: &Map) -> Vec<(String, Base)> {
    let Some(shape) = brush::get_shape(rec, &Solve).filter(|s| s.is_valid()) else {
        return Vec::new();
    };
    let convex = brush::brush_has_geometry(rec);
    let (pos, size) = (py::pos_of(rec), py::size_of(rec));
    let axis = |k: usize, sign: f64| {
        let mut v = DVec3::ZERO;
        v[k] = sign / size[k];
        (v, 0.5 - v.dot(pos))
    };
    let of = |face: fio_geometry::convex::Face<'_>| {
        let ((a, a0), (b, b0)) = if convex {
            let (u, v) = face.uv_axes.unwrap_or_else(|| render_uv_axes(face.normal));
            let along = |axis: DVec3| {
                let at = face
                    .indices
                    .iter()
                    .map(|&i| shape.mesh.verts[i as usize].dot(axis));
                let (lo, hi) = at.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), x| {
                    (l.min(x), h.max(x))
                });
                let extent = (hi - lo).max(1e-6);
                (axis * (1.0 / extent), -lo / extent)
            };
            (along(u), along(v))
        } else {
            match face.tag_str().unwrap_or("") {
                "south" | "north" => (axis(0, 1.0), axis(1, 1.0)),
                "west" | "east" => (axis(1, 1.0), axis(2, -1.0)),
                _ => (axis(0, 1.0), axis(2, -1.0)),
            }
        };
        (face.key(), Base { a, a0, b, b0 })
    };
    shape
        .faces()
        .filter(|f| f.indices.len() >= 3)
        .map(of)
        .collect()
}

/// `rec`'s textures put back where `before` had them in the world. A face
/// that now lies another way keeps its own, and so do tool textures (always
/// at natural size) and curves.
pub fn hold(before: &Map, rec: &mut Map, sizes: &Sizes) {
    if brush::is_curve(before) || brush::is_curve(rec) {
        return;
    }
    let mut now: HashMap<String, Base> = bases(rec).into_iter().collect();
    for (key, old) in bases(before) {
        let Some(new) = now.remove(&key) else {
            continue;
        };
        if is_tool_face(before, &key) {
            continue;
        }
        // The old base of a point from its new one: `l * base + k`.
        let row = |v: DVec3, v0: f64| -> Option<([f64; 2], f64)> {
            let l = [
                v.dot(new.a) / new.a.dot(new.a),
                v.dot(new.b) / new.b.dot(new.b),
            ];
            let left = v - new.a * l[0] - new.b * l[1];
            let flat = left.dot(left) <= 1e-12 * v.dot(v);
            flat.then_some((l, v0 - l[0] * new.a0 - l[1] * new.b0))
        };
        let (Some((lu, ku)), Some((lv, kv))) = (row(old.a, old.a0), row(old.b, old.b0)) else {
            continue;
        };
        let texture = get_transform(before, &key, None).texture;
        let size = texture
            .and_then(|t| sizes.get(&t).copied())
            .unwrap_or(DEFAULT_TEXTURE_SIZE);
        let was = get_transform(before, &key, Some(size));
        let turn = |scale: (f64, f64), angle: f64| {
            let (s, c) = fio_math::det::sin_cos(angle.to_radians());
            [[scale.0 * c, -scale.0 * s], [scale.1 * s, scale.1 * c]]
        };
        let m = turn(was.scale, was.angle);
        let want = m.map(|r| [r[0] * lu[0] + r[1] * lv[0], r[0] * lu[1] + r[1] * lv[1]]);
        let near = |a: [[f64; 2]; 2]| {
            (0..2).all(|i| {
                (0..2).all(|k| (a[i][k] - want[i][k]).abs() <= 1e-9 * (1.0 + want[i][k].abs()))
            })
        };

        // What Natural makes of the face's new size may be it already.
        let grown = get_transform(rec, &key, Some(size)).scale;
        let (scale, angle, natural) = if near(m) && !was.natural {
            (was.scale, was.angle, false)
        } else if was.natural
            && get_transform(rec, &key, None).natural
            && near(turn(grown, was.angle))
        {
            (grown, was.angle, true)
        } else {
            let length = |r: [f64; 2]| (r[0] * r[0] + r[1] * r[1]).sqrt();
            let (mut su, mut sv) = (length(want[0]), length(want[1]));
            if su < 1e-12 || sv < 1e-12 {
                continue;
            }
            su = su.copysign(was.scale.0);
            let (c, s) = (want[0][0] / su, -want[0][1] / su);
            sv = sv.copysign(want[1][0] * s + want[1][1] * c);
            ((tidy(su), tidy(sv)), tidy(fio_math::det::atan2(s, c).to_degrees()), false)
        };
        // The point in the middle of the new face is drawn as it was.
        let b = [
            (lu[0] + lu[1]) / 2.0 + ku - 0.5,
            (lv[0] + lv[1]) / 2.0 + kv - 0.5,
        ];
        let shift = |i: usize, was_scale: f64, was_shift: f64, scale: f64| {
            let v = m[i][0] * b[0] + m[i][1] * b[1] + (was_scale - scale) / 2.0 + was_shift;
            // A whole number of repeats more or less looks the same.
            if (v - was_shift).abs() <= 1e-9 {
                was_shift
            } else {
                tidy(tidy(v).rem_euclid(1.0))
            }
        };
        let shift = (
            shift(0, was.scale.0, was.shift.0, scale.0),
            shift(1, was.scale.1, was.shift.1, scale.1),
        );
        let set = Set {
            shift: Some(shift),
            scale: Some(scale),
            angle: Some(angle),
            natural: Some(natural),
            texture: None,
        };
        let untouched = get_transform(before, &key, None);
        if near(m) && shift == was.shift && !natural && get_transform(rec, &key, None) == untouched
        {
            continue;
        }
        set_transform(rec, &key, &set);
    }
}

/// Without a float's last noise, which would show in the Surface Inspector.
fn tidy(v: f64) -> f64 {
    (v * 1e9).round() / 1e9
}

impl Editor {
    /// [`Editor::edit_brush`] for a move or a resize: with Texture Lock off
    /// the textures stay where they are.
    pub(crate) fn reshape_brush(&mut self, h: Handle, f: impl FnOnce(&mut Map)) -> bool {
        if self.texture_lock {
            return self.edit_brush(h, f);
        }
        let sizes = std::mem::take(&mut self.texture_sizes);
        let changed = self.edit_brush(h, |r| {
            let before = r.clone();
            f(r);
            hold(&before, r, &sizes);
        });
        self.texture_sizes = sizes;
        changed
    }

    /// The textures whose size [`hold`] will ask for: those of the selected
    /// brushes and their groups at natural size.
    pub fn natural_textures(&self) -> Vec<String> {
        let mut names = Vec::new();
        for o in self.with_mates(&self.selection) {
            let fio_world::ObjectRef::Brush(h) = o else {
                continue;
            };
            let Some(rec) = self.world.brushes.record(h) else {
                continue;
            };
            if rec.get("uv_natural").is_none() && !brush::brush_has_geometry(rec) {
                continue;
            }
            for (key, _) in bases(rec) {
                let t = get_transform(rec, &key, None);
                names.extend(t.texture.filter(|_| t.natural));
            }
        }
        names.sort();
        names.dedup();
        names
    }
}

/// Whether a brush field, set alone, moves or resizes it.
pub(crate) fn reshapes(key: &str) -> bool {
    matches!(key, "pos" | "size")
}
