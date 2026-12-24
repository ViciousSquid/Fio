//! `engine/water_joins.py`: where water brushes touch, so their surfaces
//! meet without a seam.
//!
//! Only box water counts: an axis-aligned box, not turned, whose top is at
//! the same height as its neighbour's. Sides are numbered 0 -X, 1 +X, 2 -Z,
//! 3 +Z.
//!
//! Python's shader blends one brush towards the one partner a side has.
//! Here a body of touching water is one surface ([`stitch`]): its waves,
//! foam and rest height are functions of the place alone, worked out from
//! every brush of the body, and the brushes' meshes share their vertices
//! along every shared edge. Two like brushes side by side are drawn as
//! Python draws them; so are L and T shapes, four brushes round a corner,
//! several along one side and tops or faces up to [`TOUCH`] apart, where
//! Python's surfaces part.

/// How far apart two faces (or two tops) may be and still touch.
pub const TOUCH: f64 = 1.0;
/// A shared stretch shorter than this is not a join.
pub const MIN_SHARED: f64 = 4.0;
/// For each side: the axis it faces, the way it faces, the axis it runs
/// along.
const SIDES: [(usize, f64, usize); 4] = [(0, -1.0, 2), (0, 1.0, 2), (2, -1.0, 0), (2, 1.0, 0)];

/// A water brush's box, and whether it may join (a plain box, not turned).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterBox {
    pub centre: [f64; 3],
    pub half: [f64; 3],
    pub boxy: bool,
}

/// A stretch over which side `side` of box `a` touches box `b`: `(lo, hi)`
/// along the axis the side runs, in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub a: usize,
    pub side: usize,
    pub b: usize,
    pub lo: f64,
    pub hi: f64,
}

/// Every contact between `boxes`, from both sides, by box, side, partner.
pub fn contacts(boxes: &[WaterBox]) -> Vec<Contact> {
    let usable: Vec<usize> = (0..boxes.len())
        .filter(|&i| {
            let b = &boxes[i];
            b.boxy
                && b.centre.iter().all(|v| v.is_finite())
                && b.half.iter().all(|v| v.is_finite() && *v > 0.0)
        })
        .collect();
    let mut out = Vec::new();
    for &a in &usable {
        let (c, h) = (boxes[a].centre, boxes[a].half);
        for (side, &(axis, way, along)) in SIDES.iter().enumerate() {
            let face = c[axis] + way * h[axis];
            for &b in &usable {
                let (d, k) = (boxes[b].centre, boxes[b].half);
                if a == b
                    || (c[1] + h[1] - (d[1] + k[1])).abs() > TOUCH
                    || (face - (d[axis] - way * k[axis])).abs() > TOUCH
                {
                    continue;
                }
                let lo = (c[along] - h[along]).max(d[along] - k[along]);
                let hi = (c[along] + h[along]).min(d[along] + k[along]);
                if hi - lo >= MIN_SHARED {
                    out.push(Contact { a, side, b, lo, hi });
                }
            }
        }
    }
    out
}

/// A body of water: the brushes (indices) touching one another, in order,
/// and their combined box.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub brushes: Vec<usize>,
    pub lo: [f64; 3],
    pub hi: [f64; 3],
}

/// `water_bodies`: the bodies the pairs of touching `boxes` make, in the
/// order of their first brush. A brush that touches no other is in none.
pub fn bodies(boxes: &[WaterBox], touching: impl IntoIterator<Item = (usize, usize)>) -> Vec<Body> {
    let mut parent: Vec<usize> = (0..boxes.len()).collect();
    let mut joined = vec![false; boxes.len()];
    for (a, b) in touching {
        (joined[a], joined[b]) = (true, true);
        let (a, b) = (root(&mut parent, a), root(&mut parent, b));
        parent[b] = a;
    }
    let mut of_root: std::collections::HashMap<usize, usize> = Default::default();
    let mut out: Vec<Body> = Vec::new();
    for k in (0..boxes.len()).filter(|&k| joined[k]) {
        let index = *of_root.entry(root(&mut parent, k)).or_insert_with(|| {
            out.push(Body {
                brushes: Vec::new(),
                lo: [f64::INFINITY; 3],
                hi: [f64::NEG_INFINITY; 3],
            });
            out.len() - 1
        });
        let body = &mut out[index];
        body.brushes.push(k);
        for a in 0..3 {
            body.lo[a] = body.lo[a].min(boxes[k].centre[a] - boxes[k].half[a]);
            body.hi[a] = body.hi[a].max(boxes[k].centre[a] + boxes[k].half[a]);
        }
    }
    out
}

fn root(parent: &mut [usize], mut k: usize) -> usize {
    while parent[k] != k {
        parent[k] = parent[parent[k]];
        k = parent[k];
    }
    k
}

// ---- one surface ------------------------------------------------------------

/// What each brush brings to its body's surface: its waves' height and
/// spacing (0..1) and its flow (world units a second, x and z).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub amp: f64,
    pub spread: f64,
    pub flow: [f64; 2],
}

/// A brush of a body, as it is drawn: its walls where no other water
/// stands (unit-box vertices: position, normal, uv) and its share of the
/// body's surface, in the world: position at rest; distance to the shore,
/// wave height, [`pack`]ed spacing and shore fade; flow.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stitched {
    pub walls: Vec<[f32; 8]>,
    pub top: Vec<[f32; 8]>,
    pub index: Vec<u32>,
}

/// Two numbers of 0..1 in one: the spacing in 4095 steps, the fade in the
/// fraction.
pub fn pack(spread: f64, fade: f64) -> f32 {
    ((spread.clamp(0.0, 1.0) * 4095.0).round() + (fade.clamp(0.0, 1.0) * 1024.0).round() / 2048.0) as f32
}

/// A rectangle's or a segment's distance from (x, z).
fn far(lo: [f64; 2], hi: [f64; 2], p: [f64; 2]) -> f64 {
    let d = [0, 1].map(|a| (lo[a] - p[a]).max(p[a] - hi[a]).max(0.0));
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

fn smooth(x: f64) -> f64 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The brushes of `body` as one surface, in the order of `body.brushes`.
pub fn stitch(boxes: &[WaterBox], looks: &[Look], contacts: &[Contact], body: &Body) -> Vec<Stitched> {
    let n = body.brushes.len();
    let local = |k: usize| body.brushes.iter().position(|&b| b == k);
    let mine: Vec<(usize, usize, usize)> = contacts
        .iter()
        .filter_map(|c| Some((local(c.a)?, c.side, local(c.b)?)))
        .collect();
    // Faces that touch are one face, half way between them.
    let face_of = |i: usize, side: usize| {
        let (b, (axis, way, _)) = (&boxes[body.brushes[i]], SIDES[side]);
        b.centre[axis] + way * b.half[axis]
    };
    let mut parent: Vec<usize> = (0..4 * n).collect();
    for &(a, side, b) in &mine {
        let (x, y) = (root(&mut parent, 4 * a + side), root(&mut parent, 4 * b + (side ^ 1)));
        parent[y.max(x)] = x.min(y);
    }
    let mut sums = vec![(0.0f64, 0u32); 4 * n];
    for f in 0..4 * n {
        let r = root(&mut parent, f);
        sums[r].0 += face_of(f / 4, f % 4);
        sums[r].1 += 1;
    }
    let mut faces = vec![0.0f64; 4 * n];
    for f in 0..4 * n {
        let (sum, count) = sums[root(&mut parent, f)];
        faces[f] = sum / f64::from(count);
    }
    // Per brush: its low and high corner across the ground.
    let rects: Vec<([f64; 2], [f64; 2])> = (0..n)
        .map(|i| ([faces[4 * i], faces[4 * i + 2]], [faces[4 * i + 1], faces[4 * i + 3]]))
        .collect();
    let deep: Vec<(f64, f64)> = body
        .brushes
        .iter()
        .map(|&k| (boxes[k].centre[1] - boxes[k].half[1], boxes[k].centre[1] + boxes[k].half[1]))
        .collect();
    // Each side less what stands against it: the shore (as segments), and
    // the walls to draw: all of an open stretch, and of a shared one what
    // is deeper than the water beyond it.
    let mut shore: Vec<([f64; 2], [f64; 2])> = Vec::new();
    let mut walls: Vec<Vec<[f32; 8]>> = vec![Vec::new(); n];
    for i in 0..n {
        // (In the box's own order: they are blended over one another.)
        for side in [2, 3, 0, 1] {
            let along = SIDES[side].2;
            let along = along / 2;
            let (lo, hi) = (rects[i].0[along], rects[i].1[along]);
            let beyond: Vec<(f64, f64, f64)> = mine
                .iter()
                .filter(|m| m.0 == i && m.1 == side)
                .map(|m| (rects[m.2].0[along].max(lo), rects[m.2].1[along].min(hi), deep[m.2].0))
                .collect();
            let mut cuts = vec![lo, hi];
            cuts.extend(beyond.iter().flat_map(|b| [b.0, b.1]));
            cuts.sort_by(f64::total_cmp);
            for w in cuts.windows(2).filter(|w| w[1] - w[0] > 1.0e-6) {
                let middle = (w[0] + w[1]) * 0.5;
                let bed = beyond
                    .iter()
                    .filter(|b| b.0 <= middle && middle <= b.1)
                    .map(|b| b.2)
                    .fold(f64::INFINITY, f64::min);
                let (bottom, top) = deep[i];
                let at = faces[4 * i + side];
                if bed.is_infinite() {
                    let (mut a, mut b) = ([at; 2], [at; 2]);
                    (a[along], b[along]) = (w[0], w[1]);
                    shore.push((a, b));
                }
                if bed > bottom + 1.0e-6 {
                    let k = &boxes[body.brushes[i]];
                    wall(&mut walls[i], k, side, [w[0], w[1]], [bottom, bed.min(top)]);
                }
            }
        }
    }
    // The surface's cuts along x and z, shared by every brush: a lattice
    // about as fine as the lone brush's grid, and every brush's edges.
    let area: f64 = rects.iter().map(|(lo, hi)| (hi[0] - lo[0]) * (hi[1] - lo[1])).sum();
    let step = (area / (4096.0 * n as f64)).sqrt().max(4.0);
    let cuts = |axis: usize, lo: f64, hi: f64| {
        let first = (lo / step).floor() as i64 + 1;
        let mut v: Vec<f64> = (first..).map(|k| k as f64 * step).take_while(|c| *c < hi).collect();
        v.extend(rects.iter().flat_map(|r| [r.0[axis], r.1[axis]]).filter(|e| *e > lo && *e < hi));
        v.extend([lo, hi]);
        v.sort_by(f64::total_cmp);
        v.dedup();
        v
    };
    let look = |i: usize| looks[body.brushes[i]];
    let narrow: Vec<f64> = rects.iter().map(|(lo, hi)| (hi[0] - lo[0]).min(hi[1] - lo[1])).collect();
    let reach = 64.0f64.max(2.0 * step);
    (0..n)
        .map(|i| {
            let (lo, hi) = rects[i];
            let (xs, zs) = (cuts(0, lo[0], hi[0]), cuts(1, lo[1], hi[1]));
            // Only what can matter somewhere on this brush.
            let apart = |a: [f64; 2], b: [f64; 2]| {
                let d = [0, 1].map(|k| (a[k] - hi[k]).max(lo[k] - b[k]).max(0.0));
                (d[0] * d[0] + d[1] * d[1]).sqrt()
            };
            let shore: Vec<_> = shore.iter().filter(|s| apart(s.0, s.1) < reach).collect();
            let blend = |j: usize| (narrow[j] * 0.5).clamp(8.0, 160.0);
            let near: Vec<usize> = (0..n).filter(|&j| apart(rects[j].0, rects[j].1) < blend(j)).collect();
            let mut top = Vec::with_capacity(xs.len() * zs.len());
            for &z in &zs {
                for &x in &xs {
                    let p = [x, z];
                    let open = shore.iter().map(|s| far(s.0, s.1, p)).fold(reach, f64::min);
                    let (mut sum, mut y, mut fade_w) = (0.0, 0.0, 0.0);
                    let mut l = Look::default();
                    for &j in &near {
                        let w = 1.0 - smooth(far(rects[j].0, rects[j].1, p) / blend(j));
                        if w <= 0.0 {
                            continue;
                        }
                        let k = look(j);
                        sum += w;
                        y += w * deep[j].1;
                        fade_w += w * (narrow[j] * 0.25).clamp(4.0, 48.0);
                        l.amp += w * k.amp;
                        l.spread += w * k.spread;
                        l.flow[0] += w * k.flow[0];
                        l.flow[1] += w * k.flow[1];
                    }
                    let fade = smooth(open / (fade_w / sum));
                    top.push([
                        x as f32,
                        (y / sum) as f32,
                        z as f32,
                        open as f32,
                        (l.amp / sum) as f32,
                        pack(l.spread / sum, fade),
                        (l.flow[0] / sum) as f32,
                        (l.flow[1] / sum) as f32,
                    ]);
                }
            }
            let row = xs.len() as u32;
            let mut index = Vec::with_capacity((xs.len() - 1) * (zs.len() - 1) * 6);
            for j in 0..zs.len() as u32 - 1 {
                for i in 0..row - 1 {
                    let a = j * row + i;
                    index.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
                }
            }
            Stitched {
                walls: walls[i].clone(),
                top,
                index,
            }
        })
        .collect()
}

/// A wall of side `side` of `b` over `(lo, hi)` along it and `(low, high)`
/// up it, in the box's unit cube.
fn wall(out: &mut Vec<[f32; 8]>, b: &WaterBox, side: usize, span: [f64; 2], up: [f64; 2]) {
    let (axis, way, along) = SIDES[side];
    let unit = |a: usize, v: f64| ((v - b.centre[a]) / (2.0 * b.half[a])).clamp(-0.5, 0.5) as f32;
    let corner = |s: usize, t: usize| {
        let mut v = [0.0f32; 8];
        v[axis] = 0.5 * way as f32;
        v[1] = unit(1, up[t]);
        v[along] = unit(along, span[s]);
        v[3 + axis] = way as f32;
        (v[6], v[7]) = match along {
            2 => (v[1] + 0.5, 0.5 - v[2]),
            _ => (v[0] + 0.5, v[1] + 0.5),
        };
        v
    };
    out.extend([corner(0, 0), corner(1, 0), corner(1, 1), corner(1, 1), corner(0, 1), corner(0, 0)]);
}

/// A reflection probe: where it stands and how far it reaches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Probe {
    pub pos: [f64; 3],
    pub radius: f64,
}

/// `body_probes` for one body: of the probes whose radius reaches the box,
/// the one nearest to it, then nearest its centre.
pub fn body_probe(lo: [f64; 3], hi: [f64; 3], probes: &[Probe]) -> Option<usize> {
    let length = |v: [f64; 3]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
    let mut best: Option<(f64, usize)> = None;
    for (i, p) in probes.iter().enumerate() {
        let to_box = length([0, 1, 2].map(|a| p.pos[a].max(lo[a]).min(hi[a]) - p.pos[a]));
        if to_box > p.radius {
            continue;
        }
        let to_centre = length([0, 1, 2].map(|a| (lo[a] + hi[a]) * 0.5 - p.pos[a]));
        let rank = to_box * 1.0e6 + to_centre;
        if best.is_none_or(|(b, _)| rank < b) {
            best = Some((rank, i));
        }
    }
    best.map(|(_, i)| i)
}

/// `_water_probe_textures` for water that touches no other: the nearest
/// probe whose radius holds its centre.
pub fn nearest_probe(centre: [f64; 3], probes: &[Probe]) -> Option<usize> {
    let d2 = |p: &Probe| (0..3).map(|a| (centre[a] - p.pos[a]).powi(2)).sum::<f64>();
    let mut best: Option<(f64, usize)> = None;
    for (i, p) in probes.iter().enumerate() {
        let d = d2(p);
        if d <= p.radius * p.radius && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, i));
        }
    }
    best.map(|(_, i)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_json::Value;

    fn floats(v: &Value) -> Vec<f64> {
        let a = v.as_array().expect("a list");
        a.iter().map(|v| v.as_f64().expect("a number")).collect()
    }

    /// What `find_joins` gives of [`contacts`]: per side the partner of
    /// the longest stretch (the first of equals), in the unit box.
    fn find_joins(boxes: &[WaterBox]) -> Vec<[Option<(usize, f64, f64)>; 4]> {
        let mut out = vec![[None; 4]; boxes.len()];
        let mut length = vec![[f64::NEG_INFINITY; 4]; boxes.len()];
        for c in contacts(boxes) {
            if c.hi - c.lo <= length[c.a][c.side] {
                continue;
            }
            length[c.a][c.side] = c.hi - c.lo;
            let (b, along) = (&boxes[c.a], SIDES[c.side].2);
            let at = |v: f64| ((v - b.centre[along]) / (2.0 * b.half[along])).clamp(-0.5, 0.5);
            out[c.a][c.side] = Some((c.b, at(c.lo), at(c.hi)));
        }
        out
    }

    /// `diff/python/emit_water_fixtures.py`: scattered boxes, their joins,
    /// bodies and the probes the bodies reflect.
    #[test]
    fn finds_what_python_finds() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/diff/fixtures/water/joins.json");
        let f = fio_json::parse(&std::fs::read_to_string(p).unwrap()).unwrap();
        let mut met = 0;
        for case in f.as_array().unwrap() {
            let get = |k: &str| case.get(k).and_then(Value::as_array).expect(k);
            let boxes: Vec<WaterBox> = get("boxes")
                .iter()
                .map(|b| {
                    let b = floats(b);
                    WaterBox {
                        centre: [b[0], b[1], b[2]],
                        half: [b[3], b[4], b[5]],
                        boxy: b[6] != 0.0,
                    }
                })
                .collect();
            let joins = find_joins(&boxes);
            for (i, want) in get("joins").iter().enumerate() {
                for (s, want) in want.as_array().unwrap().iter().enumerate() {
                    let want = floats(want);
                    match joins[i][s] {
                        None => assert_eq!(want[0], -1.0, "{i} {s}"),
                        Some((partner, lo, hi)) => {
                            met += 1;
                            assert_eq!(partner as f64, want[0], "{i} {s}");
                            assert!((lo - want[1]).abs() < 1e-12 && (hi - want[2]).abs() < 1e-12);
                        }
                    }
                }
            }
            let probes: Vec<Probe> = get("probes")
                .iter()
                .map(|p| {
                    let p = floats(p);
                    Probe {
                        pos: [p[0], p[1], p[2]],
                        radius: p[3],
                    }
                })
                .collect();
            let pairs = joins.iter().enumerate().flat_map(|(a, s)| {
                s.iter().flatten().map(move |j| (a, j.0))
            });
            let found = bodies(&boxes, pairs);
            let want = get("bodies");
            assert_eq!(found.len(), want.len());
            for (body, want) in found.iter().zip(want) {
                let of = |k: &str| floats(want.get(k).expect(k));
                assert_eq!(body.brushes, of("brushes").iter().map(|v| *v as usize).collect::<Vec<_>>());
                assert_eq!((body.lo.to_vec(), body.hi.to_vec()), (of("lo"), of("hi")));
                let probe = want.get("probe").and_then(Value::as_f64).unwrap();
                let got = body_probe(body.lo, body.hi, &probes).map_or(-1.0, |i| i as f64);
                assert_eq!(got, probe);
            }
        }
        assert!(met > 50, "the scatter makes joins");
    }

    fn at(x: [f64; 2], z: [f64; 2], y: [f64; 2]) -> WaterBox {
        let mid = |v: [f64; 2]| ((v[0] + v[1]) * 0.5, (v[1] - v[0]) * 0.5);
        let (x, y, z) = (mid(x), mid(y), mid(z));
        WaterBox {
            centre: [x.0, y.0, z.0],
            half: [x.1, y.1, z.1],
            boxy: true,
        }
    }

    fn stitched(boxes: &[WaterBox], looks: &[Look]) -> Vec<Stitched> {
        let touch = contacts(boxes);
        let found = bodies(boxes, touch.iter().map(|c| (c.a, c.b)));
        assert_eq!(found.len(), 1);
        stitch(boxes, looks, &touch, &found[0])
    }

    /// Every edge of the brushes' surfaces is shared by two triangles, or
    /// lies on the shore, where the water is at rest.
    fn watertight(parts: &[Stitched]) -> usize {
        let mut edges: std::collections::HashMap<[[u32; 8]; 2], u32> = Default::default();
        for p in parts {
            for t in p.index.chunks_exact(3) {
                for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                    let mut e = [t[a], t[b]].map(|i| p.top[i as usize].map(f32::to_bits));
                    e.sort();
                    *edges.entry(e).or_default() += 1;
                }
            }
        }
        let mut open = 0;
        for (e, n) in &edges {
            assert!(*n <= 2);
            if *n == 1 {
                open += 1;
                for v in e {
                    let v = v.map(f32::from_bits);
                    assert_eq!((v[3], v[5].fract()), (0.0, 0.0), "{v:?}");
                }
            }
        }
        open
    }

    fn look(amp: f64) -> Look {
        Look {
            amp,
            spread: amp / 20.0,
            flow: [amp, -1.0],
        }
    }

    #[test]
    fn every_shape_is_one_watertight_surface() {
        let y = [-100.0, 0.0];
        let shapes: Vec<Vec<WaterBox>> = vec![
            // Side by side.
            vec![at([-600.0, 0.0], [-300.0, 300.0], y), at([0.0, 600.0], [-300.0, 300.0], y)],
            // An L, its arms of other widths.
            vec![at([0.0, 300.0], [0.0, 100.0], y), at([0.0, 77.0], [100.0, 391.0], y)],
            // A T whose stem and two bars meet in one place, and a wide
            // side that touches three.
            vec![
                at([0.0, 500.0], [0.0, 200.0], y),
                at([0.0, 130.0], [200.0, 300.0], y),
                at([130.0, 300.0], [200.0, 333.0], y),
                at([350.0, 500.0], [200.0, 260.0], y),
            ],
            // Four round a corner.
            vec![
                at([0.0, 100.0], [0.0, 90.0], y),
                at([100.0, 160.0], [0.0, 90.0], y),
                at([0.0, 100.0], [90.0, 300.0], y),
                at([100.0, 160.0], [90.0, 300.0], y),
            ],
            // Not quite touching, and not quite level.
            vec![at([0.0, 100.0], [0.0, 90.0], y), at([100.75, 200.0], [3.0, 90.0], [-50.0, 0.5])],
        ];
        for boxes in &shapes {
            let looks: Vec<Look> = (0..boxes.len()).map(|i| look(3.0 + 5.0 * i as f64)).collect();
            assert!(watertight(&stitched(boxes, &looks)) > 100);
        }
    }

    #[test]
    fn the_shared_edge_takes_the_mean_of_both() {
        let y = [-100.0, 0.0];
        let boxes = [at([-600.0, 0.0], [-300.0, 300.0], y), at([0.0, 600.0], [-300.0, 300.0], y)];
        let parts = stitched(&boxes, &[look(4.0), look(10.0)]);
        let on = |p: &Stitched, x: f32| {
            let mut v = p.top.iter().filter(|v| v[0] == x && v[2].abs() < 5.0);
            *v.next().expect("a vertex there")
        };
        let seam = on(&parts[0], 0.0);
        assert_eq!((seam[4], seam[6], seam[7]), (7.0, 7.0, -1.0));
        assert_eq!(seam[5].fract(), 0.5, "no shore fade in the middle");
        // Away from it, each brush's own.
        assert_eq!((on(&parts[0], -600.0)[4], on(&parts[1], 600.0)[4]), (4.0, 10.0));
        // No wall stands between them.
        for p in &parts {
            assert_eq!(p.walls.len(), 3 * 6);
        }
    }

    #[test]
    fn a_deeper_pool_shows_its_wall_below_the_shallow_one() {
        let boxes = [
            at([0.0, 100.0], [0.0, 100.0], [-100.0, 0.0]),
            at([100.0, 200.0], [0.0, 100.0], [-20.0, 0.0]),
        ];
        let parts = stitched(&boxes, &[look(1.0); 2]);
        assert_eq!((parts[0].walls.len(), parts[1].walls.len()), (4 * 6, 3 * 6));
        let shared = parts[0].walls.iter().filter(|v| v[3] > 0.5);
        assert_eq!(shared.map(|v| v[1]).fold(-1.0, f32::max), 0.3);
    }
}
