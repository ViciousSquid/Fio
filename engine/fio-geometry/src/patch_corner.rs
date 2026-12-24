//! Shift+6 (`engine/patch_corner_tex.py`): a Bevel takes its corner's
//! texture, lined up with the walls it runs between. The first wall's
//! mapping is carried along the curve, stretched by the little that makes
//! it arrive exactly on the second wall's (whole repeats are free). When
//! the walls' textures do not run on into each other at all (a box's X
//! faces lie theirs on its side), the curve continues the upright one.

use fio_json::{Map, Value};
use fio_math::{det, DVec3};

use crate::brush::{brush_has_geometry, get_convex, Solve};
use crate::convex::{face_uv_projection_of, natural_repeats};
use crate::faces::{self, Material, MaterialEdit};
use crate::kernel::{cross, dot};
use crate::patch::{self, FACE_KEY, KEY};
use crate::patch_mesh::tessellate;
use crate::patch_tools::pair_value;
use crate::planes::render_uv_axes;
use crate::py;

/// How far a wall face may be from the Bevel's edge.
const TOUCH: f64 = 0.5;
/// The stretch along the curve is kept within this.
const MAX_STRETCH: f64 = 1.5;
/// Textures a corner never lends a curve.
const NOT_A_SURFACE: [&str; 6] = ["caulk", "nodraw", "skip", "trigger", "clip", "gravity"];

/// A texture's size in pixels by name.
pub type TextureSize<'a> = &'a dyn Fn(&str) -> (f64, f64);

/// One brush face's texture as drawn: repeats `u = m[0] . p + c[0]`,
/// `v = m[1] . p + c[1]`, and its plane.
#[derive(Clone, Debug)]
pub struct FaceMap {
    pub texture: String,
    pub m: [DVec3; 2],
    pub c: [f64; 2],
    pub normal: DVec3,
    pub offset: f64,
}

impl FaceMap {
    fn along(&self, d: DVec3) -> [f64; 2] {
        [dot(self.m[0], d), dot(self.m[1], d)]
    }
    fn at(&self, p: DVec3) -> [f64; 2] {
        let a = self.along(p);
        [a[0] + self.c[0], a[1] + self.c[1]]
    }
}

/// The face's base coordinates `a . p + b`, turned about the middle, scaled
/// and shifted by its material, as the renderer has it.
fn finish(material: Material, a: [DVec3; 2], b: [f64; 2], extent: (f64, f64), size: TextureSize, normal: DVec3, offset: f64) -> FaceMap {
    let scale = if material.natural {
        natural_repeats(extent.0, extent.1, size(&material.texture))
    } else {
        material.uv_scale.unwrap_or((1.0, 1.0))
    };
    let (s, c) = det::sin_cos(material.uv_angle.to_radians());
    let m = [(a[0] * c - a[1] * s) * scale.0, (a[0] * s + a[1] * c) * scale.1];
    let (b0, b1) = (b[0] - 0.5, b[1] - 0.5);
    let c = [
        scale.0 * (c * b0 - s * b1 + 0.5) + material.uv_shift.0,
        scale.1 * (s * b0 + c * b1 + 0.5) + material.uv_shift.1,
    ];
    FaceMap { texture: material.texture, m, c, normal, offset }
}

/// Every face of a brush (`face_maps`).
pub fn face_maps(brush: &Map, size: TextureSize) -> Vec<FaceMap> {
    if brush_has_geometry(brush) {
        let Some(convex) = get_convex(brush, &Solve).filter(|c| c.is_valid()) else { return Vec::new() };
        let materials = faces::convex_materials(&convex, py::truthy(brush, "texture_tiling"));
        return convex
            .faces()
            .zip(materials)
            .map(|(f, material)| {
                let p = face_uv_projection_of(&convex, f.index);
                let (u, v) = f.uv_axes.unwrap_or_else(|| render_uv_axes(f.normal));
                let verts = convex.verts();
                let mean = f.indices.iter().fold(0.0, |s, &i| s + dot(f.normal, verts[i as usize])) / f.indices.len() as f64;
                finish(material, [u / p.eu, v / p.ev], [-p.u0 / p.eu, -p.v0 / p.ev], (p.eu, p.ev), size, f.normal, mean)
            })
            .collect();
    }
    // A box: the cube's own layout, so its X faces carry the texture turned
    // on its side, as they draw.
    let pos = py::pos_of(brush);
    let mut s = py::size_of(brush);
    for i in 0..3 {
        if !(s[i].abs() > 1e-9) {
            s[i] = 1e-9;
        }
    }
    let (x, y, z) = (DVec3::new(1.0 / s.x, 0.0, 0.0), DVec3::new(0.0, 1.0 / s.y, 0.0), DVec3::new(0.0, 0.0, -1.0 / s.z));
    [
        ("south", [x, y], (0, 1), 2, -1.0),
        ("north", [x, y], (0, 1), 2, 1.0),
        ("west", [y, z], (2, 1), 0, -1.0),
        ("east", [y, z], (2, 1), 0, 1.0),
        ("down", [x, z], (0, 2), 1, -1.0),
        ("top", [x, z], (0, 2), 1, 1.0),
    ]
    .into_iter()
    .map(|(key, a, (eu, ev), axis, sign)| {
        let b = [0.5 - dot(a[0], pos), 0.5 - dot(a[1], pos)];
        let mut n = DVec3::ZERO;
        n[axis] = sign;
        let offset = dot(n, pos) + 0.5 * s[axis].abs();
        finish(faces::box_material(brush, key), a, b, (s[eu].abs(), s[ev].abs()), size, n, offset)
    })
    .collect()
}

fn could_be_wall(b: &Map) -> bool {
    const NOT: [&str; 7] =
        ["is_trigger", "is_mover", "is_door", "is_physics", "is_gravity_volume", "is_section", "hidden"];
    !patch::is_curve(b)
        && b.get("operation").and_then(Value::as_str) != Some("subtract")
        && !NOT.iter().any(|k| py::truthy(b, k))
}

fn inside(brush: &Map, points: &[DVec3; 3]) -> bool {
    if brush_has_geometry(brush) {
        return get_convex(brush, &Solve)
            .filter(|c| c.is_valid())
            .is_some_and(|c| points.iter().all(|p| c.contains_point(*p, TOUCH)));
    }
    let (pos, half) = (py::pos_of(brush), py::size_of(brush).abs() * 0.5 + DVec3::splat(TOUCH));
    points.iter().all(|p| {
        let d = (*p - pos).abs();
        d.x <= half.x && d.y <= half.y && d.z <= half.z
    })
}

/// The face of one of `brushes` these points rest on, facing `normal`.
fn wall_face<'a>(brushes: impl Iterator<Item = &'a Map>, points: [DVec3; 3], normal: DVec3, size: TextureSize) -> Option<FaceMap> {
    let lo = points[0].min(points[1]).min(points[2]);
    let hi = points[0].max(points[1]).max(points[2]);
    for b in brushes {
        if !could_be_wall(b) {
            continue;
        }
        // A cheap first look at its bounds.
        let [cx, cy, cz, hx, hy, hz] = crate::placement::world_box(b, &Solve, None);
        let near = [(cx, hx), (cy, hy), (cz, hz)]
            .iter()
            .enumerate()
            .all(|(i, (c, h))| c - h.abs() - TOUCH <= hi[i] && c + h.abs() + TOUCH >= lo[i]);
        if !near || !inside(b, &points) {
            continue;
        }
        let face = face_maps(b, size).into_iter().find(|f| {
            dot(f.normal, normal) >= 0.999 && points.iter().all(|p| (dot(*p, f.normal) - f.offset).abs() <= TOUCH)
        });
        if face.is_some() {
            return face;
        }
    }
    None
}

/// How much a mapping's texture stands up the wall (1) rather than lying on
/// its side (0).
fn upright(along: [f64; 2], up: [f64; 2]) -> f64 {
    let total = along[0].abs() + along[1].abs() + up[0].abs() + up[1].abs();
    if total < 1e-12 {
        0.0
    } else {
        (up[1].abs() + along[0].abs()) / total
    }
}

/// The mapping that continues a corner's texture across a Bevel.
#[derive(Clone, Debug, PartialEq)]
pub struct CornerMap {
    pub texture: String,
    pub scale: (f64, f64),
    pub shift: (f64, f64),
    pub angle: f64,
}

/// `corner_mapping`: `None` when the curve's two ends do not rest on walls
/// showing the same texture. `brushes` need not leave the curve out.
pub fn corner_mapping<'a>(curve: &Map, brushes: impl Iterator<Item = &'a Map> + Clone, size: TextureSize) -> Option<CornerMap> {
    let g = patch::world_grid(curve).filter(|g| g.is_patch() && g.width == 3)?;
    let (a, c, b) = (g.at(0, 0), g.at(0, 1), g.at(0, 2));
    let (top, top_b) = (g.at(g.height - 1, 0), g.at(g.height - 1, 2));
    let unit = |v: DVec3| {
        let l = v.length();
        (l >= 1e-6).then(|| v / l)
    };
    let up = unit(top - a)?;
    let (t_a, t_b) = (unit(c - a)?, unit(b - c)?);
    // Each wall faces the room: away from the corner, toward the other end.
    let facing = |t: DVec3, to: DVec3| {
        let n = cross(t, up);
        if dot(to, n) > 0.0 {
            n
        } else {
            -n
        }
    };
    let wall_a = wall_face(brushes.clone(), [a, top, (a + top) * 0.5], facing(t_a, b - a), size)?;
    let wall_b = wall_face(brushes, [b, top_b, (b + top_b) * 0.5], facing(t_b, a - b), size)?;
    let name = wall_a.texture.to_lowercase();
    if wall_a.texture != wall_b.texture || name.is_empty() || NOT_A_SURFACE.iter().any(|w| name.contains(w)) {
        return None;
    }
    let (eu, ev) = tessellate(curve.get(KEY)?.as_object()?, None)?.extent;
    // One wall's texture carried along the curve, as a map of (distance
    // along it, up it): T = s * g_s + y * g_y + origin.
    let (along_a, up_a) = (wall_a.along(t_a), wall_a.along(up));
    let (along_b, up_b) = (wall_b.along(t_b), wall_b.along(up));
    let most = [along_a, up_a].concat().iter().fold(1e-12f64, |m, v| m.max(v.abs()));
    let near = |a: [f64; 2], b: [f64; 2]| (0..2).all(|i| (a[i] - b[i]).abs() <= 1e-3 * most);
    let continuous = near(along_a, along_b) && near(up_a, up_b);
    let (mut g_s, g_y, origin) = if continuous || upright(along_a, up_a) >= upright(along_b, up_b) {
        (along_a, up_a, wall_a.at(a))
    } else {
        let at = wall_b.at(b);
        (along_b, up_b, [at[0] - along_b[0] * eu, at[1] - along_b[1] * eu])
    };
    if continuous && g_s[0] * g_s[0] + g_s[1] * g_s[1] > 1e-12 {
        // The stretch along the curve that lands on wall B's texture, give
        // or take whole repeats.
        let at = wall_b.at(b);
        let reach = g_s.map(|v| v * eu);
        let target: [f64; 2] = std::array::from_fn(|i| {
            let landing = at[i] - origin[i];
            landing + (reach[i] - landing).round_ties_even()
        });
        let k = (target[0] * reach[0] + target[1] * reach[1]) / (reach[0] * reach[0] + reach[1] * reach[1]);
        if (1.0 / MAX_STRETCH..=MAX_STRETCH).contains(&k) {
            g_s = g_s.map(|v| v * k);
        }
    }
    // As the shader's transform of the 0..1 coordinates: scale, then turn.
    let k = [[g_s[0] * eu, g_y[0] * ev], [g_s[1] * eu, g_y[1] * ev]];
    let angle = det::atan2(k[1][0], k[1][1]);
    let (s, c) = det::sin_cos(angle);
    let sy = det::hypot(k[1][0], k[1][1]);
    let sx = k[0][0] * c - k[0][1] * s;
    if sx.abs() < 1e-9 || sy < 1e-9 {
        return None;
    }
    let shift = |scale: f64, middle: f64, origin: f64| {
        let v = origin - scale * (middle + 0.5);
        v - v.floor() // whole repeats do not show
    };
    Some(CornerMap {
        texture: wall_a.texture,
        scale: (sx, sy),
        shift: (shift(sx, -0.5 * c + 0.5 * s, origin[0]), shift(sy, -0.5 * s - 0.5 * c, origin[1])),
        angle: angle.to_degrees(),
    })
}

/// `match_corner`: give `curve` its corner's texture. Whether it was.
pub fn match_corner<'a>(curve: &mut Map, brushes: impl Iterator<Item = &'a Map> + Clone, size: TextureSize) -> bool {
    let Some(m) = corner_mapping(curve, brushes, size) else { return false };
    let edit = MaterialEdit {
        texture: Some(Value::Str(m.texture)),
        uv_scale: Some(pair_value(m.scale)),
        uv_shift: Some(pair_value(m.shift)),
        uv_angle: Some(Value::Float(m.angle)),
        uv_natural: Some(Value::Bool(false)),
    };
    faces::set_face_material(curve, FACE_KEY, &edit)
}
