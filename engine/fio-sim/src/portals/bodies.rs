//! Physics bodies through portals (`engine/logic_portals.py`:
//! `_update_bodies`, `_bodies_near`, `_refresh_moved`, `_crossings_small` /
//! `_crossings_many`, `_transit_body`, `_portal_turn`, `_quat_from_matrix`)
//! and the body part of `_push_from_exit`.
//!
//! Once per Soma step (`physics_steps` moved), after the player's transit:
//! for each open pair, the free bodies near the entrance's aperture (Soma's
//! broad phase, `portal_candidates`) are measured in its frame -- how far
//! each one's leading face stands in front of the plane, and where its
//! centre is across the aperture -- and one whose face went from in front
//! on the last step to behind on this one, its box no bigger than the
//! aperture and inside it where the face crossed, is taken through: its
//! centre mapped through and set just clear in front of the exit (the
//! safe-exit search against the walls), its turn, velocity and spin turned
//! through by the pair, and the gravity there taken at once.
//!
//! What a portal saw of the bodies on the last step is kept per portal,
//! keyed by what the body is and sorted, so a step with nothing near an open
//! aperture costs one broad-phase query per open portal and allocates
//! nothing once the buffers have grown. Python switches to NumPy from 16
//! bodies near one aperture (`_crossings_many`); the arithmetic here is the
//! scalar loop's (`_crossings_small`) for every count -- the two agree but
//! for the rounding of NumPy's matrix product.

use fio_physics::portal_holes::Basis;
use fio_world::{Handle, ObjectRef};

use super::{from_local, reach, to_local, PortalEvent, Portals, P3};

/// `_BODY_NEAR`, `_BODY_FACE_TOLERANCE`, `_BODY_EXIT_CLEARANCE`,
/// `_BODY_EDGE_TOLERANCE`.
pub const BODY_NEAR: f64 = 256.0;
pub const BODY_FACE_TOLERANCE: f64 = 1.0;
pub const BODY_EXIT_CLEARANCE: f64 = 1.0;
pub const BODY_EDGE_TOLERANCE: f64 = 1.0;
/// `_EXIT_PUSH_BODY_SPEED`.
pub const EXIT_PUSH_BODY_SPEED: f64 = 150.0;

/// One body near an aperture (`portal_candidates`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyCandidate {
    /// A physics Prop, or a brush made `prop_physics`.
    pub entity: ObjectRef,
    pub centre: P3,
    /// The half size of its box in the world.
    pub reach: P3,
}

/// What `_transit_body` reads of a body (`world.get_body(entity)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyState {
    pub centre: P3,
    /// `(w, x, y, z)`.
    pub orientation: [f64; 4],
    pub velocity: P3,
    pub spin: P3,
    pub half_extents: P3,
    /// `body.shape == 'sphere'`.
    pub sphere: bool,
}

/// A body that went through: `portal_body_transit`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyTransit {
    pub entity: ObjectRef,
    pub from: Handle,
    pub to: Handle,
}

/// What the body transit asks of the physics world and the walls.
pub trait BodyWorld {
    /// `bool(world.bodies)`.
    fn has_bodies(&self) -> bool;
    /// `world.physics_steps`.
    fn physics_steps(&self) -> u64;
    /// `world.portal_candidates(lo, hi)`, into `out` (cleared).
    fn candidates(&mut self, lo: P3, hi: P3, out: &mut Vec<BodyCandidate>);
    /// `world.get_body(entity)`.
    fn body(&self, entity: ObjectRef) -> Option<BodyState>;
    /// `_box_fits(lo, hi)` with no holes: clear of every wall the player
    /// collides with.
    fn fits(&self, lo: P3, hi: P3) -> bool;
    /// `world.teleport_body(...)` and, when it went, `world.gravity_moved`.
    fn teleport(&mut self, entity: ObjectRef, at: P3, q: [f64; 4], velocity: P3, spin: P3) -> bool;
}

/// `_portal_turn(a_basis, b_basis)`: the 3x3 rotation (rows) a direction
/// goes through portal A to B by.
pub fn portal_turn(a: &Basis, b: &Basis) -> [[f64; 3]; 3] {
    let ([r1, u1, n1], [r2, u2, n2]) = (a, b);
    std::array::from_fn(|i| std::array::from_fn(|j| -r2[i] * r1[j] + u2[i] * u1[j] - n2[i] * n1[j]))
}

/// `_quat_from_matrix(m)`: the unit quaternion `(w, x, y, z)` of a rotation
/// matrix (rows), in `rigid.qmat`'s convention.
pub fn quat_from_matrix(m: &[[f64; 3]; 3]) -> [f64; 4] {
    let [[m00, m01, m02], [m10, m11, m12], [m20, m21, m22]] = *m;
    let trace = m00 + m11 + m22;
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [0.25 * s, (m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s]
    } else if m00 > m11 && m00 > m22 {
        let s = 1e-12f64.max(1.0 + m00 - m11 - m22).sqrt() * 2.0;
        [(m21 - m12) / s, 0.25 * s, (m01 + m10) / s, (m02 + m20) / s]
    } else if m11 > m22 {
        let s = 1e-12f64.max(1.0 + m11 - m00 - m22).sqrt() * 2.0;
        [(m02 - m20) / s, (m01 + m10) / s, 0.25 * s, (m12 + m21) / s]
    } else {
        let s = 1e-12f64.max(1.0 + m22 - m00 - m11).sqrt() * 2.0;
        [(m10 - m01) / s, (m02 + m20) / s, (m12 + m21) / s, 0.25 * s]
    };
    let mut length = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if length == 0.0 {
        length = 1.0;
    }
    [q[0] / length, q[1] / length, q[2] / length, q[3] / length]
}

/// `_qmul(a, b)`.
pub fn qmul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let [aw, ax, ay, az] = a;
    let [bw, bx, by, bz] = b;
    [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]
}

/// `_qmat(q)`.
fn qmat(q: [f64; 4]) -> [[f64; 3]; 3] {
    let [w, x, y, z] = q;
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - w * z),
            2.0 * (x * z + w * y),
        ],
        [
            2.0 * (x * y + w * z),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - w * x),
        ],
        [
            2.0 * (x * z - w * y),
            2.0 * (y * z + w * x),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

/// `_turn(m, v)`.
fn turn(m: &[[f64; 3]; 3], v: P3) -> P3 {
    std::array::from_fn(|i| m[i][0] * v[0] + m[i][1] * v[1] + m[i][2] * v[2])
}

/// What one portal saw of the bodies near it: `(body, (s, right, up))`,
/// sorted by body.
pub(super) type Sides = Vec<(ObjectRef, P3)>;

/// `_crossings_small(frame, w2, h2, entities, centres, reach, before)`:
/// each body's `(s, right, up)` into `now` (cleared, then sorted), and
/// `(index, reach along the normal)` of each body that crossed into
/// `crossed` (cleared).
#[allow(clippy::too_many_arguments)]
fn crossings(
    o: P3,
    basis: &Basis,
    w2: f64,
    h2: f64,
    cands: &[BodyCandidate],
    before: Option<&Sides>,
    now: &mut Sides,
    crossed: &mut Vec<(usize, f64)>,
) {
    let [r, u, n] = basis;
    let (ox, oy, oz) = (o[0], o[1], o[2]);
    now.clear();
    crossed.clear();
    let edge = BODY_EDGE_TOLERANCE;
    for (k, c) in cands.iter().enumerate() {
        let [cx, cy, cz] = c.centre;
        let half = &c.reach;
        let (dx, dy, dz) = (cx - ox, cy - oy, cz - oz);
        let reach_n = reach(n, half);
        let s = (dx * n[0] + dy * n[1] + dz * n[2]) - reach_n + BODY_FACE_TOLERANCE;
        let lr = dx * r[0] + dy * r[1] + dz * r[2];
        let lu = dx * u[0] + dy * u[1] + dz * u[2];
        now.push((c.entity, [s, lr, lu]));
        let Some(before) = before else { continue };
        if s >= 0.0 {
            continue;
        }
        let Ok(at) = before.binary_search_by_key(&c.entity, |e| e.0) else {
            continue;
        };
        let was = before[at].1;
        if !(was[0] >= 0.0) {
            continue;
        }
        // Where the face crossed the plane, between last step and now.
        let t = was[0] / (was[0] - s);
        let xr = was[1] + (lr - was[1]) * t;
        let xu = was[2] + (lu - was[2]) * t;
        let (ext_r, ext_u) = (reach(r, half), reach(u, half));
        if ext_r <= w2
            && ext_u <= h2
            && xr.abs() + ext_r <= w2 + edge
            && xu.abs() + ext_u <= h2 + edge
        {
            crossed.push((k, reach_n));
        }
    }
    now.sort_unstable_by_key(|e| e.0);
}

impl Portals {
    /// `_bodies_near(world, portal)`: the bodies near row `i`'s aperture
    /// into `out`; its half width and height, or `None` with none there.
    fn bodies_near(
        &self,
        w: &mut impl BodyWorld,
        i: usize,
        out: &mut Vec<BodyCandidate>,
    ) -> Option<(f64, f64)> {
        let p = &self.rows[i];
        let [right, up, normal] = &p.basis;
        let (w2, h2) = (p.width * 0.5, p.height * 0.5);
        let b: P3 = std::array::from_fn(|k| {
            right[k].abs() * w2 + up[k].abs() * h2 + normal[k].abs() * BODY_NEAR
        });
        let [ox, oy, oz] = p.pos;
        w.candidates(
            [ox - b[0], oy - b[1], oz - b[2]],
            [ox + b[0], oy + b[1], oz + b[2]],
            out,
        );
        (!out.is_empty()).then_some((w2, h2))
    }

    /// `_update_bodies(delta, pairs)`: each free body whose leading face
    /// crossed an open aperture front to back since the last Soma step
    /// taken through to the partner; the transits into `out` (cleared), in
    /// order. With no body, or no open pair, nothing is done.
    pub fn update_bodies(
        &mut self,
        w: &mut impl BodyWorld,
        delta: f64,
        out: &mut Vec<BodyTransit>,
    ) {
        out.clear();
        if !w.has_bodies() {
            self.body_sides.clear();
            return;
        }
        // Bodies move only on a physics step: between two they stand where
        // they stood.
        let step = w.physics_steps();
        if self.body_step == Some(step) {
            return;
        }
        self.body_step = Some(step);
        let mut pairs = std::mem::take(&mut self.body_pairs);
        pairs.clear();
        pairs.extend((0..self.rows.len()).filter_map(|i| self.pair_open(i).map(|b| (i, b))));
        if pairs.is_empty() {
            self.body_sides.clear();
            self.body_pairs = pairs;
            return;
        }
        let mut sides = std::mem::take(&mut self.body_sides_next);
        for (_, s) in sides.drain(..) {
            self.sides_pool.push(s);
        }
        let mut cands = std::mem::take(&mut self.body_cands);
        let mut crossed = std::mem::take(&mut self.body_crossed);
        let mut moved: Vec<ObjectRef> = std::mem::take(&mut self.body_moved);
        moved.clear();
        for &(i, b) in &pairs {
            // A transit may have closed the pair since the list was made.
            if !(self.rows[i].active && self.rows[b].active) {
                continue;
            }
            let Some((w2, h2)) = self.bodies_near(w, i, &mut cands) else {
                continue;
            };
            let mut now = self.sides_pool.pop().unwrap_or_default();
            let before = self
                .body_sides
                .iter()
                .find(|s| s.0 == i as u32)
                .map(|s| &s.1);
            let p = &self.rows[i];
            crossings(
                p.pos,
                &p.basis,
                w2,
                h2,
                &cands,
                before,
                &mut now,
                &mut crossed,
            );
            for &(k, reach_n) in &crossed {
                let entity = cands[k].entity;
                if moved.contains(&entity) {
                    continue;
                }
                if self.transit_body(w, entity, i, b, delta, reach_n) {
                    moved.push(entity);
                    out.push(BodyTransit {
                        entity,
                        from: self.rows[i].handle,
                        to: self.rows[b].handle,
                    });
                }
            }
            sides.push((i as u32, now));
        }
        if !moved.is_empty() {
            self.refresh_moved(w, &pairs, &mut sides, &moved, &mut cands, &mut crossed);
        }
        std::mem::swap(&mut self.body_sides, &mut sides);
        self.body_sides_next = sides;
        self.body_pairs = pairs;
        self.body_cands = cands;
        self.body_crossed = crossed;
        self.body_moved = moved;
    }

    /// `_refresh_moved(world, pairs, sides, moved)`: after bodies went
    /// through, a portal near where one of them is now sees afresh from
    /// where they stand; any other forgets them.
    fn refresh_moved(
        &mut self,
        w: &mut impl BodyWorld,
        pairs: &[(usize, usize)],
        sides: &mut Vec<(u32, Sides)>,
        moved: &[ObjectRef],
        cands: &mut Vec<BodyCandidate>,
        crossed: &mut Vec<(usize, f64)>,
    ) {
        for &(i, b) in pairs {
            let key = i as u32;
            let at = sides.iter().position(|s| s.0 == key);
            if !(self.rows[i].active && self.rows[b].active) {
                if let Some(at) = at {
                    let (_, s) = sides.remove(at);
                    self.sides_pool.push(s);
                }
                continue;
            }
            if let Some((w2, h2)) = self.bodies_near(w, i, cands) {
                if cands.iter().any(|c| moved.contains(&c.entity)) {
                    let mut now = match at {
                        Some(at) => std::mem::take(&mut sides[at].1),
                        None => self.sides_pool.pop().unwrap_or_default(),
                    };
                    let p = &self.rows[i];
                    crossings(p.pos, &p.basis, w2, h2, cands, None, &mut now, crossed);
                    match at {
                        Some(at) => sides[at].1 = now,
                        None => sides.push((key, now)),
                    }
                    continue;
                }
            }
            if let Some(at) = at {
                sides[at].1.retain(|e| !moved.contains(&e.0));
            }
        }
    }

    /// `held_box(entity)`: the world half size of a body as it is turned.
    pub fn held_box(body: &BodyState) -> P3 {
        let size = body.half_extents;
        if body.sphere {
            return [size[0]; 3];
        }
        let rot = qmat(body.orientation);
        std::array::from_fn(|i| {
            rot[i][0].abs() * size[0] + rot[i][1].abs() * size[1] + rot[i][2].abs() * size[2]
        })
    }

    /// `fits_aperture(portal, entity)`: a body no wider and no taller than
    /// row `i`'s aperture (to within [`BODY_EDGE_TOLERANCE`]).
    pub fn fits_aperture(&self, i: usize, body: &BodyState) -> bool {
        let r = &self.rows[i];
        let b = Self::held_box(body);
        reach(&r.basis[0], &b) <= r.width * 0.5 + BODY_EDGE_TOLERANCE
            && reach(&r.basis[1], &b) <= r.height * 0.5 + BODY_EDGE_TOLERANCE
    }

    /// `segment_through(start, end)`: the open aperture the segment goes
    /// into, front to back, as `(row, partner row, t)` with `t` the
    /// fraction of the way where it crosses; the nearest when several.
    pub fn segment_through(&self, start: P3, end: P3) -> Option<(usize, usize, f64)> {
        let mut best: Option<(usize, usize, f64)> = None;
        for i in 0..self.rows.len() {
            let Some(b) = self.pair_open(i) else { continue };
            let p = &self.rows[i];
            let [nx, ny, nz] = p.basis[2];
            let [ox, oy, oz] = p.pos;
            let s0 = (start[0] - ox) * nx + (start[1] - oy) * ny + (start[2] - oz) * nz;
            let s1 = (end[0] - ox) * nx + (end[1] - oy) * ny + (end[2] - oz) * nz;
            if !(s0 >= 0.0 && s1 < 0.0) {
                continue;
            }
            let t = if s0 - s1 > 1e-9 { s0 / (s0 - s1) } else { 0.0 };
            let hit: P3 = std::array::from_fn(|k| start[k] + (end[k] - start[k]) * t);
            let local = to_local(p.pos, &p.basis, hit);
            if local[0].abs() > p.width * 0.5 || local[1].abs() > p.height * 0.5 {
                continue;
            }
            if best.map_or(true, |(_, _, bt)| t < bt) {
                best = Some((i, b, t));
            }
        }
        best
    }

    /// `map_through(portal_a, portal_b, point)`.
    pub fn map_through(&self, a: usize, b: usize, point: P3) -> P3 {
        let (pa, pb) = (&self.rows[a], &self.rows[b]);
        super::map_point(pa.pos, &pa.basis, pb.pos, &pb.basis, point)
    }

    /// `yaw_turn(portal_a, portal_b)`: how far a facing turns about the
    /// vertical going through the pair, in radians.
    pub fn yaw_turn(&self, a: usize, b: usize) -> f64 {
        let (ba, bb) = (&self.rows[a].basis, &self.rows[b].basis);
        let n = ba[2];
        let into = [-n[0], -n[1], -n[2]];
        let out = super::map_direction(ba, bb, into);
        if into[0].abs() + into[2].abs() < 1e-6 || out[0].abs() + out[2].abs() < 1e-6 {
            return 0.0;
        }
        fio_math::det::atan2(out[0], out[2]) - fio_math::det::atan2(into[0], into[2])
    }

    /// `take_held_through(entity, portal_a, portal_b)`: a held body taken
    /// through the pair once its leading face has gone into row `a`'s
    /// aperture, front to back, wholly inside it (held bodies are left out
    /// of the portals' own crossing test: the hands ask). Whether it went;
    /// one that went is added to [`Portals::held_transits`].
    pub fn take_held_through(
        &mut self,
        w: &mut impl BodyWorld,
        entity: ObjectRef,
        a: usize,
        b: usize,
    ) -> bool {
        let Some(body) = w.body(entity) else {
            return false;
        };
        if !(self.rows[a].active && self.rows[b].active) {
            return false;
        }
        let half = Self::held_box(&body);
        let pa = &self.rows[a];
        let [right, up, normal] = &pa.basis;
        let local = to_local(pa.pos, &pa.basis, body.centre);
        let reach_n = reach(normal, &half);
        let face = local[2] - reach_n + BODY_FACE_TOLERANCE;
        // Deviation: Python refuses one whose centre is behind the plane.
        // A held body leads the hands by up to a physics step, so at a walk
        // its centre is often past the plane on the tick the hands first
        // reach through, and Python then leaves it behind the portal.
        if local[2] < -reach_n || face >= 0.0 {
            return false; // wholly behind it, or not into it yet
        }
        let (w2, h2) = (pa.width * 0.5, pa.height * 0.5);
        let (ext_r, ext_u) = (reach(right, &half), reach(up, &half));
        if local[0].abs() + ext_r > w2 + BODY_EDGE_TOLERANCE
            || local[1].abs() + ext_u > h2 + BODY_EDGE_TOLERANCE
        {
            return false;
        }
        if !self.transit_body(w, entity, a, b, 0.0, reach_n) {
            return false;
        }
        let (from, to) = (self.rows[a].handle, self.rows[b].handle);
        self.held_transits.push(BodyTransit { entity, from, to });
        true
    }

    /// `_carry_held_through(portal_a, portal_b, delta, before, after)`: the
    /// player has just gone through `from`, from `before` to `after`; the
    /// body they hold (`held`) goes with them. One still on the entrance
    /// side (nearer where the player was, not wholly behind the plane) is
    /// taken through if it fits the aperture; one already through stays.
    /// False when the hands must let go of it (too big for the aperture,
    /// or it could not be put through). A body taken through is added to
    /// `out` (`portal_body_transit`).
    #[allow(clippy::too_many_arguments)]
    pub fn carry_held_through(
        &mut self,
        w: &mut impl BodyWorld,
        held: ObjectRef,
        from: Handle,
        to: Handle,
        delta: f64,
        before: P3,
        after: P3,
        out: &mut Vec<BodyTransit>,
    ) -> bool {
        let (Some(a), Some(b)) = (
            self.rows.iter().position(|r| r.handle == from),
            self.rows.iter().position(|r| r.handle == to),
        ) else {
            return true;
        };
        let Some(body) = w.body(held) else {
            return true;
        };
        let centre = body.centre;
        let pa = &self.rows[a];
        let local = to_local(pa.pos, &pa.basis, centre);
        let near = |p: P3| {
            let d: P3 = std::array::from_fn(|i| centre[i] - p[i]);
            d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
        };
        if !(near(before) < near(after) && local[2] >= -BODY_FACE_TOLERANCE) {
            return true;
        }
        if !self.fits_aperture(a, &body) {
            eprintln!(
                "[Portal] The carried prop is too big for '{:?}': dropped",
                pa.handle
            );
            return false;
        }
        let reach_n = reach(&pa.basis[2], &Self::held_box(&body));
        if !self.transit_body(w, held, a, b, delta, reach_n) {
            return false;
        }
        out.push(BodyTransit {
            entity: held,
            from,
            to,
        });
        true
    }

    /// `_transit_body(world, entity, portal_a, portal_b, delta, reach_n)`.
    fn transit_body(
        &mut self,
        w: &mut impl BodyWorld,
        entity: ObjectRef,
        a: usize,
        b: usize,
        delta: f64,
        reach_n: f64,
    ) -> bool {
        let Some(body) = w.body(entity) else {
            return false;
        };
        let (pa, pb) = (&self.rows[a], &self.rows[b]);
        let local = to_local(pa.pos, &pa.basis, body.centre);
        let hit = [local[0], local[1], 0.0];
        let va = self.point_velocity(a, hit, delta);
        let vb = self.point_velocity(b, [-hit[0], hit[1], 0.0], delta);
        let m = portal_turn(&pa.basis, &pb.basis);
        // Out of the exit wholly in front of it: the leading face, which
        // crossed the entrance, is now the trailing one, just clear of it.
        let exit_local = [-local[0], local[1], reach_n + BODY_EXIT_CLEARANCE];
        let at = from_local(pb.pos, &pb.basis, exit_local);
        let q = qmul(quat_from_matrix(&m), body.orientation);
        let size = body.half_extents;
        let half = if body.sphere {
            [size[0]; 3]
        } else {
            let rot = qmat(q);
            std::array::from_fn(|i| {
                rot[i][0].abs() * size[0] + rot[i][1].abs() * size[1] + rot[i][2].abs() * size[2]
            })
        };
        let at = {
            let w: &_ = w;
            self.safe_exit_by(b, at, &half, |lo, hi| w.fits(lo, hi), "Body")
        };
        let v = body.velocity;
        let mv = turn(&m, [v[0] - va[0], v[1] - va[1], v[2] - va[2]]);
        let velocity = [mv[0] + vb[0], mv[1] + vb[1], mv[2] + vb[2]];
        let spin = turn(&m, body.spin);
        if !w.teleport(entity, at, q, velocity, spin) {
            return false;
        }
        let (pa, pb) = (&self.rows[a], &self.rows[b]);
        if let Some(name) = pa
            .transit_sound
            .clone()
            .or_else(|| pb.transit_sound.clone())
        {
            self.events.push(PortalEvent::Sound {
                name,
                from: pa.handle,
                to: pb.handle,
            });
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::portals::basis_from_rotation;

    #[test]
    fn the_turn_maps_the_entrance_normal_onto_the_exit_back() {
        let a = basis_from_rotation([0.0, -90.0, 0.0]);
        let b = basis_from_rotation([90.0, 0.0, 0.0]);
        let m = portal_turn(&a, &b);
        let into = turn(&m, [-a[2][0], -a[2][1], -a[2][2]]);
        for k in 0..3 {
            assert!((into[k] - b[2][k]).abs() < 1e-12, "{into:?}");
        }
        // The quaternion of the turn turns as the matrix does.
        let q = quat_from_matrix(&m);
        let r = qmat(q);
        for i in 0..3 {
            for j in 0..3 {
                assert!((r[i][j] - m[i][j]).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn a_face_crossing_inside_the_aperture_is_found_once() {
        let basis = basis_from_rotation([0.0, 0.0, 0.0]);
        let h = ObjectRef::Brush(Handle { slot: 3, gen: 0 });
        let cand = |z: f64| BodyCandidate {
            entity: h,
            centre: [0.0, 0.0, z],
            reach: [10.0, 10.0, 10.0],
        };
        let (mut now, mut crossed) = (Vec::new(), Vec::new());
        crossings(
            [0.0; 3],
            &basis,
            50.0,
            50.0,
            &[cand(20.0)],
            None,
            &mut now,
            &mut crossed,
        );
        assert!(crossed.is_empty());
        let before = now.clone();
        crossings(
            [0.0; 3],
            &basis,
            50.0,
            50.0,
            &[cand(5.0)],
            Some(&before),
            &mut now,
            &mut crossed,
        );
        assert_eq!(crossed, [(0, 10.0)]);
        // Too wide for the aperture: not taken.
        let wide = BodyCandidate {
            reach: [60.0, 10.0, 10.0],
            ..cand(5.0)
        };
        crossings(
            [0.0; 3],
            &basis,
            50.0,
            50.0,
            &[wide],
            Some(&before),
            &mut now,
            &mut crossed,
        );
        assert!(crossed.is_empty());
    }
}
