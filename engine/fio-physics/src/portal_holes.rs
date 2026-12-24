//! The hole a portal cuts in the wall it stands on, for the player's
//! collision (`engine/portal_holes.py`).
//!
//! An active, linked portal opens a hole for the player: the aperture
//! rectangle carried back behind the plane, [`HOLE_DEPTH`] deep. The world
//! boxes the player collides with this tick are handed over with that box
//! cut out of them, in up to six pieces each (`carve_box`, `PortalHole.cut`,
//! `carve_brushes`, `carve_gathered`). Only an axis-aligned portal is cut
//! (`hole_box`), only out of a wall that is a box -- a box brush, or a
//! convex brush whose six faces lie along the world axes (`_is_box`) -- and
//! never out of a mover, door or physics brush (`_cuttable`).
//!
//! Python keeps the pieces of each wall per hole between ticks; that cache
//! is a pure function of the wall's box and the holes, so it is not kept
//! here. What *is* kept is the arithmetic: a piece is a dict
//! `{'pos': (lo + hi) * 0.5, 'size': hi - lo}` whose AABB the passes read
//! through `brush_aabb_bounds` (`glm.vec3`, so `f32`), and a piece cut again
//! by a second hole is cut from those `f32` bounds.

use fio_json::{Map, Value};

use crate::grid::{aabb_of, Collider};

/// How far behind the aperture plane the hole goes.
pub const HOLE_DEPTH: f64 = 96.0;
/// How far in front of the plane the hole starts.
pub const HOLE_FRONT: f64 = 1.0;
/// A basis axis within this of a world axis counts as that axis.
const AXIS_EPS: f64 = 1e-4;

/// A portal frame `(right, up, normal)`.
pub type Basis = [[f64; 3]; 3];

/// `_world_axis(v)`: `(index, sign)` of the world axis `v` lies along.
fn world_axis(v: &[f64; 3]) -> Option<(usize, f64)> {
    for i in 0..3 {
        if (v[i].abs() - 1.0).abs() <= AXIS_EPS {
            let others = (0..3)
                .filter(|&j| j != i)
                .map(|j| v[j].abs())
                .fold(f64::NEG_INFINITY, f64::max);
            if others <= AXIS_EPS {
                return Some((i, if v[i] > 0.0 { 1.0 } else { -1.0 }));
            }
        }
    }
    None
}

/// `hole_box(pos, basis, width, height)`: the hole behind an aperture as a
/// world box `(lo, hi)`, or `None` for a portal whose frame is not along the
/// world axes.
pub fn hole_box(
    pos: [f64; 3],
    basis: &Basis,
    width: f64,
    height: f64,
) -> Option<([f64; 3], [f64; 3])> {
    let (ri, _) = world_axis(&basis[0])?;
    let (ui, _) = world_axis(&basis[1])?;
    let (ni, ns) = world_axis(&basis[2])?;
    if ri == ui || ri == ni || ui == ni {
        return None;
    }
    let w2 = width.max(16.0) * 0.5;
    let h2 = height.max(16.0) * 0.5;
    let mut lo = [0.0; 3];
    let mut hi = [0.0; 3];
    for (index, half) in [(ri, w2), (ui, h2)] {
        lo[index] = pos[index] - half;
        hi[index] = pos[index] + half;
    }
    let a = pos[ni] + ns * HOLE_FRONT;
    let b = pos[ni] - ns * HOLE_DEPTH;
    lo[ni] = if b < a { b } else { a };
    hi[ni] = if b > a { b } else { a };
    Some((lo, hi))
}

/// `carve_box(lo, hi, hole_lo, hole_hi)`: the box with the hole taken out,
/// as boxes that do not overlap; the box itself when the two only touch or
/// miss.
pub fn carve_box(
    lo: [f64; 3],
    hi: [f64; 3],
    hole_lo: [f64; 3],
    hole_hi: [f64; 3],
) -> Vec<([f64; 3], [f64; 3])> {
    for i in 0..3 {
        if hole_hi[i] <= lo[i] || hole_lo[i] >= hi[i] {
            return vec![(lo, hi)];
        }
    }
    let mut pieces = Vec::new();
    let mut rest_lo = lo;
    let mut rest_hi = hi;
    for i in 0..3 {
        if rest_lo[i] < hole_lo[i] {
            let mut piece_hi = rest_hi;
            piece_hi[i] = hole_lo[i];
            pieces.push((rest_lo, piece_hi));
            rest_lo[i] = hole_lo[i];
        }
        if rest_hi[i] > hole_hi[i] {
            let mut piece_lo = rest_lo;
            piece_lo[i] = hole_hi[i];
            pieces.push((piece_lo, rest_hi));
            rest_hi[i] = hole_hi[i];
        }
    }
    pieces
}

/// One portal's hole. `id` stands for the Python object's identity
/// (`hole is h`): the portal runtime gives every hole it cuts a new one.
#[derive(Clone, Debug, PartialEq)]
pub struct PortalHole {
    pub lo: [f64; 3],
    pub hi: [f64; 3],
    pub id: u64,
}

/// A wall piece as `_piece(lo, hi)` builds it: `pos`, `size`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub pos: [f64; 3],
    pub size: [f64; 3],
}

impl Piece {
    fn new(lo: [f64; 3], hi: [f64; 3]) -> Piece {
        Piece {
            pos: [
                (lo[0] + hi[0]) * 0.5,
                (lo[1] + hi[1]) * 0.5,
                (lo[2] + hi[2]) * 0.5,
            ],
            size: [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]],
        }
    }

    /// `brush_aabb_bounds(piece)`: `glm.vec3(pos) -/+ glm.vec3(size) * 0.5`.
    pub fn aabb(&self) -> [f64; 6] {
        let (p, s) = (&self.pos, &self.size);
        aabb_of(&[p[0], p[1], p[2], s[0] * 0.5, s[1] * 0.5, s[2] * 0.5])
    }

    /// `world_bounds(piece)`: the plain box rule in `f64`.
    pub fn bounds(&self) -> [f64; 6] {
        let (p, s) = (&self.pos, &self.size);
        let (hx, hy, hz) = (s[0] * 0.5, s[1] * 0.5, s[2] * 0.5);
        [
            p[0] - hx,
            p[1] - hy,
            p[2] - hz,
            p[0] + hx,
            p[1] + hy,
            p[2] + hz,
        ]
    }
}

impl PortalHole {
    pub fn new(lo: [f64; 3], hi: [f64; 3], id: u64) -> PortalHole {
        PortalHole { lo, hi, id }
    }

    /// `touches(bounds)`.
    pub fn touches(&self, b: &[f64; 6]) -> bool {
        let (lo, hi) = (&self.lo, &self.hi);
        b[3] > lo[0] && b[0] < hi[0] && b[4] > lo[1] && b[1] < hi[1] && b[5] > lo[2] && b[2] < hi[2]
    }

    /// `_carve(bounds)`.
    fn carve(&self, b: &[f64; 6]) -> Vec<Piece> {
        carve_box([b[0], b[1], b[2]], [b[3], b[4], b[5]], self.lo, self.hi)
            .into_iter()
            .map(|(lo, hi)| Piece::new(lo, hi))
            .collect()
    }

    /// `cut(brush, bounds, rest)`: the pieces of the box `bounds` outside
    /// this hole, and outside each hole in `rest` too.
    pub fn cut(&self, bounds: &[f64; 6], rest: &[&PortalHole]) -> Vec<Piece> {
        let mut pieces = self.carve(bounds);
        for hole in rest {
            let mut out = Vec::new();
            for piece in pieces {
                let b = piece.aabb();
                if hole.touches(&b) {
                    out.extend(hole.carve(&b));
                } else {
                    out.push(piece);
                }
            }
            pieces = out;
        }
        pieces
    }
}

fn truthy(rec: &Map, key: &str) -> bool {
    rec.get(key).is_some_and(Value::truthy)
}

/// `_cuttable(brush)`.
pub fn cuttable(rec: &Map) -> bool {
    !(truthy(rec, "is_mover")
        || truthy(rec, "is_door")
        || truthy(rec, "is_physics")
        || truthy(rec, "_physics_body"))
}

/// `_is_box(brush)`: a convex brush whose six faces lie along world axes.
pub fn is_box(rec: &Map) -> bool {
    let Some(Value::Object(geometry)) = rec.get("geometry") else {
        return false;
    };
    let Some(planes) = geometry.get("planes").and_then(Value::as_array) else {
        return false;
    };
    if planes.len() != 6 {
        return false;
    }
    planes.iter().all(|plane| {
        let Some(n) = plane
            .as_object()
            .and_then(|p| p.get("n"))
            .and_then(Value::as_array)
        else {
            return false;
        };
        if n.len() < 3 {
            return false;
        }
        let v = [
            n[0].as_f64().unwrap_or(f64::NAN),
            n[1].as_f64().unwrap_or(f64::NAN),
            n[2].as_f64().unwrap_or(f64::NAN),
        ];
        world_axis(&v).is_some()
    })
}

/// A piece as the player's box passes collide with it: the wall's handle
/// (what the player stands on), the piece's own boxes, no shape.
fn piece_collider(wall: &Collider, piece: &Piece) -> Collider {
    Collider {
        handle: wall.handle,
        aabb: piece.aabb(),
        bounds: piece.bounds(),
        shape: None,
        kind: 0,
        blocks_player: true,
    }
}

/// `carve_gathered(aabb_brushes, mesh_brushes, mesh_shapes, holes)`: the
/// player's gathered colliders with `holes` cut out. A box-shaped convex
/// brush a hole touches leaves the shape passes for the box passes, in
/// pieces. `record` answers a collider's brush record (its flags and
/// planes).
pub fn carve_gathered<'r>(
    aabb: Vec<Collider>,
    mesh: Vec<Collider>,
    holes: &[PortalHole],
    record: impl Fn(&Collider) -> Option<&'r Map>,
) -> (Vec<Collider>, Vec<Collider>) {
    if holes.is_empty() {
        return (aabb, mesh);
    }
    let mut aabb = aabb;
    let mut kept_mesh = Vec::with_capacity(mesh.len());
    for c in mesh {
        let moves = record(&c).is_some_and(|rec| cuttable(rec) && is_box(rec))
            && holes.iter().any(|h| h.touches(&c.aabb));
        if moves {
            aabb.push(c);
        } else {
            kept_mesh.push(c);
        }
    }
    // carve_brushes
    let mut out = Vec::with_capacity(aabb.len());
    for c in aabb {
        if !record(&c).map_or(true, cuttable) {
            out.push(c);
            continue;
        }
        let touching: Vec<&PortalHole> = holes.iter().filter(|h| h.touches(&c.aabb)).collect();
        if touching.is_empty() {
            out.push(c);
            continue;
        }
        for piece in touching[0].cut(&c.aabb, &touching[1..]) {
            out.push(piece_collider(&c, &piece));
        }
    }
    (out, kept_mesh)
}

#[cfg(test)]
mod tests {
    //! Ports of `tests/engine/test_portal_holes.py` (the geometry cases).
    use super::*;

    const IDENT: Basis = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

    #[test]
    fn hole_runs_from_front_to_depth_behind_the_plane() {
        // A portal at the origin facing +z: 1 in front, 96 behind.
        let (lo, hi) = hole_box([0.0, 100.0, 0.0], &IDENT, 128.0, 256.0).unwrap();
        assert_eq!(lo, [-64.0, -28.0, -96.0]);
        assert_eq!(hi, [64.0, 228.0, 1.0]);
        // Facing -x (yaw 270): right is +z... any axis permutation works.
        let basis = [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]];
        let (lo, hi) = hole_box([480.0, 192.0, -448.0], &basis, 200.0, 256.0).unwrap();
        assert_eq!(lo, [479.0, 64.0, -548.0]);
        assert_eq!(hi, [576.0, 320.0, -348.0]);
    }

    #[test]
    fn a_turned_portal_cuts_no_hole() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let basis = [[s, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, s]];
        assert!(hole_box([0.0; 3], &basis, 128.0, 256.0).is_none());
    }

    #[test]
    fn carve_box_leaves_up_to_six_pieces_that_tile_the_rest() {
        let pieces = carve_box([0.0; 3], [10.0; 3], [4.0; 3], [6.0; 3]);
        assert_eq!(pieces.len(), 6);
        let volume: f64 = pieces
            .iter()
            .map(|(lo, hi)| (hi[0] - lo[0]) * (hi[1] - lo[1]) * (hi[2] - lo[2]))
            .sum();
        assert_eq!(volume, 1000.0 - 8.0);
        // Touching or missing: the box as it is.
        assert_eq!(
            carve_box([0.0; 3], [10.0; 3], [10.0, 0.0, 0.0], [12.0, 10.0, 10.0]),
            vec![([0.0; 3], [10.0; 3])]
        );
    }

    #[test]
    fn a_second_hole_cuts_the_first_holes_pieces() {
        let a = PortalHole::new([2.0, 2.0, -1.0], [4.0, 4.0, 11.0], 1);
        let b = PortalHole::new([6.0, 6.0, -1.0], [8.0, 8.0, 11.0], 2);
        let wall = [0.0, 0.0, 0.0, 10.0, 10.0, 10.0];
        let pieces = a.cut(&wall, &[&b]);
        let volume: f64 = pieces
            .iter()
            .map(|p| p.size[0] * p.size[1] * p.size[2])
            .sum();
        assert_eq!(volume, 1000.0 - 40.0 - 40.0);
        for p in &pieces {
            let bb = p.bounds();
            assert!(!a.touches(&bb) && !b.touches(&bb));
        }
    }

    #[test]
    fn only_six_axis_planes_make_a_box() {
        let rec = fio_json::parse_bytes(
            br#"{"geometry": {"planes": [{"n": [1.0, 0.0, 0.0], "d": 1}, {"n": [-1.0, 0.0, 0.0], "d": 1},
            {"n": [0.0, 1.0, 0.0], "d": 1}, {"n": [0.0, -1.0, 0.0], "d": 1}, {"n": [0.0, 0.0, 1.0], "d": 1},
            {"n": [0.0, 0.0, -1.0], "d": 1}]}}"#,
        )
        .unwrap();
        assert!(is_box(rec.as_object().unwrap()));
        let rec =
            fio_json::parse_bytes(br#"{"geometry": {"planes": [{"n": [0.6, 0.8, 0.0], "d": 1}]}}"#)
                .unwrap();
        assert!(!is_box(rec.as_object().unwrap()));
        let rec = fio_json::parse_bytes(br#"{"is_door": true}"#).unwrap();
        assert!(!cuttable(rec.as_object().unwrap()));
    }
}
