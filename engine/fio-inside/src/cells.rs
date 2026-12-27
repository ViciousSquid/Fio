//! The space of a map cut into convex cells by the faces of its brushes, and
//! the openings between them: what Autocaulk floods to tell the inside from
//! the void (as Quake's qbsp does for its "outside fill"). Exact, with no
//! grid: a wall may be as thin and a brush as crooked as it likes.
//!
//! * The map is halved along the axes until few brushes are left in a part,
//!   then cut by the brushes' own faces until every part is either all brush
//!   or all air ([`Leaf`]). The parts are worked out on every core and joined
//!   in their order: the same map gives the same cells every time.
//! * Two cells that touch have a [`Link`]: how wide the opening between them
//!   is where it is narrowest. That is what tells a hairline between two
//!   walls from a window.
//! * A flat cell is a narrow place too: over the top of a wall, under a
//!   ceiling a little too high, it opens wide to the room and to the void. So
//!   a way through a cell that is not straight across it is no wider than the
//!   cell is thick ([`Space::exits`]).

use fio_math::DVec3;

/// Two planes nearer than this are one.
pub const EPS: f64 = 0.02;
/// An opening narrower than this is none: two brushes that touch.
pub const HAIR: f64 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    /// Unit, outward of the brush.
    pub n: DVec3,
    pub d: f64,
}

impl Plane {
    pub fn off(&self, p: DVec3) -> f64 {
        self.n.dot(p) - self.d
    }
}

/// A convex brush that nothing is seen through.
#[derive(Clone, Debug)]
pub struct Body {
    pub sides: Vec<(Plane, Vec<DVec3>)>,
    pub lo: DVec3,
    pub hi: DVec3,
    /// A face of it is drawn with nothing: it may be looked into.
    pub window: bool,
}

impl Body {
    /// One that is inside where `n . p <= d` of every one of `planes`
    /// (`[n, d]`), or the box `lo` to `hi` with none. None: nothing is.
    pub fn of(planes: &[[f64; 4]], lo: DVec3, hi: DVec3) -> Option<Body> {
        let mut all: Vec<Plane> = planes
            .iter()
            .map(|p| Plane {
                n: DVec3::new(p[0], p[1], p[2]),
                d: p[3],
            })
            .collect();
        if all.is_empty() {
            for (n, d) in [
                (DVec3::X, [lo.x, hi.x]),
                (DVec3::Y, [lo.y, hi.y]),
                (DVec3::Z, [lo.z, hi.z]),
            ] {
                all.extend([Plane { n: -n, d: -d[0] }, Plane { n, d: d[1] }]);
            }
        }
        let (mid, size) = ((lo + hi) * 0.5, (hi - lo).length() + 1.0);
        let side = |(i, p): (usize, &Plane)| {
            let mut poly = sheet(p, mid, size);
            for (_, q) in all.iter().enumerate().filter(|q| q.0 != i) {
                match cut(&poly, q, 1e-6) {
                    Some((_, behind)) => poly = behind,
                    // (The same side twice: the first has it.)
                    None if q.n.dot(p.n) < 0.0 || all[..i].contains(q) => return None,
                    None => {}
                }
            }
            (poly.len() >= 3).then_some((*p, poly))
        };
        let sides: Vec<_> = all.iter().enumerate().filter_map(side).collect();
        (sides.len() >= 4).then_some(Body {
            sides,
            lo,
            hi,
            window: false,
        })
    }
}

/// An all-air or all-brush cell.
#[derive(Clone, Debug, Default)]
pub struct Leaf {
    /// Brush, whatever happens.
    pub solid: bool,
    /// The [`Body::window`] brushes that fill it.
    pub windows: Vec<u32>,
}

/// The opening from one cell to another.
#[derive(Clone, Copy, Debug)]
pub struct Link {
    pub to: u32,
    pub width: f64,
    pub at: DVec3,
}

#[derive(Clone, Debug)]
struct Node {
    plane: Plane,
    /// In front of the plane and behind it: a node, or `!leaf`.
    kids: [i32; 2],
}

/// The way through a [`Link`], and its opening's corners.
#[derive(Clone, Copy, Debug)]
struct Way {
    dir: DVec3,
    first: u32,
    many: u32,
}

/// A step of a flood that takes the widest opening first: how wide, by which
/// link, the void's or the inside's. (The inside is first where both are as
/// wide.)
struct Step(f64, u32, bool);

impl PartialEq for Step {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o).is_eq()
    }
}
impl Eq for Step {}
impl PartialOrd for Step {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Step {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (self.0.total_cmp(&o.0)).then((o.2, o.1).cmp(&(self.2, self.1)))
    }
}

pub struct Space {
    nodes: Vec<Node>,
    pub leaves: Vec<Leaf>,
    root: i32,
    /// `links[first[i]..first[i + 1]]` lead out of leaf `i`; after those of
    /// all leaves are the ones in from the edge of everything.
    first: Vec<u32>,
    links: Vec<Link>,
    ways: Vec<Way>,
    points: Vec<DVec3>,
    pub lo: DVec3,
    pub hi: DVec3,
    /// The corners of leaf `i`: `corners[corner[i]..corner[i + 1]]`.
    corner: Vec<u32>,
    corners: Vec<DVec3>,
    /// How thick a leaf is where it is thinnest, and which way that is.
    thin: Vec<(f64, DVec3)>,
    /// The node a leaf hangs from, and whether in front of it; so the nodes.
    leaf_above: Vec<(i32, bool)>,
    above: Vec<(i32, bool)>,
}

// -- polygons ------------------------------------------------------------------

/// A convex polygon cut by `plane`: in front, behind. One that lies in the
/// plane is neither (`None`).
type Halves = Option<(Vec<DVec3>, Vec<DVec3>)>;

fn cut(poly: &[DVec3], plane: &Plane, eps: f64) -> Halves {
    let off: Vec<f64> = poly.iter().map(|p| plane.off(*p)).collect();
    let (most, least) = off
        .iter()
        .fold((f64::MIN, f64::MAX), |(a, b), &d| (a.max(d), b.min(d)));
    if most <= eps && least >= -eps {
        return None;
    }
    if least >= -eps {
        return Some((poly.to_vec(), Vec::new()));
    }
    if most <= eps {
        return Some((Vec::new(), poly.to_vec()));
    }
    let (mut front, mut back) = (Vec::with_capacity(8), Vec::with_capacity(8));
    for i in 0..poly.len() {
        let (p, a) = (poly[i], off[i]);
        if a >= -eps {
            front.push(p);
        }
        if a <= eps {
            back.push(p);
        }
        let j = (i + 1) % poly.len();
        let b = off[j];
        if (a > eps && b < -eps) || (a < -eps && b > eps) {
            let q = p.lerp(poly[j], a / (a - b));
            front.push(q);
            back.push(q);
        }
    }
    Some((front, back))
}

/// How wide a convex polygon is where it is narrowest.
pub fn width(poly: &[DVec3]) -> f64 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    let mut least = f64::MAX;
    for i in 0..n {
        let e = poly[(i + 1) % n] - poly[i];
        let len = e.length();
        if len < 1e-4 {
            continue;
        }
        let e = e / len;
        let far = poly
            .iter()
            .map(|p| e.cross(*p - poly[i]).length_squared())
            .fold(0.0, f64::max);
        least = least.min(far);
    }
    if least == f64::MAX {
        0.0
    } else {
        least.sqrt()
    }
}

pub fn middle(poly: &[DVec3]) -> DVec3 {
    let sum = poly.iter().fold(DVec3::ZERO, |a, p| a + *p);
    sum / poly.len().max(1) as f64
}

pub fn area(p: &[DVec3]) -> f64 {
    let fan = (1..p.len().max(2) - 1).map(|i| (p[i] - p[0]).cross(p[i + 1] - p[0]));
    fan.fold(DVec3::ZERO, |a, b| a + b).length() * 0.5
}

/// What two openings have in common, looked at along `n`: how wide that is.
fn common(a: &[DVec3], b: &[DVec3], n: DVec3) -> f64 {
    let m = middle(a);
    let mut poly = a.to_vec();
    let mid = middle(b);
    for i in 0..b.len() {
        let (p, q) = (b[i], b[(i + 1) % b.len()]);
        let side = (q - p).cross(n).normalize_or_zero();
        if side.length_squared() < 0.5 {
            continue;
        }
        let side = if side.dot(mid - p) > 0.0 { -side } else { side };
        match cut(
            &poly,
            &Plane {
                n: side,
                d: side.dot(p),
            },
            1e-6,
        ) {
            Some((_, back)) if back.len() >= 3 => poly = back,
            _ => return 0.0,
        }
    }
    // (As wide as it is seen along `n`.)
    let flat: Vec<DVec3> = poly.iter().map(|p| *p - n * (*p - m).dot(n)).collect();
    width(&flat)
}

/// Any two directions across `n`.
fn across(n: DVec3) -> (DVec3, DVec3) {
    let a = n.abs();
    let other = if a.x <= a.y && a.x <= a.z {
        DVec3::new(1.0, 0.0, 0.0)
    } else if a.y <= a.z {
        DVec3::new(0.0, 1.0, 0.0)
    } else {
        DVec3::new(0.0, 0.0, 1.0)
    };
    let u = n.cross(other).normalize_or_zero();
    (u, n.cross(u))
}

fn sheet(plane: &Plane, about: DVec3, size: f64) -> Vec<DVec3> {
    let c = about - plane.n * plane.off(about);
    let (u, v) = across(plane.n);
    let (u, v) = (u * size, v * size);
    vec![c - u - v, c + u - v, c + u + v, c - u + v]
}

// -- cutting -------------------------------------------------------------------

/// What is left of a brush in a part of the space.
#[derive(Clone, Debug)]
struct Piece {
    body: u32,
    window: bool,
    lo: DVec3,
    hi: DVec3,
    sides: Vec<Side>,
}

#[derive(Clone, Debug)]
struct Side {
    plane: Plane,
    /// It lies on a plane that has been cut by.
    done: bool,
    pts: Vec<DVec3>,
}

impl Piece {
    fn size_up(&mut self) {
        let all = self.sides.iter().flat_map(|s| s.pts.iter());
        let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
        for p in all {
            (lo, hi) = (lo.min(*p), hi.max(*p));
        }
        (self.lo, self.hi) = (lo, hi);
    }

    /// How far it goes behind `plane` and in front of it.
    fn reach(&self, plane: &Plane) -> (f64, f64) {
        let (c, h) = ((self.lo + self.hi) * 0.5, (self.hi - self.lo) * 0.5);
        let (at, r) = (plane.off(c), plane.n.abs().dot(h));
        if at - r >= -EPS || at + r <= EPS {
            return (at - r, at + r);
        }
        let mut reach = (f64::MAX, f64::MIN);
        for p in self.sides.iter().flat_map(|s| s.pts.iter()) {
            let d = plane.off(*p);
            reach = (reach.0.min(d), reach.1.max(d));
        }
        reach
    }

    /// The faces that lie in `plane` are done with.
    fn settle(&mut self, plane: &Plane) {
        for s in self.sides.iter_mut().filter(|s| !s.done) {
            s.done = s.pts.iter().all(|p| plane.off(*p).abs() <= EPS);
        }
    }

    /// In front of `plane`, and behind it.
    fn split(mut self, plane: &Plane) -> (Option<Piece>, Option<Piece>) {
        let (least, most) = self.reach(plane);
        if least >= -EPS && most <= EPS {
            return (None, None); // thinner than anything counted
        }
        if least >= -EPS {
            self.settle(plane);
            return (Some(self), None);
        }
        if most <= EPS {
            self.settle(plane);
            return (None, Some(self));
        }
        let half = |n: DVec3, d: f64, sides: Vec<Side>, cap: &[DVec3]| {
            let mut p = Piece {
                sides,
                ..self.clone_head()
            };
            p.sides.push(Side {
                plane: Plane { n, d },
                done: true,
                pts: cap.to_vec(),
            });
            p.size_up();
            p
        };
        let (mut front, mut back) = (Vec::new(), Vec::new());
        let mut rim: Vec<DVec3> = Vec::new();
        for s in &self.sides {
            // (A face in the plane itself, of a piece on both sides of it,
            // there is none.)
            let Some((f, b)) = cut(&s.pts, plane, EPS) else {
                continue;
            };
            for (out, pts) in [(&mut front, f), (&mut back, b)] {
                if pts.len() < 3 {
                    continue;
                }
                for p in pts.iter().filter(|p| plane.off(**p).abs() <= EPS) {
                    if !rim.iter().any(|q| q.distance_squared(*p) < 1e-8) {
                        rim.push(*p);
                    }
                }
                out.push(Side { pts, ..s.clone() });
            }
        }
        // The new face, its corners in their order round the middle.
        let (c, (u, v)) = (middle(&rim), across(plane.n));
        rim.sort_by(|a, b| {
            let turn = |p: &DVec3| (*p - c).dot(v).atan2((*p - c).dot(u));
            turn(a).total_cmp(&turn(b))
        });
        let f = half(-plane.n, -plane.d, front, &rim);
        let b = half(plane.n, plane.d, back, &rim);
        (Some(f), Some(b))
    }

    fn clone_head(&self) -> Piece {
        Piece {
            body: self.body,
            window: self.window,
            lo: self.lo,
            hi: self.hi,
            sides: Vec::new(),
        }
    }
}

/// A part of the tree, its kids by their places in it.
#[derive(Default)]
struct Tree {
    nodes: Vec<Node>,
    leaves: Vec<Leaf>,
}

/// Nobody fits where it is flatter than this.
const SLIT: f64 = 32.0;
/// So much space is round the map.
pub const RIM: f64 = 256.0;
/// Parts with no more brushes than this are each worked out by one core.
const PART: usize = 48;
/// With no more than this a part is cut by the brushes' faces.
const FEW: usize = 10;
/// How many planes are weighed for a cut.
const WEIGHED: usize = 20;

type Bounds = (DVec3, DVec3);

/// Where to halve a part along an axis: where the two halves have the least
/// to do. None: it would not help.
fn halving(pieces: &[Piece], (lo, hi): Bounds) -> Option<Plane> {
    let area = |lo: DVec3, hi: DVec3| {
        let s = (hi - lo).max(DVec3::ZERO);
        s.x * s.y + s.y * s.z + s.z * s.x
    };
    let whole = area(lo, hi) * pieces.len() as f64;
    let mut best: Option<(f64, usize, f64)> = None;
    for k in 0..3 {
        if hi[k] - lo[k] < 32.0 {
            continue;
        }
        let mut at: Vec<f64> = pieces
            .iter()
            .flat_map(|p| [p.lo[k], p.hi[k]])
            .filter(|v| *v > lo[k] + 4.0 && *v < hi[k] - 4.0)
            .collect();
        at.sort_by(f64::total_cmp);
        at.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        let step = at.len().div_ceil(WEIGHED).max(1);
        for &v in at.iter().skip(step / 2).step_by(step) {
            let front = pieces.iter().filter(|p| p.hi[k] > v + EPS).count();
            let back = pieces.iter().filter(|p| p.lo[k] < v - EPS).count();
            let (mut a, mut b) = (hi, lo);
            (a[k], b[k]) = (v, v);
            let cost = area(b, hi) * front as f64 + area(lo, a) * back as f64;
            if best.is_none_or(|(c, ..)| cost < c) {
                best = Some((cost, k, v));
            }
        }
    }
    let (cost, k, v) = best?;
    let mut n = DVec3::ZERO;
    n[k] = 1.0;
    (cost < whole * 0.9).then_some(Plane { n, d: v })
}

/// The face to cut by: the one that cuts the fewest brushes in two and
/// parts the others evenly.
fn choose(pieces: &[Piece]) -> Option<Plane> {
    let mut planes: Vec<Plane> = Vec::new();
    for s in pieces
        .iter()
        .flat_map(|p| p.sides.iter())
        .filter(|s| !s.done)
    {
        planes.push(s.plane);
    }
    let step = planes.len().div_ceil(WEIGHED).max(1);
    let mut best: Option<(f64, Plane)> = None;
    for plane in planes.iter().step_by(step) {
        let (mut front, mut back, mut split) = (0i32, 0i32, 0i32);
        for p in pieces {
            let (least, most) = p.reach(plane);
            if least >= -EPS {
                front += 1;
            } else if most <= EPS {
                back += 1;
            } else {
                split += 1;
            }
        }
        let skew = plane.n.abs().max_element() < 0.9999;
        let cost = split as f64 * 4.0 + (front - back).abs() as f64 + skew as u8 as f64 * 0.5;
        if best.as_ref().is_none_or(|(c, _)| cost < *c) {
            best = Some((cost, *plane));
        }
    }
    best.map(|(_, p)| p)
}

fn part(pieces: Vec<Piece>, plane: &Plane) -> [Vec<Piece>; 2] {
    let (mut front, mut back) = (Vec::new(), Vec::new());
    for p in pieces {
        let (f, b) = p.split(plane);
        front.extend(f);
        back.extend(b);
    }
    [front, back]
}

fn halved((lo, hi): Bounds, plane: &Plane) -> [Bounds; 2] {
    let k = (0..3).find(|k| plane.n[*k] == 1.0).unwrap_or(0);
    let (mut a, mut b) = (lo, hi);
    (a[k], b[k]) = (plane.d, plane.d);
    [(a, hi), (lo, b)]
}

impl Tree {
    fn leaf(&mut self, leaf: Leaf) -> i32 {
        self.leaves.push(leaf);
        !(self.leaves.len() as i32 - 1)
    }

    fn node(&mut self, plane: Plane) -> usize {
        self.nodes.push(Node {
            plane,
            kids: [0; 2],
        });
        self.nodes.len() - 1
    }

    /// `windows`: those that fill the whole part already.
    fn grow(&mut self, mut pieces: Vec<Piece>, windows: Vec<u32>, room: Option<Bounds>) -> i32 {
        let mut windows = windows;
        let mut solid = false;
        pieces.retain(|p| {
            let fills = p.sides.iter().all(|s| s.done);
            if fills && p.window {
                windows.push(p.body);
            }
            solid |= fills && !p.window;
            !fills
        });
        if solid || pieces.is_empty() {
            return self.leaf(Leaf { solid, windows });
        }
        let halving = room
            .filter(|_| pieces.len() > FEW)
            .and_then(|r| halving(&pieces, r).map(|p| (p, halved(r, &p))));
        let (plane, rooms) = match halving {
            Some((p, [a, b])) => (p, [Some(a), Some(b)]),
            None => match choose(&pieces) {
                Some(p) => (p, [None; 2]),
                None => return self.leaf(Leaf { solid, windows }),
            },
        };
        let at = self.node(plane);
        let parts = part(pieces, &plane);
        for (k, (part, room)) in parts.into_iter().zip(rooms).enumerate() {
            let kid = self.grow(part, windows.clone(), room);
            self.nodes[at].kids[k] = kid;
        }
        at as i32
    }

    /// The top of the tree: the parts one core each works out are left in
    /// `jobs`, a leaf in the tree for each.
    fn top(
        &mut self,
        pieces: Vec<Piece>,
        room: Bounds,
        jobs: &mut Vec<(Vec<Piece>, Bounds)>,
    ) -> i32 {
        let halving = (pieces.len() > PART)
            .then(|| halving(&pieces, room))
            .flatten();
        let Some(plane) = halving else {
            jobs.push((pieces, room));
            return self.leaf(Leaf::default());
        };
        let at = self.node(plane);
        let parts = part(pieces, &plane);
        for (k, (part, room)) in parts.into_iter().zip(halved(room, &plane)).enumerate() {
            let kid = self.top(part, room, jobs);
            self.nodes[at].kids[k] = kid;
        }
        at as i32
    }
}

// -- the space -----------------------------------------------------------------

impl Space {
    pub fn of(bodies: &[Body]) -> Space {
        let (mut lo, mut hi) = (DVec3::ZERO, DVec3::ZERO);
        for (i, b) in bodies.iter().enumerate() {
            (lo, hi) = match i {
                0 => (b.lo, b.hi),
                _ => (lo.min(b.lo), hi.max(b.hi)),
            };
        }
        let room = (lo - DVec3::splat(RIM), hi + DVec3::splat(RIM));
        let pieces = bodies.iter().enumerate().map(|(i, b)| Piece {
            body: i as u32,
            window: b.window,
            lo: b.lo,
            hi: b.hi,
            sides: b
                .sides
                .iter()
                .map(|(plane, pts)| Side {
                    plane: *plane,
                    done: false,
                    pts: pts.clone(),
                })
                .collect(),
        });
        let (mut top, mut jobs) = (Tree::default(), Vec::new());
        let root = top.top(pieces.collect(), room, &mut jobs);
        let parts = fio_par::map_owned(jobs, 2, |(pieces, room)| {
            let mut t = Tree::default();
            let root = t.grow(pieces, Vec::new(), Some(room));
            (t, root)
        });
        let (mut nodes, mut leaves) = (top.nodes, Vec::new());
        // Where each part's own root went.
        let mut roots = Vec::with_capacity(parts.len());
        for (t, root) in parts {
            let (n, l) = (nodes.len() as i32, leaves.len() as i32);
            let moved = |k: i32| if k >= 0 { k + n } else { !(!k + l) };
            nodes.extend(t.nodes.into_iter().map(|node| Node {
                kids: node.kids.map(moved),
                ..node
            }));
            leaves.extend(t.leaves);
            roots.push(moved(root));
        }
        let tops = nodes.len().min(top.leaves.len().saturating_sub(1));
        for node in &mut nodes[..tops] {
            node.kids = node
                .kids
                .map(|k| if k >= 0 { k } else { roots[!k as usize] });
        }
        let root = if root >= 0 {
            root
        } else {
            roots[!root as usize]
        };
        let mut space = Space {
            nodes,
            leaves,
            root,
            first: Vec::new(),
            links: Vec::new(),
            ways: Vec::new(),
            points: Vec::new(),
            lo: room.0,
            hi: room.1,
            corner: Vec::new(),
            corners: Vec::new(),
            thin: Vec::new(),
            leaf_above: Vec::new(),
            above: Vec::new(),
        };
        space.look_up();
        space.measure();
        space.link(room);
        space
    }

    fn look_up(&mut self) {
        let mut above = vec![(-1, false); self.nodes.len()];
        let mut leaf_above = vec![(-1, false); self.leaves.len()];
        for (i, n) in self.nodes.iter().enumerate() {
            for (k, kid) in n.kids.iter().enumerate() {
                let me = (i as i32, k == 0);
                match *kid {
                    kid if kid >= 0 => above[kid as usize] = me,
                    kid => leaf_above[!kid as usize] = me,
                }
            }
        }
        (self.above, self.leaf_above) = (above, leaf_above);
    }

    /// The six sides of the whole space, outward.
    fn walls(&self) -> Vec<Plane> {
        (0..3)
            .flat_map(|k| {
                let mut n = DVec3::ZERO;
                n[k] = 1.0;
                let (d, e) = (self.hi[k], -self.lo[k]);
                [Plane { n, d }, Plane { n: -n, d: e }]
            })
            .collect()
    }

    /// The corners of a cell, and which ways its sides look.
    fn shape(&self, leaf: u32) -> (Vec<DVec3>, Vec<DVec3>) {
        let (c, size) = ((self.lo + self.hi) * 0.5, (self.hi - self.lo).length());
        let walls = self.walls();
        let mut sides: Vec<(DVec3, Vec<DVec3>)> = Vec::with_capacity(12);
        for w in &walls {
            let mut poly = sheet(w, c, size);
            for o in walls.iter().filter(|o| o.n != w.n) {
                if let Some((_, b)) = cut(&poly, o, 1e-6) {
                    poly = b;
                }
            }
            sides.push((w.n, poly));
        }
        let mut at = self.leaf_above[leaf as usize];
        while at.0 >= 0 {
            let p = self.nodes[at.0 as usize].plane;
            let p = match at.1 {
                true => Plane { n: -p.n, d: -p.d },
                false => p,
            };
            at = self.above[at.0 as usize];
            if sides
                .iter()
                .flat_map(|s| s.1.iter())
                .all(|v| p.off(*v) <= 1e-6)
            {
                continue;
            }
            let mut rim: Vec<DVec3> = Vec::new();
            sides.retain_mut(|(_, poly)| {
                let Some((_, back)) = cut(poly, &p, 1e-6) else {
                    return false;
                };
                for v in back.iter().filter(|v| p.off(**v).abs() <= 1e-6) {
                    if !rim.iter().any(|r| r.distance_squared(*v) < 1e-10) {
                        rim.push(*v);
                    }
                }
                *poly = back;
                poly.len() >= 3
            });
            let (c, (u, v)) = (middle(&rim), across(p.n));
            let turn = |p: &DVec3| (*p - c).dot(v).atan2((*p - c).dot(u));
            rim.sort_by(|a, b| turn(a).total_cmp(&turn(b)));
            if rim.len() >= 3 {
                sides.push((p.n, rim));
            }
        }
        let mut corners: Vec<DVec3> = Vec::with_capacity(12);
        for v in sides.iter().flat_map(|s| s.1.iter()) {
            if !corners.iter().any(|c| c.distance_squared(*v) < 1e-8) {
                corners.push(*v);
            }
        }
        (corners, sides.into_iter().map(|s| s.0).collect())
    }

    fn measure(&mut self) {
        let all = fio_par::map_range(self.leaves.len(), 128, |i| {
            if self.leaves[i].solid {
                return (Vec::new(), (0.0, DVec3::ZERO));
            }
            let (corners, sides) = self.shape(i as u32);
            let mut thin = (f64::MAX, DVec3::ZERO);
            for n in sides {
                let (mut a, mut b) = (f64::MAX, f64::MIN);
                for c in &corners {
                    let d = n.dot(*c);
                    (a, b) = (a.min(d), b.max(d));
                }
                if b - a < thin.0 {
                    thin = (b - a, n);
                }
            }
            (corners, thin)
        });
        self.corner = vec![0];
        for (corners, thin) in all {
            self.corners.extend(corners);
            self.corner.push(self.corners.len() as u32);
            self.thin.push(thin);
        }
    }

    /// The corners of a cell (of one of air).
    pub fn corners(&self, leaf: u32) -> &[DVec3] {
        let i = leaf as usize;
        &self.corners[self.corner[i] as usize..self.corner[i + 1] as usize]
    }

    /// The openings between the cells: the cross-section of each cut's part,
    /// parted by the cells in front of it and by those behind it.
    fn link(&mut self, (lo, hi): Bounds) {
        let (c, size) = ((lo + hi) * 0.5, (hi - lo).length());
        let walls = self.walls();
        let above = &self.above;
        let found = fio_par::map_range(self.nodes.len(), 256, |i| {
            let node = &self.nodes[i];
            let mut poly = sheet(&node.plane, c, size);
            for w in &walls {
                match cut(&poly, w, 1e-6) {
                    Some((_, b)) => poly = b,
                    None => return Vec::new(),
                }
            }
            let mut at = above[i];
            while at.0 >= 0 && poly.len() >= 3 {
                let up = &self.nodes[at.0 as usize];
                match cut(&poly, &up.plane, 1e-6) {
                    Some((f, b)) => poly = if at.1 { f } else { b },
                    // The same plane twice: nothing is between the two.
                    None => return Vec::new(),
                }
                at = above[at.0 as usize];
            }
            if width(&poly) < HAIR {
                return Vec::new();
            }
            let mut out = Vec::new();
            let mut fronts = Vec::new();
            self.sink(node.kids[0], poly, node.plane.n, &mut |leaf, p| {
                fronts.push((leaf, p.to_vec()))
            });
            for (a, p) in fronts {
                if self.leaves[a as usize].solid {
                    continue;
                }
                self.sink(node.kids[1], p, -node.plane.n, &mut |b, p| {
                    if self.leaves[b as usize].solid {
                        return;
                    }
                    if width(p) >= HAIR {
                        out.push((a, b, -node.plane.n, p.to_vec()));
                    }
                });
            }
            out
        });
        let mut first = vec![0u32; self.leaves.len() + 1];
        for (a, b, ..) in found.iter().flatten() {
            first[*a as usize + 1] += 1;
            first[*b as usize + 1] += 1;
        }
        for i in 1..first.len() {
            first[i] += first[i - 1];
        }
        let mut next = first.clone();
        let many = first[first.len() - 1] as usize;
        let mut links = vec![
            Link {
                to: 0,
                width: 0.0,
                at: DVec3::ZERO
            };
            many
        ];
        let mut ways = vec![
            Way {
                dir: DVec3::ZERO,
                first: 0,
                many: 0
            };
            many
        ];
        for (a, b, dir, poly) in found.into_iter().flatten() {
            let (width, at) = (width(&poly), middle(&poly));
            let (from, many) = (self.points.len() as u32, poly.len() as u32);
            self.points.extend(poly);
            for (a, to, dir) in [(a, b, dir), (b, a, -dir)] {
                let k = next[a as usize] as usize;
                next[a as usize] += 1;
                links[k] = Link { to, width, at };
                ways[k] = Way {
                    dir,
                    first: from,
                    many,
                };
            }
        }
        // In from the edge of everything.
        let (c, size) = ((lo + hi) * 0.5, (hi - lo).max_element());
        for k in 0..3 {
            for (v, way) in [(lo[k], 1.0), (hi[k], -1.0)] {
                let mut n = DVec3::ZERO;
                n[k] = 1.0;
                let mut in_from = Vec::new();
                let poly = sheet(&Plane { n, d: v }, c, size);
                self.touch(poly, n * way, &mut |leaf, p| {
                    in_from.push((leaf, p.to_vec()))
                });
                for (to, poly) in in_from {
                    let (width, at) = (width(&poly), middle(&poly));
                    if width < HAIR || self.leaves[to as usize].solid {
                        continue;
                    }
                    let (first, many) = (self.points.len() as u32, poly.len() as u32);
                    self.points.extend(poly);
                    links.push(Link { to, width, at });
                    ways.push(Way {
                        dir: n * way,
                        first,
                        many,
                    });
                }
            }
        }
        (self.first, self.links, self.ways) = (first, links, ways);
    }

    /// The links in from the edge of everything.
    fn edge(&self) -> std::ops::Range<u32> {
        self.first[self.leaves.len()]..self.links.len() as u32
    }

    fn opening(&self, k: u32) -> &[DVec3] {
        let w = &self.ways[k as usize];
        &self.points[w.first as usize..(w.first + w.many) as usize]
    }

    /// The links out of the cell that `by` leads into, and how wide the way
    /// from there to each is. Only those that are wider than the cell is
    /// thick if not `all`: straight across it, that is.
    fn exits(&self, by: u32, all: bool, f: &mut dyn FnMut(u32, f64)) {
        let cell = self.links[by as usize].to as usize;
        let (thick, n) = self.thin[cell];
        let into = self.ways[by as usize].dir.dot(n);
        let wide = self.links[by as usize].width > thick && into.abs() > 0.7;
        if !all && !wide {
            return;
        }
        for k in self.first[cell]..self.first[cell + 1] {
            let w = self.links[k as usize].width;
            if w <= thick {
                if all {
                    f(k, w);
                }
                continue;
            }
            let on = self.ways[k as usize].dir.dot(n);
            let across = match wide && on * into > 0.49 {
                true => common(self.opening(by), self.opening(k), n).min(w),
                false => 0.0,
            };
            if across > thick || all {
                f(k, across.max(thick));
            }
        }
    }

    /// How thick a cell is where it is thinnest.
    pub fn thick(&self, leaf: u32) -> f64 {
        self.thin[leaf as usize].0
    }

    pub fn links(&self, leaf: u32) -> &[Link] {
        let i = leaf as usize;
        &self.links[self.first[i] as usize..self.first[i + 1] as usize]
    }

    /// The cell a point is in.
    pub fn at(&self, p: DVec3) -> u32 {
        let mut k = self.root;
        while k >= 0 {
            let n = &self.nodes[k as usize];
            k = n.kids[usize::from(n.plane.off(p) < 0.0)];
        }
        !k as u32
    }

    /// The cells a polygon looks out on, that faces `out`, with the piece of
    /// it before each.
    pub fn touch(&self, poly: Vec<DVec3>, out: DVec3, f: &mut dyn FnMut(u32, &[DVec3])) {
        self.sink(self.root, poly, out, f);
    }

    fn sink(&self, at: i32, poly: Vec<DVec3>, out: DVec3, f: &mut dyn FnMut(u32, &[DVec3])) {
        if poly.len() < 3 {
            return;
        }
        if at < 0 {
            return f(!at as u32, &poly);
        }
        let node = &self.nodes[at as usize];
        match cut(&poly, &node.plane, EPS) {
            // It lies in the plane: what it looks at is on the side it faces.
            None => {
                let k = usize::from(node.plane.n.dot(out) < 0.0);
                self.sink(node.kids[k], poly, out, f);
            }
            Some((front, back)) => {
                self.sink(node.kids[0], front, out, f);
                self.sink(node.kids[1], back, out, f);
            }
        }
    }

    /// How wide the way is that the void has to each cell: 0 for none.
    pub fn void(&self, open: &dyn Fn(u32) -> bool) -> Vec<f64> {
        let mut heap = std::collections::BinaryHeap::new();
        let mut wide = vec![0.0; self.leaves.len()];
        let mut used = vec![false; self.links.len()];
        heap.extend(
            self.edge()
                .map(|k| Step(self.links[k as usize].width, k, true)),
        );
        while let Some(Step(w, k, _)) = heap.pop() {
            let cell = self.links[k as usize].to as usize;
            if std::mem::replace(&mut used[k as usize], true) || !open(cell as u32) {
                continue;
            }
            let first = wide[cell] == 0.0;
            if first {
                wide[cell] = w;
            }
            self.exits(k, first, &mut |k, over| {
                if !used[k as usize] {
                    heap.push(Step(w.min(over), k, true));
                }
            });
        }
        wide
    }

    /// The space parted where it is narrowest: every cell is the inside's
    /// (`from`) or the void's, whoever has the wider way to it. `found` is
    /// told of them as they are, and whether they are the void's.
    ///
    /// What the inside has only a way narrower than `narrow` to is a
    /// [`Whose::Crack`]. The void begins with the cells that are `outside` for
    /// certain. Anywhere else a way counts for it as a quarter of what it is:
    /// where it has only holes to, there is a room.
    /// A flat cell that opens wide to both ([`Space::exits`]) is both.
    pub fn part(
        &self,
        from: &[u32],
        narrow: f64,
        outside: &[bool],
        open: &dyn Fn(u32) -> bool,
        found: &mut dyn FnMut(&[u32], bool),
    ) -> Vec<Whose> {
        let mut heap = std::collections::BinaryHeap::new();
        let fair = |w: f64, void: bool| if void { w * 0.25 } else { w };
        let mut whose = vec![Whose::Nobodys; self.leaves.len()];
        let mut used = vec![false; self.links.len()];
        // Whether the way out by a link has been narrow.
        let mut tight = vec![false; self.links.len()];
        let mut new: [Vec<u32>; 2] = Default::default();
        for &l in from {
            if whose[l as usize] != Whose::Nobodys || !open(l) {
                continue;
            }
            whose[l as usize] = Whose::Inside;
            new[0].push(l);
            for k in self.first[l as usize]..self.first[l as usize + 1] {
                heap.push(Step(self.links[k as usize].width, k, false));
            }
        }
        found(&new[0], false);
        let mut ours = vec![false; self.leaves.len()];
        from.iter().for_each(|l| ours[*l as usize] = true);
        new[0].clear();
        for l in (0..self.leaves.len()).filter(|l| outside[*l]) {
            if whose[l] == Whose::Nobodys && open(l as u32) {
                whose[l] = Whose::Void;
                new[1].push(l as u32);
                for k in self.first[l]..self.first[l + 1] {
                    heap.push(Step(fair(self.links[k as usize].width, true), k, true));
                }
            }
        }
        for new in new[1].chunks(128) {
            found(new, true);
        }
        new[1].clear();
        while let Some(Step(w, k, void)) = heap.pop() {
            let cell = self.links[k as usize].to;
            if std::mem::replace(&mut used[k as usize], true) || !open(cell) {
                continue;
            }
            let squeezed = tight[k as usize] || w < narrow;
            let now = &mut whose[cell as usize];
            let first = *now == Whose::Nobodys;
            match (*now, void) {
                (Whose::Nobodys, _) => {
                    *now = match (void, squeezed) {
                        (true, _) => Whose::Void,
                        (_, true) => Whose::Crack,
                        _ => Whose::Inside,
                    };
                    let void = *now != Whose::Inside;
                    let new = &mut new[usize::from(void)];
                    new.push(cell);
                    if new.len() == 128 {
                        found(new, void);
                        new.clear();
                    }
                }
                (Whose::Inside | Whose::Crack, true) => {
                    // The slit over a wall that goes on outside.
                    let thick = self.thin[cell as usize].0;
                    if thick >= SLIT || self.links[k as usize].width <= thick || ours[cell as usize]
                    {
                        continue;
                    }
                    *now = Whose::Both;
                }
                (Whose::Void, false) => {
                    let thick = self.thin[cell as usize].0;
                    if thick >= SLIT || w <= thick {
                        continue;
                    }
                    *now = Whose::Both;
                }
                _ => {}
            }
            self.exits(k, first, &mut |k, over| {
                let over = fair(over, void);
                if !used[k as usize] {
                    // (The widest way there is the one that counts.)
                    tight[k as usize] = squeezed;
                    heap.push(Step(over, k, void));
                }
            });
        }
        for (new, void) in new.iter().zip([false, true]).filter(|n| !n.0.is_empty()) {
            found(new, void);
        }
        whose
    }

    /// The corners of the openings from the cells `from` holds to others that
    /// air is in.
    pub fn openings(&self, from: &dyn Fn(usize) -> bool) -> Vec<Vec<DVec3>> {
        let mut out = Vec::new();
        for l in (0..self.leaves.len()).filter(|l| from(*l)) {
            for k in self.first[l]..self.first[l + 1] {
                let to = self.links[k as usize].to as usize;
                if !from(to) && !self.leaves[to].solid {
                    out.push(self.opening(k).to_vec());
                }
            }
        }
        out
    }

    /// Gives the void what opens much more to it than to the inside: a niche
    /// in the outer walls that the inside got to first, by a gap. Nothing of
    /// `from` is given.
    pub fn trim(&self, whose: &mut [Whose], from: &[u32]) {
        let mut ours = vec![false; whose.len()];
        from.iter().for_each(|l| ours[*l as usize] = true);
        for _ in 0..12 {
            let go = fio_par::map_range(whose.len(), 256, |l| {
                if ours[l] || !matches!(whose[l], Whose::Inside | Whose::Crack) {
                    return false;
                }
                let (mut void, mut inside) = (0.0, 0.0);
                for k in self.first[l]..self.first[l + 1] {
                    match whose[self.links[k as usize].to as usize] {
                        Whose::Void => void += area(self.opening(k)),
                        Whose::Inside | Whose::Crack => inside += area(self.opening(k)),
                        _ => {}
                    }
                }
                void > 2.0 * inside
            });
            if !go.contains(&true) {
                break;
            }
            for (w, _) in whose.iter_mut().zip(go).filter(|g| g.1) {
                *w = Whose::Void;
            }
        }
    }

    /// The cells reached from `from` without leaving those `open` lets.
    pub fn room(&self, from: u32, open: &dyn Fn(u32) -> bool) -> Vec<u32> {
        let mut seen = std::collections::HashSet::from([from]);
        let mut out = vec![from];
        let mut i = 0;
        while i < out.len() {
            for k in self.links(out[i]) {
                if open(k.to) && seen.insert(k.to) {
                    out.push(k.to);
                }
            }
            i += 1;
        }
        out
    }
}

/// Whose a cell is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    Nobodys,
    Inside,
    Void,
    Both,
    /// Behind a hairline: nobody gets there, but it might be looked into.
    Crack,
}

impl Whose {
    /// It can be looked at from inside.
    pub fn inside(self) -> bool {
        matches!(self, Whose::Inside | Whose::Both | Whose::Crack)
    }

    pub fn void(self) -> bool {
        matches!(self, Whose::Void | Whose::Both)
    }
}
