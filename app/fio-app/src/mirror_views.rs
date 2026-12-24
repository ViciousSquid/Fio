//! Mirrors (Rust-only): the faces that wear `tools/mirror.jpg`, and what the
//! 3D view shows in them, GPU-free.
//!
//! The faces of one plane are one [`Mirror`]: one reflection serves them all.
//! The world is drawn once more from the eye's place behind the glass, the
//! mirror's plane as the near plane (`Camera::clip`, as a portal view), by a
//! camera that is not itself turned inside out: its picture comes out left
//! for right, and the mirror is laid over its faces reading it back the other
//! way (`mirror_gfx.rs`). So no pipeline needs its winding turned round, and a
//! sprite is seen from the side the mirror sees.

use fio_geometry::{brush, faces};
use fio_json::Map;

use crate::scene::Scene;

type P3 = [f64; 3];

/// Reflections drawn a frame, those in other reflections among them. Each
/// draws the world once more, over the part of the view it shows in.
pub const MAX_MIRRORS: usize = 8;
/// The nearest reflections the frame chooses those from.
pub const MAX_CANDIDATES: usize = 16;
/// The clip plane stands this far off the glass, so the face itself and the
/// wall it is on are not in its own picture.
pub const CLIP_OFF: f64 = 0.05;

/// A brush's own Fade Distance for its mirrors: how far away they still
/// reflect. Absent, they follow the view's cull distance; it never reaches
/// past that ([`fade_of`]).
pub const FADE_KEY: &str = "mirror_fade_distance";
/// The least Fade Distance.
pub const MIN_FADE: f64 = 64.0;

/// Whether a face of brush `b` is a mirror.
pub fn has_mirror(b: &Map) -> bool {
    !brush::is_curve(b)
        && faces::face_textures(b)
            .iter()
            .any(|t| faces::is_mirror_texture(t))
}

/// Brush `b`'s own Fade Distance (`None`: the cull distance).
pub fn fade_of(b: &Map) -> Option<f64> {
    let v = b.get(FADE_KEY)?.as_f64()?;
    (v.is_finite() && v > 0.0).then(|| v.max(MIN_FADE))
}

/// The mirror faces of one plane.
#[derive(Clone, Debug, PartialEq)]
pub struct Mirror {
    /// The plane `(n, d)`: in front of the glass where `n . p + d > 0`.
    pub plane: [f64; 4],
    /// The faces' triangles: each corner, and its brush's Fade Distance (0:
    /// the cull distance).
    pub tris: Vec<[f32; 4]>,
    /// The farthest of those Fade Distances (infinite: a face follows the
    /// cull distance).
    pub fade: f64,
    pub lo: P3,
    pub hi: P3,
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Mirror {
    fn normal(&self) -> P3 {
        [self.plane[0], self.plane[1], self.plane[2]]
    }

    /// How far `p` stands in front of the glass (negative: behind it).
    pub fn height(&self, p: P3) -> f64 {
        dot(self.normal(), p) + self.plane[3]
    }

    /// `p` as the mirror shows it.
    pub fn reflect(&self, p: P3) -> P3 {
        let (n, h) = (self.normal(), self.height(p));
        std::array::from_fn(|k| p[k] - 2.0 * h * n[k])
    }

    /// The direction `v` reflected.
    pub fn reflect_dir(&self, v: P3) -> P3 {
        let (n, h) = (self.normal(), dot(self.normal(), v));
        std::array::from_fn(|k| v[k] - 2.0 * h * n[k])
    }

    /// The near plane of the mirror's view: [`CLIP_OFF`] off the glass.
    pub fn clip(&self) -> [f64; 4] {
        let [x, y, z, d] = self.plane;
        [x, y, z, d - CLIP_OFF]
    }

    /// How far `p` is from the mirror's box.
    pub fn distance(&self, p: P3) -> f64 {
        (0..3)
            .map(|k| (self.lo[k] - p[k]).max(p[k] - self.hi[k]).max(0.0).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    /// Where it is through the column-major view-projection `vp`, as
    /// `x0, y0, x1, y1` in -1..1 (y up); `None`: out of view.
    pub fn on_screen(&self, vp: &[f64; 16]) -> Option<[f64; 4]> {
        let mut r = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        let mut any = false;
        for t in self.tris.chunks_exact(3) {
            let p: [[f64; 3]; 3] = std::array::from_fn(|i| {
                [0, 1, 3].map(|row| {
                    let k = |k: usize| vp[4 * k + row] * f64::from(t[i][k]);
                    k(0) + k(1) + k(2) + vp[12 + row]
                })
            });
            // Cut away what is behind the eye.
            const W: f64 = 1e-3;
            for i in 0..3 {
                let (a, b) = (p[i], p[(i + 1) % 3]);
                let mut point = |q: [f64; 3]| {
                    let (x, y) = (q[0] / q[2], q[1] / q[2]);
                    r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
                    any = true;
                };
                if a[2] >= W {
                    point(a);
                }
                if (a[2] >= W) != (b[2] >= W) {
                    let s = (W - a[2]) / (b[2] - a[2]);
                    point(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * s));
                }
            }
        }
        let r = [r[0].max(-1.0), r[1].max(-1.0), r[2].min(1.0), r[3].min(1.0)];
        (any && r[0] < r[2] && r[1] < r[3]).then_some(r)
    }
}

/// One mirror triangle: its corners (position and unit normal), and its
/// brush's own Fade Distance.
pub type Tri = ([([f32; 3], [f32; 3]); 3], Option<f64>);

/// The mirrors of `tris`, one for each plane, in the order their first faces
/// come.
pub fn group(tris: impl Iterator<Item = Tri>) -> Vec<Mirror> {
    let mut out: Vec<Mirror> = Vec::new();
    let mut by_plane = std::collections::HashMap::new();
    for (t, fade) in tris {
        let n = t[0].1.map(f64::from);
        let length = dot(n, n).sqrt();
        if length < 0.5 {
            continue;
        }
        let n = n.map(|v| v / length);
        let d = -dot(n, t[0].0.map(f64::from));
        // One plane: normals to a thousandth, a sixteenth of a unit apart.
        let key = [n[0] * 1000.0, n[1] * 1000.0, n[2] * 1000.0, d * 16.0].map(|v| v.round() as i64);
        let i = *by_plane.entry(key).or_insert_with(|| {
            out.push(Mirror {
                plane: [n[0], n[1], n[2], d],
                tris: Vec::new(),
                fade: 0.0,
                lo: [f64::MAX; 3],
                hi: [f64::MIN; 3],
            });
            out.len() - 1
        });
        let m = &mut out[i];
        m.fade = m.fade.max(fade.unwrap_or(f64::INFINITY));
        let own = fade.unwrap_or(0.0) as f32;
        for (p, _) in t {
            for k in 0..3 {
                m.lo[k] = m.lo[k].min(f64::from(p[k]));
                m.hi[k] = m.hi[k].max(f64::from(p[k]));
            }
            m.tris.push([p[0], p[1], p[2], own]);
        }
    }
    out
}

/// One reflection the frame may show: a mirror in the view, or in another
/// reflection (two mirrors facing each other).
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// The mirror (of [`Mirrors::near`]).
    pub mirror: usize,
    /// The reflection it is seen in (`None`: the view itself); always an
    /// earlier node.
    pub parent: Option<usize>,
    /// Where it sees the world from. As far from what it shows as the light
    /// has come, so the cull distance and the fog hold down a hall of mirrors.
    pub eye: P3,
    /// Where it has faded to plain glass. In a reflection, that is short of
    /// the cull distance by as far as the two mirrors stand apart: what it
    /// would show lies beyond, cut away, and the sky would show instead.
    pub fade: f64,
}

/// The reflections `eye` may see within `far`, by how far the light comes to
/// it, the nearest [`MAX_CANDIDATES`] (their `mirror` an index of `mirrors`).
pub fn plan(mirrors: &[Mirror], eye: P3, far: f64) -> Vec<Node> {
    let mut found: Vec<Node> = Vec::new();
    let mut open: Vec<(f64, Node)> = Vec::new();
    let look = |open: &mut Vec<(f64, Node)>, eye: P3, parent: Option<(usize, usize, f64)>| {
        fio_prof::tally::rows(mirrors.len());
        for (i, m) in mirrors.iter().enumerate() {
            if m.height(eye) <= CLIP_OFF {
                continue;
            }
            if let Some((_, within, _)) = parent {
                // Itself, or wholly behind the glass it would be seen in.
                let glass = &mirrors[within];
                let before = |t: &[f32; 4]| {
                    glass.height([f64::from(t[0]), f64::from(t[1]), f64::from(t[2])]) > CLIP_OFF
                };
                if i == within || !m.tris.iter().any(before) {
                    continue;
                }
            }
            let d = m.distance(eye);
            let apart = parent.map_or(0.0, |(_, _, came)| (d - came).max(0.0) * 1.05);
            let fade = m.fade.min(far - apart);
            if d < fade {
                let node = Node {
                    mirror: i,
                    parent: parent.map(|p| p.0),
                    eye: m.reflect(eye),
                    fade,
                };
                open.push((d, node));
            }
        }
    };
    look(&mut open, eye, None);
    while found.len() < MAX_CANDIDATES && !open.is_empty() {
        // The nearest next (the first of equals).
        let k = (1..open.len()).fold(0, |a, b| if open[b].0 < open[a].0 { b } else { a });
        let (came, node) = open.remove(k);
        let (at, within, eye) = (found.len(), node.mirror, node.eye);
        found.push(node);
        look(&mut open, eye, Some((at, within, came)));
    }
    found
}

/// Of `nodes[range]` (one eye's), those the view shows: each seen through the glass it is seen
/// in, at most [`MAX_MIRRORS`], with the part of its picture that shows
/// (`x0, y0, x1, y1`, -1..1, y up). `view(eye, forward, up, clip)` is the
/// view-projection of a view (`clip`: `None` for the frame's own).
pub fn in_view(
    mirrors: &[Mirror],
    nodes: &[Node],
    range: std::ops::Range<usize>,
    [eye, forward, up]: [P3; 3],
    view: impl Fn([P3; 3], Option<[f64; 4]>) -> [f64; 16],
) -> Vec<Shown> {
    let whole = [-1.0, -1.0, 1.0, 1.0];
    let main = ([eye, forward, up], view([eye, forward, up], None), whole);
    let mut shown: Vec<Shown> = Vec::new();
    let mut views = Vec::new();
    for (i, n) in nodes.iter().enumerate().take(range.end).skip(range.start) {
        if shown.len() == MAX_MIRRORS {
            break;
        }
        let within = match n.parent {
            None => None,
            Some(p) => match shown.iter().position(|s| s.node == p) {
                Some(p) => Some(p),
                None => continue,
            },
        };
        let (from, vp, part) = within.map_or(&main, |p: usize| &views[p]);
        let m = &mirrors[n.mirror];
        let Some(r) = m.on_screen(vp) else { continue };
        let r = [
            r[0].max(part[0]),
            r[1].max(part[1]),
            r[2].min(part[2]),
            r[3].min(part[3]),
        ];
        if r[0] >= r[2] || r[1] >= r[3] {
            continue;
        }
        // The picture is left for right.
        let part = [-r[2], r[1], -r[0], r[3]];
        let look = [n.eye, m.reflect_dir(from[1]), m.reflect_dir(from[2])];
        views.push((look, view(look, Some(m.clip())), part));
        shown.push(Shown {
            node: i,
            within,
            look,
            clip: m.clip(),
            part,
        });
    }
    shown
}

/// One reflection to draw ([`in_view`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub node: usize,
    /// The one of the same list it is seen in.
    pub within: Option<usize>,
    /// Eye, forward, up.
    pub look: [P3; 3],
    pub clip: [f64; 4],
    pub part: [f64; 4],
}

/// What the scene holds of the mirrors.
#[derive(Default)]
pub struct Mirrors {
    /// Every mirror of the map, as its brushes stand now.
    pub all: Vec<Mirror>,
    /// Those the view may show, and the reflections in them ([`plan`]).
    pub near: Vec<Mirror>,
    /// (Split screen: the second player's, from `second` on.)
    pub nodes: Vec<Node>,
    pub second: usize,
    /// Moves when `near` or `nodes` change.
    pub version: u64,
    /// The scene generation `all` was read at.
    pub(crate) seen: Option<u64>,
}

impl Scene {
    /// The mirrors for a view from `eye` that reaches `far`. After
    /// [`Scene::sync`] and [`Scene::sync_brush_poses`], before the entities.
    /// With split screen's second eye (`Scene::eye2`), its own follow.
    pub fn sync_mirrors(&mut self, eye: P3, far: f64) {
        let _stage = fio_prof::tally::within("mirrors");
        if self.mirrors.seen != Some(self.generation) {
            self.mirrors.seen = Some(self.generation);
            self.mirrors.all = group(self.mirror_triangles().into_iter());
        }
        let all = &self.mirrors.all;
        if all.is_empty() && self.mirrors.near.is_empty() {
            return;
        }
        let mut nodes = plan(all, eye, far);
        let second = nodes.len();
        for n in self.eye2.iter().flat_map(|&eye| plan(all, eye, far)) {
            nodes.push(Node {
                parent: n.parent.map(|p| second + p),
                ..n
            });
        }
        let mut used: Vec<usize> = Vec::new();
        for n in &mut nodes {
            n.mirror = used.iter().position(|&u| u == n.mirror).unwrap_or_else(|| {
                used.push(n.mirror);
                used.len() - 1
            });
        }
        let near: Vec<Mirror> = used.into_iter().map(|i| all[i].clone()).collect();
        if near != self.mirrors.near || nodes != self.mirrors.nodes || second != self.mirrors.second
        {
            self.mirrors.second = second;
            self.mirrors.near = near;
            self.mirrors.nodes = nodes;
            self.mirrors.version += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(x: f32, z: f32) -> Tri {
        let n = [0.0, 0.0, 1.0];
        let tri = [([x, 0.0, z], n), ([x + 64.0, 0.0, z], n), ([x, 64.0, z], n)];
        (tri, None)
    }

    #[test]
    fn a_mirror_fades_by_the_cull_distance_or_its_own_lower_one() {
        let near = |fade: Option<f64>, far: f64| {
            let m = group([(wall(0.0, -500.0).0, fade)].into_iter());
            plan(&m, [0.0; 3], far).len()
        };
        assert_eq!(near(None, 1000.0), 1);
        assert_eq!(near(None, 400.0), 0);
        assert_eq!(near(Some(300.0), 1000.0), 0);
        // Never past the cull distance.
        assert_eq!(near(Some(5000.0), 400.0), 0);
        // On one plane the farthest counts; each face keeps its own.
        let (a, b) = (wall(0.0, -500.0).0, wall(90.0, -500.0).0);
        let m = group([(a, Some(300.0)), (b, Some(800.0))].into_iter());
        assert_eq!((m.len(), m[0].fade), (1, 800.0));
        assert_eq!((m[0].tris[0][3], m[0].tris[3][3]), (300.0, 800.0));
    }

    #[test]
    fn a_brush_says_how_far_its_mirrors_reflect() {
        let b = |text: &str| fio_json::parse(text).unwrap().as_object().unwrap().clone();
        let m = b(r#"{"textures": {"north": "tools/mirror.jpg"}, "mirror_fade_distance": 700}"#);
        assert!(has_mirror(&m));
        assert_eq!(fade_of(&m), Some(700.0));
        assert_eq!(fade_of(&b("{}")), None);
        assert_eq!(
            fade_of(&b(r#"{"mirror_fade_distance": 1}"#)),
            Some(MIN_FADE)
        );
        assert!(!has_mirror(&b(
            r#"{"textures": {"north": "walls/mirror.jpg"}}"#
        )));
    }

    #[test]
    fn faces_of_one_plane_are_one_mirror() {
        let m = group([wall(0.0, -10.0), wall(200.0, -10.0), wall(0.0, -20.0)].into_iter());
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].tris.len(), 6);
        assert_eq!((m[0].lo[0], m[0].hi[0]), (0.0, 264.0));
        assert_eq!(m[0].plane, [0.0, 0.0, 1.0, 10.0]);
    }

    #[test]
    fn a_point_is_as_far_behind_the_glass_as_before_it() {
        let m = &group([wall(0.0, -10.0)].into_iter())[0];
        assert_eq!(m.reflect([5.0, 6.0, 20.0]), [5.0, 6.0, -40.0]);
        assert_eq!(m.reflect_dir([1.0, 2.0, -3.0]), [1.0, 2.0, 3.0]);
        // The glass itself is behind the clip plane.
        let c = m.clip();
        assert!(c[2] * -10.0 + c[3] < 0.0);
    }

    #[test]
    fn only_mirrors_that_face_the_eye_and_are_near_count() {
        let m = group([wall(0.0, -10.0), wall(0.0, -300.0), wall(0.0, 50.0)].into_iter());
        let seen = |eye: P3, far: f64| -> Vec<usize> {
            plan(&m, eye, far).iter().map(|n| n.mirror).collect()
        };
        assert_eq!(seen([0.0, 0.0, 0.0], 1000.0), [0, 1]);
        assert_eq!(seen([0.0, 0.0, 0.0], 200.0), [0]);
        assert_eq!(seen([0.0, 0.0, 60.0], 1000.0), [2, 0, 1]);
    }

    /// Mirrors at z -100 (facing +z) and z 100 (facing -z), one a little
    /// wider than it is high.
    fn hall() -> Vec<Mirror> {
        let quad = |z: f32, n: f32| {
            let c = |x: f32, y: f32| ([x, y, z], [0.0, 0.0, n]);
            let q = [
                c(-50.0, -40.0),
                c(50.0, -40.0),
                c(50.0, 40.0),
                c(-50.0, 40.0),
            ];
            [([q[0], q[1], q[2]], None), ([q[0], q[2], q[3]], None)]
        };
        group(quad(-100.0, 1.0).into_iter().chain(quad(100.0, -1.0)))
    }

    #[test]
    fn two_facing_mirrors_go_on_as_far_as_the_light_may_come() {
        let m = hall();
        let nodes = plan(&m, [0.0; 3], 750.0);
        // Each mirror 100 away, then every 200 farther, turn about, while
        // there is 200 more to see in it.
        let far: Vec<f64> = nodes.iter().map(|n| n.eye[2].abs()).collect();
        assert_eq!(far, [200.0, 200.0, 400.0, 400.0, 600.0, 600.0]);
        for n in &nodes {
            if let Some(p) = n.parent {
                assert_ne!(nodes[p].mirror, n.mirror);
            }
        }
        // However far it may come, no more than the frame can choose from.
        assert_eq!(plan(&m, [0.0; 3], 1e9).len(), MAX_CANDIDATES);
    }

    #[test]
    fn a_hall_shows_only_the_way_it_is_looked_down() {
        let m = hall();
        let nodes = plan(&m, [0.0; 3], 1e9);
        let view = |look: [P3; 3], clip: Option<[f64; 4]>| {
            let _ = clip;
            // Right-handed, 90 degrees, square; the depth row unused.
            let [e, f, u] = look;
            let s = [
                f[1] * u[2] - f[2] * u[1],
                f[2] * u[0] - f[0] * u[2],
                f[0] * u[1] - f[1] * u[0],
            ];
            let mut m = [0.0; 16];
            for (row, v) in [(0, s), (1, u), (3, f)] {
                for k in 0..3 {
                    m[4 * k + row] = v[k];
                }
                m[12 + row] = -dot(v, e);
            }
            m
        };
        let look = [[0.0; 3], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]];
        let shown = in_view(&m, &nodes, 0..nodes.len(), look, view);
        // Straight down it: each reflection holds the next, and is smaller.
        assert_eq!(shown.len(), MAX_MIRRORS.min(nodes.len() / 2));
        for (i, s) in shown.iter().enumerate() {
            assert_eq!(s.within, i.checked_sub(1));
            assert_eq!(nodes[s.node].mirror, i % 2);
        }
        for w in shown.windows(2) {
            assert!(w[1].part[2] < w[0].part[2]);
        }
        let away = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        assert!(in_view(&m, &nodes, 0..nodes.len(), away, view).is_empty());
    }
}
