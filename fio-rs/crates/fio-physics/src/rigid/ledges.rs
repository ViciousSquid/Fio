//! Ledges: where a body's edge goes over the edge of what holds it up.
//!
//! Doom 3's polygon contacts (`idClip::Contacts`) end where the supporting
//! face ends; Soma's point contacts sit at the corners, so a box half over
//! a ledge would be held by its corners alone. These contacts put one at
//! the last point along the edge that still meets the floor.
//!
//! Python reference: `engine/physics/rigid.py` -- `_template_edges`
//! (`_BOX_EDGES`, `_CYLINDER_EDGES`), `_edges`, `_ledge_edges`, `_ledge`
//! and `_world_ledges`. `_edges`, `_ledge_edges` and `_ledge` are generic
//! over what is met (the world here; another body in the body contacts),
//! through closures, as Python's take a `test` function.

use super::world::{dot_np, norm_rows, world_contacts, WorldContacts};
use super::{BOX, CYLINDER};
use crate::grid::SpatialGrid;

/// `LEDGE_STEPS`: halvings of an edge.
pub const LEDGE_STEPS: usize = 5;
/// `LEDGE_FLAT = np.sin(np.radians(2.0))` (the value Python holds).
pub const LEDGE_FLAT: f64 = 0.03489949670250097;
/// `LEDGE_DEPTH`.
pub const LEDGE_DEPTH: f64 = 0.5;

/// `_BOX_EDGES`: the twelve edges between a box's eight points.
pub const BOX_EDGES: [(usize, usize); 12] = [
    (0, 1),
    (0, 2),
    (0, 4),
    (1, 3),
    (1, 5),
    (2, 3),
    (2, 6),
    (3, 7),
    (4, 5),
    (4, 6),
    (5, 7),
    (6, 7),
];

/// `_CYLINDER_EDGES`: each rim's ring, then the lines between the rims.
pub const CYLINDER_EDGES: [(usize, usize); 24] = {
    let r = super::world::RIM_POINTS;
    let mut e = [(0, 0); 24];
    let mut k = 0;
    while k < r {
        e[k] = (k, (k + 1) % r);
        e[r + k] = (r + k, r + (k + 1) % r);
        e[2 * r + k] = (k, r + k);
        k += 1;
    }
    e
};

/// `_edges(kind, starts)`: the edges between the points of shapes whose
/// points (in `_points`' order) start at `starts`, one shape each of
/// `kind`, as index pairs into that array -- every box's, then every
/// cylinder's (a sphere has none). Appended to `ea` / `eb` (cleared).
pub fn edges(kind: &[u8], starts: &[usize], ea: &mut Vec<usize>, eb: &mut Vec<usize>) {
    ea.clear();
    eb.clear();
    for (k, template) in [(BOX, &BOX_EDGES[..]), (CYLINDER, &CYLINDER_EDGES[..])] {
        for (&s, _) in starts.iter().zip(kind).filter(|(_, &kk)| kk == k) {
            for &(i, j) in template {
                ea.push(s + i);
                eb.push(s + j);
            }
        }
    }
}

/// Scratch for [`ledge_edges`].
#[derive(Debug, Default)]
pub struct LedgeEdges {
    /// The edges kept: meeting end, clear end.
    pub a: Vec<usize>,
    pub b: Vec<usize>,
    down: Vec<[f64; 3]>,
    rows: Vec<usize>,
    meets: Vec<bool>,
}

/// `_ledge_edges(ea, eb, meets, clear, points, normal, test)`: of edges
/// `ea`-`eb`, those with one end meeting (`meets`, with `normal`) and the
/// other `clear`, lying along the surface (`LEDGE_FLAT`), the meeting end
/// first, and over an edge of it: the clear end brought down to the
/// meeting end's depth still meets nothing. `test(points, rows, out)`
/// fills `out` with whether each of `points` meets what `rows[i]`'s
/// meeting end meets. Into `out.a` / `out.b`.
#[allow(clippy::too_many_arguments)]
pub fn ledge_edges(
    ea: &[usize],
    eb: &[usize],
    meets: &[bool],
    clear: &[bool],
    points: &[[f64; 3]],
    normal: &[[f64; 3]],
    mut test: impl FnMut(&[[f64; 3]], &[usize], &mut Vec<bool>),
    out: &mut LedgeEdges,
) {
    out.a.clear();
    out.b.clear();
    // np.concatenate((ea[m[ea] & c[eb]], eb[m[eb] & c[ea]])), the same for b.
    for (&i, &j) in ea.iter().zip(eb) {
        if meets[i] && clear[j] {
            out.a.push(i);
            out.b.push(j);
        }
    }
    for (&i, &j) in ea.iter().zip(eb) {
        if meets[j] && clear[i] {
            out.a.push(j);
            out.b.push(i);
        }
    }
    if out.a.is_empty() {
        return;
    }
    out.down.clear();
    out.rows.clear();
    let mut kept = 0;
    for k in 0..out.a.len() {
        let (a, b) = (out.a[k], out.b[k]);
        let d = sub(points[b], points[a]);
        let along = dot_np(d, normal[a]);
        if !(along.abs() < LEDGE_FLAT * norm_rows(d)) {
            continue;
        }
        let n = normal[a];
        let p = points[b];
        out.down.push([p[0] - n[0] * along, p[1] - n[1] * along, p[2] - n[2] * along]);
        out.rows.push(a);
        out.a[kept] = a;
        out.b[kept] = b;
        kept += 1;
    }
    out.a.truncate(kept);
    out.b.truncate(kept);
    if kept == 0 {
        return;
    }
    out.meets.clear();
    test(&out.down, &out.rows, &mut out.meets);
    let mut kept = 0;
    for k in 0..out.a.len() {
        if !out.meets[k] {
            out.a[kept] = out.a[k];
            out.b[kept] = out.b[k];
            kept += 1;
        }
    }
    out.a.truncate(kept);
    out.b.truncate(kept);
}

/// `_ledge`'s result and scratch.
#[derive(Debug, Default)]
pub struct Ledge {
    /// How far along each edge the last point that still meets is.
    pub t: Vec<f64>,
    /// That contact.
    pub depth: Vec<f64>,
    pub normal: Vec<[f64; 3]>,
    hi: Vec<f64>,
    mid: Vec<f64>,
    ok: Vec<bool>,
    d: Vec<f64>,
    n: Vec<[f64; 3]>,
}

/// `_ledge(test, n)`: for each of `n` edges (0 at the end that meets, 1 at
/// the end that does not), halved `LEDGE_STEPS` times. `test(t, ok, d,
/// normal)` fills the three (cleared) with whether the point at `t[i]` on
/// edge `i` meets, and that contact.
pub fn ledge(
    n: usize,
    mut test: impl FnMut(&[f64], &mut Vec<bool>, &mut Vec<f64>, &mut Vec<[f64; 3]>),
    out: &mut Ledge,
) {
    out.t.clear();
    out.t.resize(n, 0.0);
    out.hi.clear();
    out.hi.resize(n, 1.0);
    out.depth.clear();
    out.depth.resize(n, 0.0);
    out.normal.clear();
    out.normal.resize(n, [0.0; 3]);
    for _ in 0..LEDGE_STEPS {
        out.mid.clear();
        out.mid
            .extend(out.t.iter().zip(&out.hi).map(|(lo, hi)| (lo + hi) * 0.5));
        out.ok.clear();
        out.d.clear();
        out.n.clear();
        test(&out.mid, &mut out.ok, &mut out.d, &mut out.n);
        for i in 0..n {
            if out.ok[i] {
                out.t[i] = out.mid[i];
                out.depth[i] = out.d[i];
                out.normal[i] = out.n[i];
            } else {
                out.hi[i] = out.mid[i];
            }
        }
    }
}

#[inline]
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `_world_ledges`' result (`(body, point, normal, depth)`, empty for
/// Python's None) and scratch.
#[derive(Debug, Default)]
pub struct WorldLedges {
    pub body: Vec<usize>,
    pub point: Vec<[f64; 3]>,
    pub normal: Vec<[f64; 3]>,
    pub depth: Vec<f64>,
    starts: Vec<usize>,
    kinds: Vec<u8>,
    ea: Vec<usize>,
    eb: Vec<usize>,
    floor: Vec<bool>,
    clear: Vec<bool>,
    pairs: LedgeEdges,
    ledge: Ledge,
    centres: Vec<[f64; 3]>,
    probe: Vec<[f64; 3]>,
    probe_before: Vec<[f64; 3]>,
    contacts: WorldContacts,
}

/// `_world_ledges(grid, kind, x, owner, world, before, depth, normal)`:
/// the contacts where a body's edge goes over the edge of a floor.
/// `kind` / `x` per body; `owner` / `world` / `before` / `depth` /
/// `normal` per point (`world_contacts`' result for `world`), each body's
/// points together in `_points`' order.
#[allow(clippy::too_many_arguments)]
pub fn world_ledges(
    grid: &SpatialGrid,
    kind: &[u8],
    x: &[[f64; 3]],
    owner: &[usize],
    world: &[[f64; 3]],
    before: &[[f64; 3]],
    depth: &[f64],
    normal: &[[f64; 3]],
    out: &mut WorldLedges,
) {
    out.body.clear();
    out.point.clear();
    out.normal.clear();
    out.depth.clear();
    if owner.is_empty() {
        return;
    }
    out.starts.clear();
    out.kinds.clear();
    for i in 0..owner.len() {
        if i == 0 || owner[i] != owner[i - 1] {
            out.starts.push(i);
            out.kinds.push(kind[owner[i]]);
        }
    }
    edges(&out.kinds, &out.starts, &mut out.ea, &mut out.eb);
    out.floor.clear();
    out.floor
        .extend(depth.iter().zip(normal).map(|(d, n)| *d > 0.0 && n[1] > 0.5));
    out.clear.clear();
    out.clear.extend(depth.iter().map(|d| *d <= 0.0));
    {
        let contacts = &mut out.contacts;
        let centres = &mut out.centres;
        ledge_edges(
            &out.ea,
            &out.eb,
            &out.floor,
            &out.clear,
            world,
            normal,
            |points, rows, meets| {
                centres.clear();
                centres.extend(rows.iter().map(|&r| x[owner[r]]));
                world_contacts(grid, points, points, Some(centres), contacts);
                meets.extend(
                    contacts
                        .depth
                        .iter()
                        .zip(&contacts.normal)
                        .map(|(d, n)| *d > 0.0 && n[1] > 0.5),
                );
            },
            &mut out.pairs,
        );
    }
    let n = out.pairs.a.len();
    if n == 0 {
        return;
    }
    out.centres.clear();
    out.centres.extend(out.pairs.a.iter().map(|&a| x[owner[a]]));
    {
        let (a, b) = (&out.pairs.a, &out.pairs.b);
        let (probe, probe_before, contacts, centres) = (
            &mut out.probe,
            &mut out.probe_before,
            &mut out.contacts,
            &out.centres,
        );
        ledge(
            n,
            |t, ok, dd, nn| {
                probe.clear();
                probe_before.clear();
                for i in 0..n {
                    let (pa, pb) = (world[a[i]], world[b[i]]);
                    let d = sub(pb, pa);
                    probe.push([pa[0] + d[0] * t[i], pa[1] + d[1] * t[i], pa[2] + d[2] * t[i]]);
                    let (qa, qb) = (before[a[i]], before[b[i]]);
                    let db = sub(qb, qa);
                    probe_before.push([
                        qa[0] + db[0] * t[i],
                        qa[1] + db[1] * t[i],
                        qa[2] + db[2] * t[i],
                    ]);
                }
                world_contacts(grid, probe, probe_before, Some(centres), contacts);
                for i in 0..n {
                    let (d, nrm) = (contacts.depth[i], contacts.normal[i]);
                    ok.push(d > 0.0 && nrm[1] > 0.5);
                    dd.push(d);
                    nn.push(nrm);
                }
            },
            &mut out.ledge,
        );
    }
    for i in 0..n {
        let (a, b) = (out.pairs.a[i], out.pairs.b[i]);
        let t = out.ledge.t[i];
        let dd = out.ledge.depth[i];
        if !(t > 0.0 && dd >= LEDGE_DEPTH * depth[a]) {
            continue;
        }
        let d = sub(world[b], world[a]);
        let pa = world[a];
        out.body.push(owner[a]);
        out.point.push([pa[0] + d[0] * t, pa[1] + d[1] * t, pa[2] + d[2] * t]);
        out.normal.push(out.ledge.normal[i]);
        out.depth.push(dd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_templates_are_pythons() {
        assert_eq!(CYLINDER_EDGES[7], (7, 0));
        assert_eq!(CYLINDER_EDGES[15], (15, 8));
        assert_eq!(CYLINDER_EDGES[16], (0, 8));
        assert_eq!(CYLINDER_EDGES[23], (7, 15));
    }

    /// Boxes' edges come before cylinders' whatever the order of shapes.
    #[test]
    fn edges_group_by_kind() {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        edges(&[CYLINDER, BOX], &[0, 16], &mut a, &mut b);
        assert_eq!(a.len(), 12 + 24);
        assert_eq!((a[0], b[0]), (16, 17));
        assert_eq!((a[12], b[12]), (0, 1));
    }

    /// The halving finds the last point along the edge that still meets.
    #[test]
    fn ledge_halves_to_the_edge() {
        let mut out = Ledge::default();
        ledge(
            1,
            |t, ok, d, n| {
                ok.push(t[0] < 0.3);
                d.push(1.0);
                n.push([0.0, 1.0, 0.0]);
            },
            &mut out,
        );
        assert_eq!(out.t[0], 0.28125);
        assert_eq!(out.depth[0], 1.0);
    }
}
