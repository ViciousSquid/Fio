//! The player's passes over triangle-mesh proxies (`engine/player.py`): the
//! module-level helpers (`_point_in_triangle`, `_closest_point_on_triangle`,
//! `_closest_point_on_triangle_xz`, `_oriented_triangle_normal`,
//! `_model_triangle_contact_normal`, `_ground_slide_normal`,
//! `_intersect_swept_sphere_triangle`) and the `Player` methods
//! `_has_headroom` (mesh branch), `_try_step_up_model_meshes`,
//! `_sweep_model_triangle_meshes`, `_find_model_mesh_support`,
//! `_model_mesh_ground_beneath`, `_capsule_reach`,
//! `_model_mesh_max_penetration`, `_convex_max_penetration`,
//! `_resolve_model_triangle_meshes` and `_push_out_of_boxes`.
//!
//! Everything here is Python-float (`f64`) arithmetic on tuples except where
//! the Python builds a `glm.vec3` (the hull boxes, the sweep's sphere start,
//! movement and returned normal), which round to `f32` at exactly those
//! points. Nothing allocates: triangle selections are iterators over the
//! proxy, the three capsule spheres are fixed arrays.

use fio_math::Vec3;
use fio_world::Handle;

use super::{Player, Reach, ShapeEntry};
use crate::constants::PM_GROUND_NORMAL;
use crate::grid::Collider;
use crate::mesh::MeshProxy;
use crate::num::{rd, st, v3};
use crate::rules::{py_max, py_min};

/// `_REACH_PAD`.
const REACH_PAD: f64 = 1e-2;

type P3 = [f64; 3];

#[inline]
fn sub(u: P3, v: P3) -> P3 {
    [u[0] - v[0], u[1] - v[1], u[2] - v[2]]
}

#[inline]
fn dot(u: P3, v: P3) -> f64 {
    u[0] * v[0] + u[1] * v[1] + u[2] * v[2]
}

#[inline]
fn scale(v: P3, a: f64) -> P3 {
    [v[0] * a, v[1] * a, v[2] * a]
}

#[inline]
fn add(u: P3, v: P3) -> P3 {
    [u[0] + v[0], u[1] + v[1], u[2] + v[2]]
}

#[inline]
fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Python's `sum(v * v for v in t)`: `((0 + a) + b) + c`.
#[inline]
fn sum_sq(v: P3) -> f64 {
    (0.0 + v[0] * v[0]) + v[1] * v[1] + v[2] * v[2]
}

/// Python's `sum(a[i] * b[i] for i in range(3))`.
#[inline]
fn sum_dot(a: P3, b: P3) -> f64 {
    (0.0 + a[0] * b[0]) + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn tri_box(v: &[P3; 3]) -> (P3, P3) {
    let mut lo = [0.0; 3];
    let mut hi = [0.0; 3];
    for k in 0..3 {
        lo[k] = py_min(py_min(v[0][k], v[1][k]), v[2][k]);
        hi[k] = py_max(py_max(v[0][k], v[1][k]), v[2][k]);
    }
    (lo, hi)
}

/// `_point_in_triangle(p, a, b, c)`.
pub(crate) fn point_in_triangle(p: P3, a: P3, b: P3, c: P3) -> bool {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let n = cross(ab, ac);
    let d = dot(n, n);
    if d < 0.0001 {
        return false;
    }
    let w = dot(cross(ab, ap), n) / d;
    let v = dot(cross(ap, ac), n) / d;
    let u = 1.0 - w - v;
    u >= -0.001 && v >= -0.001 && w >= -0.001
}

/// `_closest_point_on_triangle(p, a, b, c)`.
pub(crate) fn closest_point_on_triangle(p: P3, a: P3, b: P3, c: P3) -> P3 {
    let closest_on_segment = |start: P3, end: P3| -> P3 {
        let edge = sub(end, start);
        let length_sq = dot(edge, edge);
        if length_sq <= 1e-20 {
            return start;
        }
        let t = py_max(0.0, py_min(1.0, dot(sub(p, start), edge) / length_sq));
        [
            start[0] + edge[0] * t,
            start[1] + edge[1] * t,
            start[2] + edge[2] * t,
        ]
    };
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let bc = sub(c, b);
    let n = cross(ab, ac);
    let area_sq = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
    let edge_scale_sq = py_max(py_max(py_max(dot(ab, ab), dot(ac, ac)), dot(bc, bc)), 1.0);
    if area_sq <= 1e-16 * edge_scale_sq * edge_scale_sq {
        let cands = [
            closest_on_segment(a, b),
            closest_on_segment(b, c),
            closest_on_segment(c, a),
        ];
        let mut best = cands[0];
        let mut best_d = dot(sub(p, best), sub(p, best));
        for q in &cands[1..] {
            let d = dot(sub(p, *q), sub(p, *q));
            if d < best_d {
                best = *q;
                best_d = d;
            }
        }
        return best;
    }
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [a[0] + ab[0] * v, a[1] + ab[1] * v, a[2] + ab[2] * v];
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [a[0] + ac[0] * w, a[1] + ac[1] * w, a[2] + ac[2] * w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [b[0] + bc[0] * w, b[1] + bc[1] * w, b[2] + bc[2] * w];
    }
    let denom = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denom, vc * denom);
    [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ]
}

/// `_closest_point_on_triangle_xz(x, z, triangle)`: the triangle's height
/// there and the squared XZ distance to its projection.
pub(crate) fn closest_point_on_triangle_xz(x: f64, z: f64, tri: &[P3; 3]) -> (f64, f64) {
    let (a, b, c) = (tri[0], tri[1], tri[2]);
    let (abx, abz) = (b[0] - a[0], b[2] - a[2]);
    let (acx, acz) = (c[0] - a[0], c[2] - a[2]);
    let det = abx * acz - abz * acx;
    let (dx, dz) = (x - a[0], z - a[2]);
    if det.abs() > 1e-12 {
        let u = (dx * acz - dz * acx) / det;
        let v = (abx * dz - abz * dx) / det;
        if u >= -1e-7 && v >= -1e-7 && u + v <= 1.0 + 1e-7 {
            return (a[1] + u * (b[1] - a[1]) + v * (c[1] - a[1]), 0.0);
        }
    }
    let mut best = (f64::NAN, f64::INFINITY);
    for (start, end) in [(a, b), (b, c), (c, a)] {
        let (ex, ez) = (end[0] - start[0], end[2] - start[2]);
        let length_sq = ex * ex + ez * ez;
        let t = if length_sq <= 1e-20 {
            0.0
        } else {
            py_max(
                0.0,
                py_min(1.0, ((x - start[0]) * ex + (z - start[2]) * ez) / length_sq),
            )
        };
        let (qx, qz) = (start[0] + ex * t, start[2] + ez * t);
        let distance_sq = (x - qx) * (x - qx) + (z - qz) * (z - qz);
        if distance_sq < best.1 {
            best = (start[1] + (end[1] - start[1]) * t, distance_sq);
        }
    }
    best
}

/// `_oriented_triangle_normal(normal, point, reference, velocity)`.
pub(crate) fn oriented_triangle_normal(normal: P3, point: P3, reference: P3, velocity: P3) -> P3 {
    let length = sum_sq(normal).sqrt();
    if length <= 1e-10 {
        return [0.0, 1.0, 0.0];
    }
    let n = [normal[0] / length, normal[1] / length, normal[2] / length];
    let side = sum_dot(sub(reference, point), n);
    let eps = 1e-6;
    let sign = if side > eps {
        1.0
    } else if side < -eps {
        -1.0
    } else {
        let into = sum_dot(velocity, n);
        if into > eps {
            -1.0
        } else if into < -eps {
            1.0
        } else if n[1].abs() > eps {
            if n[1] > 0.0 {
                1.0
            } else {
                -1.0
            }
        } else {
            let first = n.iter().copied().find(|v| v.abs() > eps).unwrap_or(1.0);
            if first > 0.0 {
                1.0
            } else {
                -1.0
            }
        }
    };
    [n[0] * sign, n[1] * sign, n[2] * sign]
}

/// `_model_triangle_contact_normal(...)`.
pub(crate) fn model_triangle_contact_normal(
    displacement: P3,
    distance: f64,
    face_normal: P3,
    contact_point: P3,
    capsule_centre: P3,
    velocity: P3,
) -> P3 {
    let face_side = oriented_triangle_normal(face_normal, contact_point, capsule_centre, velocity);
    if distance <= 1e-6 {
        return face_side;
    }
    let inv = 1.0 / distance;
    let mut n = [
        displacement[0] * inv,
        displacement[1] * inv,
        displacement[2] * inv,
    ];
    let into = sum_dot(n, face_side);
    if into < 0.0 {
        for i in 0..3 {
            n[i] -= 2.0 * into * face_side[i];
        }
    }
    let length = sum_sq(n).sqrt();
    if length <= 1e-10 {
        return face_side;
    }
    [n[0] / length, n[1] / length, n[2] / length]
}

/// `_ground_slide_normal(contact_normal, face_normal)`.
pub(crate) fn ground_slide_normal(contact_normal: P3, face_normal: P3) -> P3 {
    if contact_normal[1] < PM_GROUND_NORMAL {
        return contact_normal;
    }
    let fy = face_normal[1];
    if fy.abs() < PM_GROUND_NORMAL {
        return [0.0, 1.0, 0.0];
    }
    let sign = if fy > 0.0 { 1.0 } else { -1.0 };
    let (fx, fz) = (face_normal[0] * sign, face_normal[2] * sign);
    let fy = fy.abs();
    let length = (fx * fx + fy * fy + fz * fz).sqrt();
    if length <= 1e-10 {
        return contact_normal;
    }
    [fx / length, fy / length, fz / length]
}

/// `_intersect_swept_sphere_triangle(sphere_pos, sphere_vel, radius,
/// triangle, normal, capsule_centre)`: `(hit_time, slide_normal)`, the
/// normal rounded through `glm.vec3` as Python returns it.
pub(crate) fn intersect_swept_sphere_triangle(
    sphere_pos: Vec3,
    sphere_vel: Vec3,
    r: f64,
    tri: &[P3; 3],
    capsule_centre: Vec3,
) -> Option<(f64, P3)> {
    let (v0, v1, v2) = (tri[0], tri[1], tri[2]);
    let p = [rd(sphere_pos.x), rd(sphere_pos.y), rd(sphere_pos.z)];
    let movement = [rd(sphere_vel.x), rd(sphere_vel.y), rd(sphere_vel.z)];
    let centre_body = [
        rd(capsule_centre.x),
        rd(capsule_centre.y),
        rd(capsule_centre.z),
    ];
    let eps = 1e-9;
    let mut best: Option<(f64, P3)> = None;
    let mut offer = |t: f64, contact_normal: P3| {
        let length = dot(contact_normal, contact_normal).sqrt();
        if length <= 1e-10 {
            return;
        }
        let mut n = scale(contact_normal, 1.0 / length);
        if dot(n, movement) > 0.0 {
            n = scale(n, -1.0);
        }
        if best.map_or(true, |b| t < b.0) {
            best = Some((py_max(0.0, py_min(1.0, t)), n));
        }
    };
    let (ab, ac) = (sub(v1, v0), sub(v2, v0));
    let face = cross(ab, ac);
    let face_len = dot(face, face).sqrt();

    if face_len > 1e-8 {
        let n = scale(face, 1.0 / face_len);
        let distance = dot(sub(p, v0), n);
        let normal_speed = dot(movement, n);
        if normal_speed.abs() > eps {
            let side = if distance.abs() > eps {
                if distance > 0.0 {
                    1.0
                } else {
                    -1.0
                }
            } else {
                let body_side = dot(sub(centre_body, v0), n);
                if body_side > eps {
                    1.0
                } else if body_side < -eps {
                    -1.0
                } else if normal_speed > 0.0 {
                    1.0
                } else {
                    -1.0
                }
            };
            let approach_speed = side * normal_speed;
            if approach_speed < -eps {
                let separation = side * distance;
                let t = if separation > r {
                    Some((r - separation) / approach_speed)
                } else if separation >= -r {
                    Some(0.0)
                } else {
                    None
                };
                if let Some(t) = t.filter(|t| -eps <= *t && *t <= 1.0 + eps) {
                    let centre = add(p, scale(movement, t));
                    let contact = sub(centre, scale(n, side * r));
                    if point_in_triangle(contact, v0, v1, v2) {
                        offer(t, scale(n, side));
                    }
                }
            }
        }
    }

    let fallback = if face_len > 1e-8 {
        face
    } else {
        scale(movement, -1.0)
    };
    for (a, b) in [(v0, v1), (v1, v2), (v2, v0)] {
        let edge = sub(b, a);
        let edge_sq = dot(edge, edge);
        if edge_sq <= 1e-20 {
            continue;
        }
        let offset = sub(p, a);
        let along = dot(offset, edge) / edge_sq;
        let along_speed = dot(movement, edge) / edge_sq;
        let perpendicular = sub(offset, scale(edge, along));
        let perpendicular_speed = sub(movement, scale(edge, along_speed));
        let qa = dot(perpendicular_speed, perpendicular_speed);
        let qb = 2.0 * dot(perpendicular, perpendicular_speed);
        let qc = dot(perpendicular, perpendicular) - r * r;
        let mut roots = [0.0f64; 2];
        let mut n_roots = 0;
        if qc <= 0.0 {
            if dot(perpendicular, perpendicular_speed) < -eps {
                n_roots = 1;
            }
        } else if qa > 1e-20 {
            let discriminant = qb * qb - 4.0 * qa * qc;
            if discriminant >= 0.0 {
                let root = discriminant.sqrt();
                let (r0, r1) = ((-qb - root) / (2.0 * qa), (-qb + root) / (2.0 * qa));
                // sorted(roots): stable, so equal roots keep their order.
                roots = if r1 < r0 { [r1, r0] } else { [r0, r1] };
                n_roots = 2;
            }
        }
        for &t in &roots[..n_roots] {
            if t < -eps || t > 1.0 + eps {
                continue;
            }
            let u = along + along_speed * t;
            if u < -eps || u > 1.0 + eps {
                continue;
            }
            let centre = add(p, scale(movement, t));
            let contact = add(a, scale(edge, py_max(0.0, py_min(1.0, u))));
            let delta = sub(centre, contact);
            if dot(delta, delta) <= (r + 1e-5) * (r + 1e-5) {
                offer(
                    t,
                    if dot(delta, delta) > 1e-16 {
                        delta
                    } else {
                        fallback
                    },
                );
                break;
            }
        }
    }

    let movement_sq = dot(movement, movement);
    if movement_sq > 1e-20 {
        for vertex in [v0, v1, v2] {
            let offset = sub(p, vertex);
            let qa = movement_sq;
            let qb = 2.0 * dot(offset, movement);
            let qc = dot(offset, offset) - r * r;
            let root = if qc <= 0.0 {
                (dot(offset, movement) < -eps).then_some(0.0)
            } else {
                let discriminant = qb * qb - 4.0 * qa * qc;
                (discriminant >= 0.0).then(|| (-qb - discriminant.sqrt()) / (2.0 * qa))
            };
            if let Some(t) = root.filter(|t| -eps <= *t && *t <= 1.0 + eps) {
                let centre = add(p, scale(movement, t));
                let delta = sub(centre, vertex);
                offer(
                    t,
                    if dot(delta, delta) > 1e-16 {
                        delta
                    } else {
                        fallback
                    },
                );
            }
        }
    }

    // glm.vec3(*n): the normal comes back as float32.
    best.map(|(t, n)| (t, [rd(st(n[0])), rd(st(n[1])), rd(st(n[2]))]))
}

/// `_has_headroom(brush, player_min, player_max)` for a mesh proxy: the
/// three-sphere capsule against the actual triangles.
pub(crate) fn mesh_headroom(m: &MeshProxy, lo: Vec3, hi: Vec3) -> bool {
    if m.triangles.is_empty() {
        return true;
    }
    let (min_b, max_b) = (&m.bounds.0, &m.bounds.1);
    let (lx, ly, lz, hx, hy, hz) = (rd(lo.x), rd(lo.y), rd(lo.z), rd(hi.x), rd(hi.y), rd(hi.z));
    if hx < min_b[0]
        || lx > max_b[0]
        || hy < min_b[1]
        || ly > max_b[1]
        || hz < min_b[2]
        || lz > max_b[2]
    {
        return true;
    }
    let half_x = (hx - lx) * 0.5;
    let half_y = (hy - ly) * 0.5;
    let half_z = (hz - lz) * 0.5;
    let radius = py_min(half_x, half_z);
    if radius <= 0.0 {
        return true;
    }
    let centre = [(lx + hx) * 0.5, (ly + hy) * 0.5, (lz + hz) * 0.5];
    let span = py_max(half_y - radius, 0.0);
    let spheres = [
        [centre[0], centre[1] + -span, centre[2]],
        [centre[0], centre[1] + 0.0, centre[2]],
        [centre[0], centre[1] + span, centre[2]],
    ];
    let contact_radius = py_max(0.0, radius - 1e-3);
    let radius_sq = contact_radius * contact_radius;
    let reach_lo = [
        centre[0] - radius,
        centre[1] - span - radius,
        centre[2] - radius,
    ];
    let reach_hi = [
        centre[0] + radius,
        centre[1] + span + radius,
        centre[2] + radius,
    ];
    for (v, _n) in m.near(reach_lo, reach_hi) {
        let (tri_min, tri_max) = tri_box(v);
        for s in &spheres {
            if s[0] + contact_radius < tri_min[0]
                || s[0] - contact_radius > tri_max[0]
                || s[1] + contact_radius < tri_min[1]
                || s[1] - contact_radius > tri_max[1]
                || s[2] + contact_radius < tri_min[2]
                || s[2] - contact_radius > tri_max[2]
            {
                continue;
            }
            let c = closest_point_on_triangle(*s, v[0], v[1], v[2]);
            let (dx, dy, dz) = (s[0] - c[0], s[1] - c[1], s[2] - c[2]);
            if dx * dx + dy * dy + dz * dz < radius_sq {
                return false;
            }
        }
    }
    true
}

impl Player {
    #[inline]
    fn pos64(&self) -> P3 {
        [rd(self.pos.x), rd(self.pos.y), rd(self.pos.z)]
    }

    #[inline]
    fn vel64(&self) -> P3 {
        [
            rd(self.velocity.x),
            rd(self.velocity.y),
            rd(self.velocity.z),
        ]
    }

    /// `_try_step_up_model_meshes(model_meshes, aabb_brushes, start)`: the
    /// rise taken (0.0: none).
    pub(super) fn try_step_up_model_meshes(
        &mut self,
        models: &[&MeshProxy],
        aabb: &[Collider],
        start: P3,
    ) -> f64 {
        if self.swimming || models.is_empty() {
            return 0.0;
        }
        let [start_x, start_y, start_z] = start;
        let p = self.pos64();
        if (p[0] - start_x) * (p[0] - start_x) + (p[2] - start_z) * (p[2] - start_z) <= 1e-8 {
            return 0.0;
        }
        let h = [rd(self.half.x), rd(self.half.y), rd(self.half.z)];
        let player_min = v3(p[0] - h[0], p[1] - h[1], p[2] - h[2]);
        let player_max = v3(p[0] + h[0], p[1] + h[1], p[2] + h[2]);
        if models
            .iter()
            .all(|m| mesh_headroom(m, player_min, player_max))
        {
            return 0.0;
        }
        let feet_y = start_y - h[1];
        let radius = py_min(h[0], h[2]);
        let radius_sq = radius * radius;
        let mut step_top: Option<f64> = None;
        let reach = radius + REACH_PAD;
        let reach_lo = [p[0] - reach, feet_y - REACH_PAD, p[2] - reach];
        let reach_hi = [
            p[0] + reach,
            feet_y + self.step_height + REACH_PAD,
            p[2] + reach,
        ];
        for m in models
            .iter()
            .filter(|m| !mesh_headroom(m, player_min, player_max))
        {
            let mut brush_top: Option<f64> = None;
            for (tri, normal) in m.near(reach_lo, reach_hi) {
                if normal[1].abs() < PM_GROUND_NORMAL {
                    continue;
                }
                let (top, distance_sq) = closest_point_on_triangle_xz(p[0], p[2], tri);
                if distance_sq > radius_sq + 1e-6 {
                    continue;
                }
                let rise = top - feet_y;
                if rise <= 1e-4 || rise > self.step_height + 1e-4 {
                    continue;
                }
                if brush_top.map_or(true, |b| top > b) {
                    brush_top = Some(top);
                }
            }
            let Some(brush_top) = brush_top else {
                return 0.0;
            };
            if step_top.map_or(true, |s| brush_top > s) {
                step_top = Some(brush_top);
            }
        }
        let Some(step_top) = step_top else { return 0.0 };
        let lifted_y = py_max(p[1], step_top + h[1] + 1e-3);
        let rise = lifted_y - p[1];
        if rise <= 1e-4 {
            return 0.0;
        }
        let lifted_min = Vec3::new(player_min.x, st(lifted_y - h[1]), player_min.z);
        let lifted_max = Vec3::new(player_max.x, st(lifted_y + h[1]), player_max.z);
        let start_lifted_y = start_y + rise;
        let start_min = v3(start_x - h[0], start_lifted_y - h[1], start_z - h[2]);
        let start_max = v3(start_x + h[0], start_lifted_y + h[1], start_z + h[2]);
        for (lo, hi) in [(lifted_min, lifted_max), (start_min, start_max)] {
            if models.iter().any(|m| !mesh_headroom(m, lo, hi)) {
                return 0.0;
            }
            if aabb.iter().any(|c| !Self::has_headroom(c, lo, hi)) {
                return 0.0;
            }
        }
        self.pos.y = st(lifted_y);
        rise
    }

    /// `_sweep_model_triangle_meshes(model_meshes, offsets, radius,
    /// sweep_start)`.
    pub(super) fn sweep_model_triangle_meshes(
        &mut self,
        models: &[&MeshProxy],
        offsets: &[P3; 3],
        radius: f64,
        sweep_start: P3,
    ) -> bool {
        if models.is_empty() {
            return false;
        }
        let mut position = sweep_start;
        let target = self.pos64();
        let mut remaining = sub(target, position);
        if sum_sq(remaining) <= 1e-12 {
            return false;
        }
        let mut hit_any = false;
        let h = [rd(self.half.x), rd(self.half.y), rd(self.half.z)];
        for _ in 0..4 {
            if sum_sq(remaining) <= 1e-12 {
                break;
            }
            let mut best: Option<(f64, P3, P3)> = None;
            let mut sweep_min = [0.0; 3];
            let mut sweep_max = [0.0; 3];
            for k in 0..3 {
                sweep_min[k] = py_min(position[k], position[k] + remaining[k]) - h[k] - radius;
                sweep_max[k] = py_max(position[k], position[k] + remaining[k]) + h[k] + radius;
            }
            let movement_vec = v3(remaining[0], remaining[1], remaining[2]);
            let mut inputs = [([0.0; 3], [0.0; 3], Vec3::ZERO); 3];
            for (i, o) in offsets.iter().enumerate() {
                for k in 0..3 {
                    inputs[i].0[k] =
                        py_min(position[k], position[k] + remaining[k]) + o[k] - radius;
                    inputs[i].1[k] =
                        py_max(position[k], position[k] + remaining[k]) + o[k] + radius;
                }
                inputs[i].2 = v3(position[0] + o[0], position[1] + o[1], position[2] + o[2]);
            }
            let mut reach_lo = [0.0; 3];
            let mut reach_hi = [0.0; 3];
            for k in 0..3 {
                reach_lo[k] =
                    py_min(py_min(inputs[0].0[k], inputs[1].0[k]), inputs[2].0[k]) - REACH_PAD;
                reach_hi[k] =
                    py_max(py_max(inputs[0].1[k], inputs[1].1[k]), inputs[2].1[k]) + REACH_PAD;
            }
            let centre = v3(position[0], position[1], position[2]);
            for m in models {
                let (mn, mx) = (&m.bounds.0, &m.bounds.1);
                if sweep_max[0] < mn[0]
                    || sweep_min[0] > mx[0]
                    || sweep_max[1] < mn[1]
                    || sweep_min[1] > mx[1]
                    || sweep_max[2] < mn[2]
                    || sweep_min[2] > mx[2]
                {
                    continue;
                }
                for (tri, face_normal) in m.near(reach_lo, reach_hi) {
                    let (tri_min, tri_max) = tri_box(tri);
                    for (smin, smax, sstart) in &inputs {
                        if smax[0] < tri_min[0]
                            || smin[0] > tri_max[0]
                            || smax[1] < tri_min[1]
                            || smin[1] > tri_max[1]
                            || smax[2] < tri_min[2]
                            || smin[2] > tri_max[2]
                        {
                            continue;
                        }
                        if let Some((hit_time, normal)) = intersect_swept_sphere_triangle(
                            *sstart,
                            movement_vec,
                            radius,
                            tri,
                            centre,
                        ) {
                            if best.map_or(true, |b| hit_time < b.0) {
                                best = Some((hit_time, normal, *face_normal));
                            }
                        }
                    }
                }
            }
            let Some((hit_time, normal, face_normal)) = best else {
                position = add(position, remaining);
                break;
            };
            hit_any = true;
            let normal = ground_slide_normal(normal, face_normal);
            for k in 0..3 {
                position[k] = position[k] + remaining[k] * hit_time + normal[k] * 1e-3;
            }
            remaining = scale(remaining, 1.0 - hit_time);
            let into =
                remaining[0] * normal[0] + remaining[1] * normal[1] + remaining[2] * normal[2];
            if into < 0.0 {
                for k in 0..3 {
                    remaining[k] -= normal[k] * into;
                }
            }
            let v = self.vel64();
            let velocity_into = v[0] * normal[0] + v[1] * normal[1] + v[2] * normal[2];
            if velocity_into < 0.0 {
                self.velocity.x = st(rd(self.velocity.x) - normal[0] * velocity_into);
                self.velocity.y = st(rd(self.velocity.y) - normal[1] * velocity_into);
                self.velocity.z = st(rd(self.velocity.z) - normal[2] * velocity_into);
            }
            if normal[1] <= -0.3 && self.velocity.y > 0.0 {
                self.velocity.y = 0.0;
            }
        }
        self.pos = v3(position[0], position[1], position[2]);
        hit_any
    }

    /// `_model_mesh_ground_beneath(model_meshes, x, z, feet_y)`.
    fn model_mesh_ground_beneath(
        &self,
        models: &[&MeshProxy],
        x: f64,
        z: f64,
        feet_y: f64,
    ) -> bool {
        let low = feet_y - self.step_height - 1e-3;
        let high = feet_y + 0.25;
        for m in models {
            let (mn, mx) = (&m.bounds.0, &m.bounds.1);
            if x < mn[0] || x > mx[0] || z < mn[2] || z > mx[2] || mx[1] < low || mn[1] > high {
                continue;
            }
            for (tri, face_normal) in m.near([x, low, z], [x, high, z]) {
                if face_normal[1].abs() < PM_GROUND_NORMAL {
                    continue;
                }
                let (tmin, tmax) = tri_box(tri);
                if tmax[1] < low
                    || tmin[1] > high
                    || x < tmin[0]
                    || x > tmax[0]
                    || z < tmin[2]
                    || z > tmax[2]
                {
                    continue;
                }
                let (top, distance_sq) = closest_point_on_triangle_xz(x, z, tri);
                if distance_sq <= 1e-6 && low <= top && top <= high {
                    return true;
                }
            }
        }
        false
    }

    /// `_find_model_mesh_support(model_meshes, offsets, radius, clearance)`
    /// with `clearance = hull_is_clear` over the same colliders.
    pub(super) fn find_model_mesh_support(
        &mut self,
        models: &[&MeshProxy],
        shapes: &mut [ShapeEntry<'_>],
        aabb: &[Collider],
        offsets: &[P3; 3],
        radius: f64,
    ) -> Option<(Handle, P3)> {
        if models.is_empty() {
            return None;
        }
        // min(offsets, key=y): the first lowest.
        let mut o = offsets[0];
        for cand in &offsets[1..] {
            if cand[1] < o[1] {
                o = *cand;
            }
        }
        let centre = self.pos64();
        let sphere = [centre[0] + o[0], centre[1] + o[1], centre[2] + o[2]];
        let velocity = self.vel64();
        let support_radius = radius + 0.25;
        let limit_sq = support_radius * support_radius;
        let feet_y = centre[1] - rd(self.half.y);
        let mut best_normal_y = PM_GROUND_NORMAL;
        let mut best: Option<(Handle, P3)> = None;
        let mut best_footprint_top: Option<f64> = None;
        let mut edge_treads: Vec<(f64, Handle, P3, f64)> = Vec::new();
        let mut contact_best: Option<(f64, Handle, P3)> = None;
        let support_snap_distance = py_max(0.25, self.mesh_support_snap_distance);
        let reach = support_radius + REACH_PAD;
        let reach_lo = [
            py_min(sphere[0], centre[0]) - reach,
            py_min(sphere[1], feet_y) - reach,
            py_min(sphere[2], centre[2]) - reach,
        ];
        let reach_hi = [
            py_max(sphere[0], centre[0]) + reach,
            py_max(sphere[1], feet_y) + py_max(reach, support_snap_distance + REACH_PAD),
            py_max(sphere[2], centre[2]) + reach,
        ];
        for m in models {
            let (mn, mx) = (&m.bounds.0, &m.bounds.1);
            if (0..3)
                .any(|k| sphere[k] + support_radius < mn[k] || sphere[k] - support_radius > mx[k])
            {
                continue;
            }
            for (tri, face_normal) in m.near(reach_lo, reach_hi) {
                let (tri_min, tri_max) = tri_box(tri);
                if (0..3).any(|k| {
                    sphere[k] + support_radius < tri_min[k]
                        || sphere[k] - support_radius > tri_max[k]
                }) {
                    continue;
                }
                let closest = closest_point_on_triangle(sphere, tri[0], tri[1], tri[2]);
                let delta = sub(sphere, closest);
                let distance_sq = sum_sq(delta);
                if distance_sq <= limit_sq {
                    let distance = py_max(0.0, distance_sq).sqrt();
                    let cn = model_triangle_contact_normal(
                        delta,
                        distance,
                        *face_normal,
                        closest,
                        centre,
                        velocity,
                    );
                    if cn[1] > best_normal_y {
                        best_normal_y = cn[1];
                        best = Some((m.source, cn));
                        best_footprint_top = None;
                    }
                    if cn[1] > PM_GROUND_NORMAL && contact_best.map_or(true, |c| cn[1] > c.0) {
                        contact_best = Some((cn[1], m.source, cn));
                    }
                }
                if face_normal[1].abs() >= PM_GROUND_NORMAL
                    && tri_min[1] - support_snap_distance <= feet_y
                    && feet_y <= tri_max[1] + 0.25
                {
                    let (top, footprint_distance_sq) =
                        closest_point_on_triangle_xz(centre[0], centre[2], tri);
                    let support_gap = top - feet_y;
                    if footprint_distance_sq <= radius * radius + 1e-6
                        && -0.25 <= support_gap
                        && support_gap <= support_snap_distance + 1e-6
                    {
                        let support_point = [centre[0], top, centre[2]];
                        let cn =
                            oriented_triangle_normal(*face_normal, support_point, centre, velocity);
                        if footprint_distance_sq > 1e-6 {
                            edge_treads.push((cn[1], m.source, cn, top));
                        } else if cn[1] > best_normal_y {
                            best_normal_y = cn[1];
                            best = Some((m.source, cn));
                            best_footprint_top = Some(top);
                        }
                    }
                }
            }
        }
        if !edge_treads.is_empty()
            && self.model_mesh_ground_beneath(models, centre[0], centre[2], feet_y)
        {
            for (normal_y, handle, cn, top) in edge_treads {
                if normal_y > best_normal_y {
                    best_normal_y = normal_y;
                    best = Some((handle, cn));
                    best_footprint_top = Some(top);
                }
            }
        }
        if let Some(top) = best_footprint_top {
            if velocity[1] <= 1e-3 && feet_y < top {
                let lowered = self.pos.y;
                self.pos.y = st(top + rd(self.half.y));
                if !self.hull_is_clear(models, shapes, aabb, offsets, radius) {
                    self.pos.y = lowered;
                    return contact_best.map(|(_, h, n)| (h, n));
                }
            }
        }
        best
    }

    /// `hull_is_clear()` of `_apply_final_ground_state`.
    fn hull_is_clear(
        &self,
        models: &[&MeshProxy],
        shapes: &mut [ShapeEntry<'_>],
        aabb: &[Collider],
        offsets: &[P3; 3],
        radius: f64,
    ) -> bool {
        let p = self.pos64();
        let h = [rd(self.half.x), rd(self.half.y), rd(self.half.z)];
        let lo = v3(p[0] - h[0], p[1] - h[1], p[2] - h[2]);
        let hi = v3(p[0] + h[0], p[1] + h[1], p[2] + h[2]);
        self.model_mesh_max_penetration(models, offsets, radius) <= 1e-4
            && self.convex_max_penetration(shapes, offsets, radius) <= 1e-4
            && aabb.iter().all(|c| Self::has_headroom(c, lo, hi))
    }

    /// `_capsule_reach(offsets, radius)`.
    fn capsule_reach(&self, offsets: &[P3; 3], radius: f64) -> (P3, P3) {
        let p = self.pos64();
        let reach = radius + REACH_PAD;
        let mut lo = [0.0; 3];
        let mut hi = [0.0; 3];
        for k in 0..3 {
            let mn = py_min(py_min(offsets[0][k], offsets[1][k]), offsets[2][k]);
            let mx = py_max(py_max(offsets[0][k], offsets[1][k]), offsets[2][k]);
            lo[k] = p[k] + mn - reach;
            hi[k] = p[k] + mx + reach;
        }
        (lo, hi)
    }

    /// `_model_mesh_max_penetration(model_meshes, offsets, radius)`.
    pub(super) fn model_mesh_max_penetration(
        &self,
        models: &[&MeshProxy],
        offsets: &[P3; 3],
        radius: f64,
    ) -> f64 {
        let mut deepest = 0.0;
        let radius_sq = radius * radius;
        let p = self.pos64();
        let h = [rd(self.half.x), rd(self.half.y), rd(self.half.z)];
        let (reach_lo, reach_hi) = self.capsule_reach(offsets, radius);
        for m in models {
            let (mn, mx) = (&m.bounds.0, &m.bounds.1);
            if (0..3).any(|k| p[k] + h[k] < mn[k] - radius || p[k] - h[k] > mx[k] + radius) {
                continue;
            }
            for o in offsets {
                let s = [p[0] + o[0], p[1] + o[1], p[2] + o[2]];
                for (tri, _n) in m.near(reach_lo, reach_hi) {
                    let (tri_min, tri_max) = tri_box(tri);
                    if (0..3).any(|k| s[k] + radius < tri_min[k] || s[k] - radius > tri_max[k]) {
                        continue;
                    }
                    let c = closest_point_on_triangle(s, tri[0], tri[1], tri[2]);
                    let (dx, dy, dz) = (s[0] - c[0], s[1] - c[1], s[2] - c[2]);
                    let distance_sq = dx * dx + dy * dy + dz * dz;
                    if distance_sq < radius_sq {
                        deepest = py_max(deepest, radius - distance_sq.sqrt());
                    }
                }
            }
        }
        deepest
    }

    /// `_convex_max_penetration(shapes, offsets, radius)`.
    pub(super) fn convex_max_penetration(
        &self,
        shapes: &mut [ShapeEntry<'_>],
        offsets: &[P3; 3],
        radius: f64,
    ) -> f64 {
        let mut deepest = 0.0;
        let half = self.half;
        for i in 0..shapes.len() {
            let sh = shapes[i].shape;
            if sh.planes.is_empty() {
                continue;
            }
            if sh.frame.is_none() {
                if let Some((mn, mx)) = &sh.bounds {
                    let (pmn, pmx) = (self.pos - half, self.pos + half);
                    if rd(pmx.x) < mn[0] - radius
                        || rd(pmn.x) > mx[0] + radius
                        || rd(pmx.y) < mn[1] - radius
                        || rd(pmn.y) > mx[1] + radius
                        || rd(pmx.z) < mn[2] - radius
                        || rd(pmn.z) > mx[2] + radius
                    {
                        continue;
                    }
                }
            }
            let (px, py, pz) = self.shape_point(sh);
            let turned = Self::turned_offsets(&mut shapes[i], offsets);
            for o in &turned {
                let (cx, cy, cz) = (px + o[0], py + o[1], pz + o[2]);
                if !self.boxes_throw && Self::beside(sh, [cx, cy, cz], radius) {
                    continue;
                }
                let mut best_sd = -1e30;
                let mut separated = false;
                for p in &sh.planes {
                    let sd = p[0] * cx + p[1] * cy + p[2] * cz - p[3];
                    if sd > radius {
                        separated = true;
                        break;
                    }
                    if sd > best_sd {
                        best_sd = sd;
                    }
                }
                if !separated && best_sd > -1e29 {
                    deepest = py_max(deepest, radius - best_sd);
                }
            }
        }
        deepest
    }

    /// `_resolve_model_triangle_meshes(model_meshes, offsets, radius, cover,
    /// start)`: `true` when a push left the cover (position put back to
    /// `start`).
    pub(super) fn resolve_model_triangle_meshes(
        &mut self,
        models: &[&MeshProxy],
        offsets: &[P3; 3],
        radius: f64,
        cover: Option<&Reach>,
        start: Option<Vec3>,
    ) -> bool {
        if models.is_empty() {
            return false;
        }
        let start = start.unwrap_or(self.pos);
        let radius_sq = radius * radius;
        let mut ceiling_hit = false;
        let mut wall_normal: Option<P3> = None;
        let h = [rd(self.half.x), rd(self.half.y), rd(self.half.z)];
        for _ in 0..4 {
            let p = self.pos64();
            if let Some(cv) = cover {
                if !cv.holds(p[0], p[1], p[2]) {
                    self.pos = start;
                    return true;
                }
            }
            let mut deepest = 1e-4;
            let mut push: Option<(P3, P3)> = None;
            let (reach_lo, reach_hi) = self.capsule_reach(offsets, radius);
            let velocity = self.vel64();
            for m in models {
                let (mn, mx) = (&m.bounds.0, &m.bounds.1);
                if (0..3).any(|k| p[k] + h[k] < mn[k] || p[k] - h[k] > mx[k]) {
                    continue;
                }
                for (tri, face_normal) in m.near(reach_lo, reach_hi) {
                    let (tri_min, tri_max) = tri_box(tri);
                    let [mut nx, mut ny, mut nz] = *face_normal;
                    let mut n_len = (nx * nx + ny * ny + nz * nz).sqrt();
                    if n_len <= 1e-8 {
                        let n = cross(sub(tri[1], tri[0]), sub(tri[2], tri[0]));
                        [nx, ny, nz] = n;
                        n_len = (nx * nx + ny * ny + nz * nz).sqrt();
                        if n_len <= 1e-8 {
                            continue;
                        }
                    }
                    let n = [nx / n_len, ny / n_len, nz / n_len];
                    for o in offsets {
                        let s = [p[0] + o[0], p[1] + o[1], p[2] + o[2]];
                        if (0..3).any(|k| s[k] + radius < tri_min[k] || s[k] - radius > tri_max[k])
                        {
                            continue;
                        }
                        let closest = closest_point_on_triangle(s, tri[0], tri[1], tri[2]);
                        let d = sub(s, closest);
                        let distance_sq = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                        if distance_sq > radius_sq + 1e-6 {
                            continue;
                        }
                        let distance = py_max(0.0, distance_sq).sqrt();
                        let cn =
                            model_triangle_contact_normal(d, distance, n, closest, p, velocity);
                        if cn[1] <= -0.3 && velocity[1] > 0.0 {
                            ceiling_hit = true;
                        } else if cn[1].abs() < PM_GROUND_NORMAL {
                            wall_normal = Some(cn);
                        }
                        let penetration = radius - distance;
                        if penetration > deepest {
                            deepest = penetration;
                            push = Some((scale(cn, penetration), cn));
                        }
                    }
                }
            }
            let Some((push, push_normal)) = push else {
                break;
            };
            self.pos.x = st(p[0] + push[0]);
            self.pos.y = st(p[1] + push[1]);
            self.pos.z = st(p[2] + push[2]);
            if push_normal[1] <= -0.3 {
                ceiling_hit = true;
            } else if push_normal[1].abs() < PM_GROUND_NORMAL {
                wall_normal = Some(push_normal);
            }
        }
        if ceiling_hit && self.velocity.y > 0.0 {
            self.velocity.y = 0.0;
        }
        if let Some(w) = wall_normal {
            let vn = rd(self.velocity.x) * w[0] + rd(self.velocity.z) * w[2];
            if vn < 0.0 {
                self.velocity.x = st(rd(self.velocity.x) - w[0] * vn);
                self.velocity.z = st(rd(self.velocity.z) - w[2] * vn);
            }
        }
        false
    }

    /// `_push_out_of_boxes(brushes, cover)`: out of each overlapped box
    /// along the axis it is entered least on.
    pub(super) fn push_out_of_boxes(&mut self, aabb: &[Collider], cover: Option<&Reach>) -> bool {
        let h = [rd(self.half.x), rd(self.half.y), rd(self.half.z)];
        for c in aabb {
            let b = &c.aabb;
            let p = self.pos64();
            // min() over (depth, axis, sign) tuples: the first smallest.
            let mut best = (p[0] + h[0] - b[0], 0usize, -1.0f64);
            for cand in [
                (b[3] - (p[0] - h[0]), 0, 1.0),
                (p[1] + h[1] - b[1], 1, -1.0),
                (b[4] - (p[1] - h[1]), 1, 1.0),
                (p[2] + h[2] - b[2], 2, -1.0),
                (b[5] - (p[2] - h[2]), 2, 1.0),
            ] {
                if cand.0 < best.0 {
                    best = cand;
                }
            }
            let (depth, axis, sign) = best;
            if !(depth > 0.0) {
                continue;
            }
            if axis == 1 && sign > 0.0 {
                self.pos.y = st(p[1] + depth);
                self.velocity.y = 0.0;
                self.on_ground = true;
                self.ground_object = Some(super::ground_of(c.handle));
            } else if axis == 1 {
                self.pos.y = st(p[1] - (depth + 0.001));
                if self.velocity.y > 0.0 {
                    self.velocity.y = 0.0;
                }
            } else if axis == 0 {
                self.pos.x = st(p[0] + sign * (depth + 0.001));
                self.velocity.x = 0.0;
            } else {
                self.pos.z = st(p[2] + sign * (depth + 0.001));
                self.velocity.z = 0.0;
            }
            if let Some(cv) = cover {
                if !cv.holds(rd(self.pos.x), rd(self.pos.y), rd(self.pos.z)) {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    //! The helper cases of `tests/physics/test_model_mesh_collision.py`.
    use super::*;

    const A: P3 = [0.0, 0.0, 0.0];
    const B: P3 = [10.0, 0.0, 0.0];
    const C: P3 = [0.0, 0.0, 10.0];

    #[test]
    fn closest_point_covers_face_edge_and_vertex_regions() {
        assert_eq!(
            closest_point_on_triangle([2.0, 5.0, 2.0], A, B, C),
            [2.0, 0.0, 2.0]
        );
        assert_eq!(closest_point_on_triangle([-3.0, 1.0, -3.0], A, B, C), A);
        assert_eq!(
            closest_point_on_triangle([5.0, 1.0, -4.0], A, B, C),
            [5.0, 0.0, 0.0]
        );
        assert_eq!(closest_point_on_triangle([20.0, 0.0, -1.0], A, B, C), B);
        // A degenerate triangle is its longest segment.
        assert_eq!(
            closest_point_on_triangle([5.0, 3.0, 0.0], A, B, B),
            [5.0, 0.0, 0.0]
        );
    }

    #[test]
    fn footprint_projection_gives_height_inside_and_distance_outside() {
        let tri = [[0.0, 1.0, 0.0], [10.0, 3.0, 0.0], [0.0, 1.0, 10.0]];
        assert_eq!(closest_point_on_triangle_xz(5.0, 0.0, &tri), (2.0, 0.0));
        let (top, d) = closest_point_on_triangle_xz(-2.0, 5.0, &tri);
        assert_eq!((top, d), (1.0, 4.0));
    }

    #[test]
    fn the_normal_faces_the_capsule_whatever_the_winding() {
        let up = oriented_triangle_normal([0.0, -2.0, 0.0], A, [0.0, 5.0, 0.0], [0.0; 3]);
        assert_eq!(up, [0.0, 1.0, 0.0]);
        // On the plane: against the motion.
        let n = oriented_triangle_normal([0.0, 1.0, 0.0], A, A, [0.0, 3.0, 0.0]);
        assert_eq!(n, [0.0, -1.0, 0.0]);
    }

    #[test]
    fn a_ground_like_touch_slides_as_ground() {
        assert_eq!(
            ground_slide_normal([0.6, 0.8, 0.0], [1.0, 0.0, 0.0]),
            [0.0, 1.0, 0.0]
        );
        assert_eq!(
            ground_slide_normal([0.9, 0.1, 0.0], [1.0, 0.0, 0.0]),
            [0.9, 0.1, 0.0]
        );
        assert_eq!(
            ground_slide_normal([0.0, 1.0, 0.0], [0.0, -1.0, 0.0]),
            [0.0, 1.0, 0.0]
        );
    }

    #[test]
    fn a_sphere_swept_at_a_wall_stops_a_radius_short() {
        // A wall in the plane x = 10, the sphere moving +x from the origin.
        let tri = [[10.0, -50.0, -50.0], [10.0, 50.0, -50.0], [10.0, 0.0, 50.0]];
        let hit = intersect_swept_sphere_triangle(
            Vec3::ZERO,
            Vec3::new(20.0, 0.0, 0.0),
            5.0,
            &tri,
            Vec3::ZERO,
        );
        let (t, n) = hit.expect("hit");
        assert_eq!(t, 0.25);
        assert_eq!(n, [-1.0, 0.0, 0.0]);
        // Moving away: no hit.
        assert!(intersect_swept_sphere_triangle(
            Vec3::ZERO,
            Vec3::new(-20.0, 0.0, 0.0),
            5.0,
            &tri,
            Vec3::ZERO
        )
        .is_none());
    }

    #[test]
    fn headroom_is_the_capsule_not_the_bounds() {
        // A floor triangle under the hull: contact, not intersection.
        let floor = MeshProxy::new(
            Handle { slot: 0, gen: 0 },
            vec![(
                [
                    [-100.0, 0.0, -100.0],
                    [100.0, 0.0, -100.0],
                    [0.0, 0.0, 100.0],
                ],
                [0.0, 1.0, 0.0],
            )],
            256.0,
        )
        .unwrap();
        let lo = Vec3::new(-25.0, 0.0, -25.0);
        let hi = Vec3::new(25.0, 100.0, 25.0);
        assert!(mesh_headroom(&floor, lo, hi));
        assert!(!mesh_headroom(
            &floor,
            Vec3::new(-25.0, -10.0, -25.0),
            Vec3::new(25.0, 90.0, 25.0)
        ));
    }
}
