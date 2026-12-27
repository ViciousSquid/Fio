//! Collision clip brushes, Autocaulk's optional step: groups of small brushes
//! that stand close together get one plain clip brush over all of them, and
//! what lies wholly in it no longer has a collision of its own.
//!
//! A clip brush only ever takes room away, and only what is inside one stops
//! being solid: nothing can open. What has to be shown is that no way shuts:
//! - a clip brush takes no more than [`DEPTH`] units from where a player's
//!   body fits, on any side, and no more than [`SMALL_DEPTH`] from where a
//!   small flyer does, and only where twice as much is to spare: a gap a body
//!   just fits through stays as it is;
//! - it keeps away from things ([`ClipJob::keep`]), doors, movers, water and
//!   triggers;
//! - at the end every place a player walks, climbs, jumps or falls to from
//!   the starts is walked to again with the clip brushes there. A clip brush
//!   near one that is lost, or near a new one (its top is a step to
//!   somewhere), is taken away again, until nothing has changed.
//!
//! Shots go through a clip brush, so only small brushes may lose their
//! collision ([`small`]): walls and blocks keep it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use fio_geometry::brush::{self, Solve};
use fio_geometry::{faces, kinds, py, tool_textures};
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_physics::classify;
use fio_world::Kind;

use super::cells::Plane;
use super::sight::{Look, Shape, Sight};
use crate::editor::Editor;

/// Half a player's body, and how much of its room a clip brush may take.
const BODY: DVec3 = DVec3::new(25.0, 50.0, 25.0);
const DEPTH: f64 = 4.0;
/// Half a small flyer's.
const SMALL: DVec3 = DVec3::new(16.0, 16.0, 16.0);
const SMALL_DEPTH: f64 = 12.0;
/// Brushes no further apart than this may be of one group.
const NEAR: f64 = 28.0;
/// How finely places are tried.
const STEP: f64 = 8.0;
const STRIDE: f64 = 16.0;
/// What a player walks up, and what a jump gets over.
const WALK: f64 = 18.0;
const JUMP: f64 = 56.0;
/// The most places walked to.
const PLACES: usize = 400_000;

/// A brush that stops a player.
struct Solid {
    row: usize,
    shape: Shape,
    verts: Vec<DVec3>,
    /// It is detail: a clip brush may stand for it.
    detail: bool,
    /// How it lies: none if along the axes.
    lies: Option<[DVec3; 3]>,
}

/// The map as the clip step needs it, to be worked out on another thread.
pub struct ClipJob {
    solids: Vec<Solid>,
    /// Where no clip brush may be.
    keep: Vec<(DVec3, DVec3)>,
    starts: Vec<DVec3>,
    revision: u64,
}

/// A clip brush: a box, that lies as the brushes in it do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipBox {
    pub at: DVec3,
    pub half: DVec3,
    pub lies: Option<[DVec3; 3]>,
}

const STRAIGHT: [DVec3; 3] = [DVec3::X, DVec3::Y, DVec3::Z];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClipReport {
    /// Brushes a player runs into, before and after (clip brushes too).
    pub solid: (usize, usize),
    /// Clip brushes made, and brushes that lost their own collision.
    pub made: usize,
    pub covered: usize,
    /// Places walked to, before; and how many are lost or new after.
    pub ways: usize,
    pub changed: usize,
    /// Clip brushes that were found, but shut or opened a way.
    pub dropped: usize,
}

impl ClipReport {
    pub fn text(&self) -> String {
        if self.made == 0 {
            return "Clipping: nothing to simplify.".into();
        }
        let n = super::number;
        format!(
            "Clipping: {} clip brushes stand for {} small ones; {} solid brushes, {} before. Ways checked: {}, changed: {}.",
            n(self.made),
            n(self.covered),
            n(self.solid.1),
            n(self.solid.0),
            n(self.ways),
            n(self.changed)
        )
    }
}

impl ClipPlan {
    pub fn fits(&self, ed: &Editor) -> bool {
        self.revision == ed.revision
    }
}

/// What [`ClipJob::work`] found, and [`Editor::apply_clipping`] does.
pub struct ClipPlan {
    pub boxes: Vec<ClipBox>,
    rows: Vec<usize>,
    pub report: ClipReport,
    revision: u64,
}

impl ClipBox {
    fn sides(&self) -> [Plane; 6] {
        let on = self.lies.unwrap_or(STRAIGHT);
        [0, 1, 2, 3, 4, 5].map(|i| {
            let n = if i % 2 == 0 { on[i / 2] } else { -on[i / 2] };
            Plane {
                n,
                d: n.dot(self.at) + self.half[i / 2],
            }
        })
    }

    /// How far it reaches from its middle along the axes.
    fn reach(&self) -> DVec3 {
        let on = self.lies.unwrap_or(STRAIGHT);
        (0..3).fold(DVec3::ZERO, |a, k| a + on[k].abs() * self.half[k])
    }

    fn shape(&self) -> Shape {
        let r = self.reach();
        Shape {
            sides: self.sides().into_iter().map(|p| (p, Look::Drawn)).collect(),
            lo: self.at - r,
            hi: self.at + r,
            stops: true,
        }
    }

    pub fn corners(&self) -> [DVec3; 8] {
        let on = self.lies.unwrap_or(STRAIGHT);
        [0, 1, 2, 3, 4, 5, 6, 7].map(|i| {
            let way = |k: usize| if i >> k & 1 == 1 { self.half[k] } else { -self.half[k] };
            (0..3).fold(self.at, |a, k| a + on[k] * way(k))
        })
    }

    fn volume(&self) -> f64 {
        self.half.x * self.half.y * self.half.z * 8.0
    }

    fn holds(&self, p: &DVec3) -> bool {
        self.sides().iter().all(|s| s.off(*p) <= 0.05)
    }

    /// The smallest over these points that lies so, with its sides on whole
    /// units if it lies straight.
    fn over(points: &[DVec3], lies: Option<[DVec3; 3]>, snap: f64) -> ClipBox {
        let on = lies.unwrap_or(STRAIGHT);
        let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
        for p in points {
            let q = DVec3::from_array(on.map(|n| n.dot(*p)));
            (lo, hi) = (lo.min(q), hi.max(q));
        }
        if lies.is_none() {
            for k in 0..3 {
                lo[k] = (lo[k] / snap + 1e-6).floor() * snap;
                hi[k] = (hi[k] / snap - 1e-6).ceil() * snap;
            }
        }
        let m = (lo + hi) * 0.5;
        ClipBox {
            at: on[0] * m.x + on[1] * m.y + on[2] * m.z,
            half: (hi - lo) * 0.5,
            lies,
        }
    }

    /// It as a brush of the map.
    fn record(&self, name: String) -> Map {
        let list = |v: DVec3| Value::Array(v.to_array().map(Value::from).to_vec());
        let clip = || Value::from(tool_textures::CLIP);
        let mut rec = Map::new();
        rec.insert("name", Value::from(name));
        rec.insert("pos", list(self.at));
        if self.lies.is_none() {
            rec.insert("size", list(self.half * 2.0));
            let all = faces::FACE_TAGS.iter().map(|t| (*t, clip()));
            rec.insert("textures", Value::Object(all.collect()));
            return rec;
        }
        rec.insert("size", list(self.reach() * 2.0));
        let plane = |p: &Plane| {
            let of = [("n", list(p.n)), ("d", Value::from(p.off(self.at).abs())), ("texture", clip())];
            Value::Object(of.into_iter().collect())
        };
        let planes = Value::Array(self.sides().iter().map(plane).collect());
        rec.insert("geometry", Value::Object([("planes", planes)].into_iter().collect()));
        rec
    }
}

/// Whether a brush is small enough to be no more than looks: a shot may go
/// through where it is. A lump of no more than a block of 64 units, or
/// something long and thin (a rail, a strut), at whatever slant it lies.
fn small(shape: &fio_geometry::convex::ConvexGeometry) -> bool {
    let v = &shape.mesh.verts;
    let mid = v.iter().fold(DVec3::ZERO, |a, p| a + *p) / v.len().max(1) as f64;
    let volume: f64 = (shape.faces())
        .flat_map(|f| f.indices.windows(2).map(move |w| [f.indices[0], w[0], w[1]]).collect::<Vec<_>>())
        .map(|t| {
            let [a, b, c] = t.map(|i| v[i as usize] - mid);
            (a.dot(b.cross(c)) / 6.0).abs()
        })
        .sum();
    let long = v.iter().flat_map(|a| v.iter().map(move |b| a.distance(*b))).fold(0.0, f64::max);
    (long <= 224.0 && volume <= 64.0 * 64.0 * 64.0) || volume <= long * 24.0 * 24.0
}

/// How a brush lies: along its biggest side, and the biggest across that. None
/// if along the axes, or if it has none that stand square.
fn lies(shape: &fio_geometry::convex::ConvexGeometry) -> Option<[DVec3; 3]> {
    let v = &shape.mesh.verts;
    let area = |f: &[u32]| {
        let cross = |w: &[u32]| (v[w[0] as usize] - v[f[0] as usize]).cross(v[w[1] as usize] - v[f[0] as usize]);
        f.windows(2).fold(DVec3::ZERO, |a, w| a + cross(w)).length()
    };
    let mut sides: Vec<(f64, DVec3)> = (shape.faces())
        .filter(|f| f.indices.len() >= 3)
        .map(|f| (area(&f.indices), f.normal.normalize_or_zero()))
        .collect();
    sides.sort_by(|a, b| b.0.total_cmp(&a.0));
    let first = sides.first()?.1;
    let second = sides.iter().map(|s| s.1).find(|n| n.dot(first).abs() < 1e-3)?;
    let third = first.cross(second).normalize_or_zero();
    let second = third.cross(first);
    let along = |n: &DVec3| n.abs().max_element() > 1.0 - 1e-6;
    ([first, second, third].iter().any(|n| !along(n))).then_some([first, second, third])
}

/// Where a player gets to from the starts: the feet, by place.
type Ways = HashMap<[i64; 3], DVec3>;

fn walk(solid: &Sight, starts: &[DVec3], base: DVec3) -> Ways {
    let wide = DVec3::new(BODY.x - 0.05, 0.0, BODY.z - 0.05);
    let fits = |feet: DVec3| solid.free(feet - wide + DVec3::Y * 0.05, feet + wide + DVec3::Y * (BODY.y * 2.0 - 0.05));
    // Down till the body stands on something, to a quarter of a unit.
    let land = |mut p: DVec3| -> Option<DVec3> {
        let mut by = 64.0;
        while by >= 0.25 {
            let to = p - DVec3::Y * by;
            // (All the way there at once: nothing thin is passed.)
            if solid.free(to - wide + DVec3::Y * 0.05, p + wide + DVec3::Y) {
                p = to;
                if p.y < base.y - 256.0 {
                    return None;
                }
            } else {
                by *= 0.5;
            }
        }
        Some(p)
    };
    let key = |p: DVec3| {
        let q = p - base;
        [q.x / STRIDE, q.y / 8.0, q.z / STRIDE].map(|v| v.round() as i64)
    };
    let mut been = Ways::new();
    let mut todo = Vec::new();
    for s in starts {
        let k = key(*s);
        for (x, z) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
            let p = DVec3::new(base.x + (k[0] + x) as f64 * STRIDE, s.y - 8.0, base.z + (k[2] + z) as f64 * STRIDE);
            let up = [0.0, 24.0, -24.0].into_iter().map(|up| p + DVec3::Y * up);
            todo.extend(up.filter(|p| fits(*p)).filter_map(land).take(1));
        }
    }
    while !todo.is_empty() && been.len() < PLACES {
        todo.retain(|p| !been.contains_key(&key(*p)));
        for p in &todo {
            been.entry(key(*p)).or_insert(*p);
        }
        let next = fio_par::map(&todo, 32, |p| {
            let mut out = Vec::new();
            for (x, z) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let to = *p + DVec3::new(x * STRIDE, 0.0, z * STRIDE);
                for up in [0.0, 9.0, WALK, 37.0, JUMP] {
                    let up = DVec3::Y * up;
                    if fits(*p + up) && fits(to + up) {
                        out.extend(land(to + up));
                        break;
                    }
                }
            }
            out
        });
        let mut seen = HashSet::new();
        todo = next.into_iter().flatten().filter(|p| seen.insert(key(*p))).collect();
    }
    been
}

/// Places of `a` that `b` has nothing of: not there, nor a stride beside it.
fn lost(a: &Ways, b: &Ways) -> Vec<DVec3> {
    let around = |k: &[i64; 3]| {
        let k = *k;
        (-1..=1).flat_map(move |x| (-1..=1).flat_map(move |z| (-1..=1).map(move |y| [k[0] + x, k[1] + y, k[2] + z])))
    };
    let mut out: Vec<_> = (a.iter())
        .filter(|(k, _)| !around(k).any(|k| b.contains_key(&k)))
        .map(|(k, p)| (*k, *p))
        .collect();
    out.sort_by_key(|o| o.0);
    out.into_iter().map(|o| o.1).collect()
}

struct Group {
    of: Vec<usize>,
    clip: ClipBox,
}

impl ClipJob {
    pub fn fits(&self, ed: &Editor) -> bool {
        self.revision == ed.revision
    }

    /// Find the clip brushes; changes nothing. `tell` hears of each as it is
    /// found, and in the end once more which are left.
    pub fn work(self, tell: &(dyn Fn(&[ClipBox]) + Sync)) -> ClipPlan {
        let solid = Sight::new(self.solids.iter().map(|s| s.shape.clone()).collect());
        let base = self.solids.iter().fold(DVec3::ZERO, |a, s| a.min(s.shape.lo));
        let before = walk(&solid, &self.starts, base);
        let mut report = ClipReport {
            solid: (self.solids.len(), self.solids.len()),
            ways: before.len(),
            ..Default::default()
        };
        let mut groups = match before.is_empty() {
            true => Vec::new(),
            false => self.groups(&solid, &before, tell),
        };
        // The whole way once more, with them.
        while !groups.is_empty() {
            let all = self.solids.iter().map(|s| s.shape.clone());
            let after = Sight::new(all.chain(groups.iter().map(|g| g.clip.shape())).collect());
            let after = walk(&after, &self.starts, base);
            let mut wrong = lost(&before, &after);
            wrong.extend(lost(&after, &before));
            if wrong.is_empty() {
                break;
            }
            let n = groups.len();
            let far = BODY + DVec3::new(STRIDE * 2.0, JUMP, STRIDE * 2.0);
            let by = |g: &Group, p: &DVec3| {
                let d = (*p + DVec3::Y * BODY.y - g.clip.at).abs() - g.clip.reach() - far;
                d.max_element() < 0.0
            };
            groups.retain(|g| !wrong.iter().any(|p| by(g, p)));
            // (None of them is near: which one it was cannot be told.)
            if groups.len() == n {
                groups.clear();
            }
            report.dropped += n - groups.len();
        }
        let all = groups.iter().flat_map(|g| g.of.iter().map(|i| self.solids[*i].row));
        let mut rows: Vec<usize> = all.collect();
        rows.sort_unstable();
        rows.dedup();
        (report.made, report.covered) = (groups.len(), rows.len());
        report.solid.1 = report.solid.0 - rows.len() + groups.len();
        let boxes: Vec<ClipBox> = groups.iter().map(|g| g.clip).collect();
        tell(&boxes);
        ClipPlan {
            boxes,
            rows,
            report,
            revision: self.revision,
        }
    }

    /// The groups, each with its clip brush: two that are near each other are
    /// one as long as one clip brush over both is right.
    fn groups(&self, solid: &Sight, ways: &Ways, tell: &(dyn Fn(&[ClipBox]) + Sync)) -> Vec<Group> {
        // Nobody stands on them.
        let tops: Vec<usize> = (0..self.solids.len()).filter(|i| self.solids[*i].detail).collect();
        let feet: Vec<DVec3> = ways.values().copied().collect();
        let on = fio_par::map(&tops, 16, |i| {
            let (lo, hi) = (self.solids[*i].shape.lo, self.solids[*i].shape.hi);
            feet.iter().any(|p| {
                let beside = |k: usize| p[k] + BODY[k] > lo[k] && p[k] - BODY[k] < hi[k];
                (p.y - hi.y).abs() < 1.5 && beside(0) && beside(2)
            })
        });
        let free: Vec<usize> = tops.into_iter().zip(on).filter(|t| !t.1).map(|t| t.0).collect();
        let mut groups: Vec<Group> = (fio_par::map(&free, 8, |i| self.cover(&[*i], solid)))
            .into_iter()
            .zip(&free)
            .filter_map(|(clip, i)| Some(Group { clip: clip?, of: vec![*i] }))
            .collect();
        let pair = |a: &Group, b: &Group| (a.of[0].min(b.of[0]), a.of[0].max(b.of[0]), a.of.len() + b.of.len());
        let mut no = HashSet::new();
        loop {
            // For each the partner that leaves the least air in the clip brush.
            let apart = |a: &ClipBox, b: &ClipBox| ((a.at - b.at).abs() - a.reach() - b.reach()).max_element();
            let best = fio_par::map_range(groups.len(), 4, |i| {
                let a = &groups[i];
                let mut near: Vec<(f64, usize)> = (0..groups.len())
                    .filter(|&j| j != i && apart(&a.clip, &groups[j].clip) <= NEAR)
                    .filter(|&j| !no.contains(&pair(a, &groups[j])))
                    .map(|j| {
                        let (a, b) = (a.clip, groups[j].clip);
                        let s = (a.at + a.reach()).max(b.at + b.reach()) - (a.at - a.reach()).min(b.at - b.reach());
                        (s.x * s.y * s.z - a.volume() - b.volume(), j)
                    })
                    .collect();
                near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let mut failed = Vec::new();
                for &(_, j) in near.iter().take(6) {
                    let of: Vec<usize> = a.of.iter().chain(&groups[j].of).copied().collect();
                    if let Some(clip) = self.cover(&of, solid) {
                        return (Some((j, of, clip)), failed);
                    }
                    failed.push(pair(a, &groups[j]));
                }
                (None, failed)
            });
            let mut taken = vec![false; groups.len()];
            let mut new = Vec::new();
            let mut tried = false;
            for (i, (found, failed)) in best.into_iter().enumerate() {
                tried |= !failed.is_empty();
                no.extend(failed);
                if let Some((j, mut of, clip)) = found {
                    if !taken[i] && !taken[j] {
                        (taken[i], taken[j]) = (true, true);
                        of.sort_unstable();
                        new.push(Group { of, clip });
                    }
                }
            }
            if new.is_empty() {
                // (The next ones it was near have not had their turn.)
                if tried {
                    continue;
                }
                break;
            }
            let mut left = taken.iter().map(|t| !t);
            groups.retain(|_| left.next().unwrap_or(true));
            groups.extend(new);
            groups.sort_by_key(|g| g.of[0]);
            tell(&groups.iter().filter(|g| g.of.len() > 1).map(|g| g.clip).collect::<Vec<_>>());
        }
        groups.retain(|g| g.of.len() > 1);
        // What else lies in one.
        for g in &mut groups {
            let within = |i: &&usize| self.solids[**i].verts.iter().all(|v| g.clip.holds(v));
            let more: Vec<usize> = free.iter().filter(within).copied().collect();
            g.of.extend(more);
            g.of.sort_unstable();
            g.of.dedup();
        }
        groups
    }

    /// The best clip brush over these, if there is one that is right.
    fn cover(&self, of: &[usize], solid: &Sight) -> Option<ClipBox> {
        let points: Vec<DVec3> = of.iter().flat_map(|i| self.solids[*i].verts.iter().copied()).collect();
        let mut lies: Vec<[DVec3; 3]> = Vec::new();
        for l in of.iter().filter_map(|i| self.solids[*i].lies) {
            let same = |o: &[DVec3; 3]| l.iter().all(|n| o.iter().any(|m| n.dot(*m).abs() > 0.99995));
            if lies.len() < 12 && !lies.iter().any(same) {
                lies.push(l);
            }
        }
        let mut tries: Vec<ClipBox> = lies.iter().map(|l| ClipBox::over(&points, Some(*l), 1.0)).collect();
        tries.extend([8.0, 4.0, 1.0].map(|snap| ClipBox::over(&points, None, snap)));
        tries.retain(|t| t.half.min_element() > 0.0);
        // (The plainest that is hardly bigger than the smallest.)
        let least = tries.iter().map(|t| t.volume()).fold(f64::MAX, f64::min);
        let big = |t: &ClipBox| t.volume() > least * 1.35 + 4096.0;
        tries.sort_by(|a, b| {
            let first = |t: &ClipBox| (big(t), t.lies.is_some());
            let small = |t: &ClipBox| if t.lies.is_some() { t.volume() } else { 0.0 };
            first(a).cmp(&first(b)).then(small(a).total_cmp(&small(b)))
        });
        tries.into_iter().find(|t| self.right(t, solid))
    }

    /// Whether a clip brush may be there. Places are tried on a grid, and
    /// where a body touches a brush: the only ones there are in a gap hardly
    /// wider than the body.
    fn right(&self, clip: &ClipBox, solid: &Sight) -> bool {
        let r = clip.reach();
        let (from, to) = (clip.at - r, clip.at + r);
        let kept = |(lo, hi): &(DVec3, DVec3)| (0..3).all(|k| lo[k] < to[k] && hi[k] > from[k]);
        if self.keep.iter().any(kept) {
            return false;
        }
        let sides = clip.sides();
        [(BODY, DEPTH), (SMALL, SMALL_DEPTH)].into_iter().all(|(half, most)| {
            let free = |p: DVec3| solid.free(p - half + DVec3::splat(0.02), p + half - DVec3::splat(0.02));
            // It takes the room of a body here, and that has nowhere to go.
            // (Twice as far as this one asks: there may be one opposite.)
            let shuts = |p: DVec3| {
                let deep = sides.map(|s| s.n.abs().dot(half) - s.off(p));
                if deep.iter().any(|d| *d <= 0.05) || !free(p) {
                    return false;
                }
                let out = |(s, d): (&Plane, &f64)| *d <= most && free(p + s.n * (d * 2.0 + 0.05));
                !sides.iter().zip(&deep).any(out)
            };
            let (a, b) = (from - half, to + half);
            let line = |k: usize, step: f64| -> Vec<f64> {
                let n = ((b[k] - a[k]) / step).ceil().max(1.0);
                (0..=n as usize).map(|i| a[k] + (b[k] - a[k]) * i as f64 / n).collect()
            };
            let any = |on: [Vec<f64>; 3]| {
                on[0].iter().any(|x| on[1].iter().any(|y| on[2].iter().any(|z| shuts(DVec3::new(*x, *y, *z)))))
            };
            if any([0, 1, 2].map(|k| line(k, STEP * 5.0))) || any([0, 1, 2].map(|k| line(k, STEP))) {
                return false;
            }
            let near = |s: &&Solid| (0..3).all(|k| s.shape.lo[k] < b[k] + half[k] && s.shape.hi[k] > a[k] - half[k]);
            let near: Vec<&Solid> = self.solids.iter().filter(near).collect();
            let on = [0, 1, 2].map(|k| {
                let touch = near.iter().flat_map(|s| [s.shape.lo[k] - half[k], s.shape.hi[k] + half[k]]);
                let mut on: Vec<f64> = touch.filter(|v| *v > a[k] && *v < b[k]).collect();
                on.extend(line(k, STEP * 2.0));
                on.sort_by(f64::total_cmp);
                on.dedup_by(|a, b| (*a - *b).abs() < 0.04);
                on
            });
            !any(on)
        })
    }
}

impl Editor {
    /// What there is for clip brushes to stand for.
    pub fn clip_job(&self) -> ClipJob {
        let b = &self.world.brushes;
        let wired = super::Wired::of(self);
        let mut solids = Vec::new();
        let mut keep = Vec::new();
        for (row, rec) in b.records.iter().enumerate() {
            let (p, s) = (py::pos_of(rec), py::size_of(rec));
            let about = |by: f64| (p - s * 0.5 - DVec3::splat(by), p + s * 0.5 + DVec3::splat(by));
            let plain = !kinds::has_behaviour(rec) && !kinds::is_section(rec) && !wired.leads_to(rec);
            if !plain || kinds::is_water_brush(rec) || kinds::is_gravity_volume(rec) {
                keep.push(about(1.0));
                // What moves goes as far as it is long.
                if classify::is_mover_or_door(rec) {
                    let (lo, hi) = about(0.0);
                    keep.push((lo - s, hi + s));
                }
                // (It stops a player, too, as long as it is there.)
            } else if classify::blocks_player(rec, 0) {
                let Some(shape) = brush::get_shape(rec, &Solve).filter(|s| s.is_valid()) else {
                    continue;
                };
                let (lo, hi) = shape.bounds();
                let sides: Vec<(Plane, Look)> = (shape.faces())
                    .filter(|f| f.indices.len() >= 3)
                    .map(|f| {
                        let n = f.normal.normalize_or_zero();
                        let d = n.dot(shape.mesh.verts[f.indices[0] as usize]);
                        (Plane { n, d }, Look::Drawn)
                    })
                    .collect();
                let lies = lies(&shape);
                solids.push(Solid {
                    row,
                    detail: small(&shape) && !faces::is_clip(rec) && classify::stops_shots(rec),
                    verts: shape.verts().to_vec(),
                    shape: Shape { sides, lo, hi, stops: true },
                    lies,
                });
            }
        }
        let t = &self.world.things;
        let mut starts = Vec::new();
        for row in 0..t.len() {
            let k = t.kinds[row];
            if matches!(
                k,
                Kind::Light | Kind::LightVolume | Kind::Decal | Kind::Effect | Kind::ReflectionProbe | Kind::Speaker
            ) {
                continue;
            }
            let p = t.pos[row];
            keep.push((p - DVec3::splat(20.0), p + DVec3::splat(20.0)));
            if matches!(k, Kind::PlayerStart | Kind::Portal | Kind::Monster) {
                starts.push(p);
            }
        }
        ClipJob {
            solids,
            keep,
            starts,
            revision: self.revision,
        }
    }

    /// Make the clip brushes of `plan`: one undo step.
    pub fn apply_clipping(&mut self, plan: &Arc<ClipPlan>) -> ClipReport {
        if plan.boxes.is_empty() || plan.revision != self.revision {
            return ClipReport {
                made: 0,
                ..plan.report.clone()
            };
        }
        self.begin("Collision Clip");
        let covered: Vec<_> = plan.rows.iter().map(|r| self.world.brushes.handle(*r)).collect();
        for h in covered {
            self.edit_brush(h, |rec| {
                rec.insert("no_collision", Value::Bool(true));
            });
        }
        for (i, b) in plan.boxes.iter().enumerate() {
            let mut rec = b.record(format!("Clip {}", i + 1));
            let id = self.new_id();
            rec.insert("id", Value::Str(id));
            let row = self.world.brushes.len();
            self.insert_brush(row, rec);
        }
        self.commit();
        plan.report.clone()
    }
}
