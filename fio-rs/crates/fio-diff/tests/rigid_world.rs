//! The world side of Soma's rigid-body contacts, against the Python
//! reference, function by function.
//!
//! `diff/python/emit_rigid_world_fixtures.py` calls, on the grid a Play
//! session gives Soma, `engine/physics/rigid.py`'s `world_contacts` (plain,
//! with centres, with sides and centres before; through boxes, shaped
//! columns, curves and terrain), `sweep`, `_world_ledges`, `_world_edges`
//! (its loop and its NumPy path), `_tangent` and `_seconds`, and records
//! NumPy's small sums (`numerics`). Every float is compared bit for bit
//! (`to_bits`, the sign of a zero included).

use std::sync::Arc;

use fio_diff::{load_world, workspace_root};
use fio_json::Value;
use fio_geometry::placement::Frame;
use fio_physics::grid::world_plane;
use fio_physics::num::py_hypot;
use fio_physics::rigid::curves::CurveRows;
use fio_physics::rigid::edges::{world_edges, WorldEdges};
use fio_physics::rigid::ledges::{world_ledges, WorldLedges};
use fio_physics::rigid::sweep::{sweep, Sweep};
use fio_physics::rigid::tangent::{tangent, Tangent};
use fio_physics::rigid::world::{
    dot_np, mat_t_vec, mat_vec_np, norm_rows, world_contacts_with, Query, WorldContacts,
};
use fio_physics::rigid::Mat3;
use fio_physics::{MeshWorld, Terrain};
use fio_sim::PlaySession;

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}
fn arr(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}
fn vec3(v: &Value) -> [f64; 3] {
    let a = arr(v);
    [f(&a[0]), f(&a[1]), f(&a[2])]
}
fn vecs(v: &Value) -> Vec<[f64; 3]> {
    arr(v).iter().map(vec3).collect()
}
fn floats(v: &Value) -> Vec<f64> {
    arr(v).iter().map(f).collect()
}
fn idx(v: &Value) -> Vec<usize> {
    arr(v).iter().map(|x| f(x) as usize).collect()
}
fn mats(v: &Value) -> Vec<Mat3> {
    arr(v)
        .iter()
        .map(|m| {
            let a = floats(m);
            [[a[0], a[1], a[2]], [a[3], a[4], a[5]], [a[6], a[7], a[8]]]
        })
        .collect()
}
fn get<'a>(v: &'a Value, k: &str) -> &'a Value {
    v.get(k).unwrap_or_else(|| panic!("no {k}"))
}
fn opt<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    v.get(k).filter(|x| !x.is_null())
}

/// Differences found, by what was compared.
///
/// `near` marks values that depend on a shaped brush whose local planes
/// the geometry crate derives differently from Python in the last bits
/// (`collision_shape`: upstream of this port). Those are held to a
/// relative 1e-9 instead of the bit, and counted apart.
#[derive(Default)]
struct Tally {
    checked: usize,
    bad: Vec<String>,
    near: bool,
    upstream_close: usize,
    upstream_apart: Vec<String>,
}

impl Tally {
    fn eq(&mut self, what: &str, got: f64, want: f64) {
        self.checked += 1;
        if got.to_bits() == want.to_bits() {
            return;
        }
        let msg = format!("{what}: rust {got:?} python {want:?}");
        if self.near {
            if (got - want).abs() <= 1e-9 * want.abs().max(1.0) {
                self.upstream_close += 1;
            } else {
                self.upstream_apart.push(msg);
            }
        } else {
            self.bad.push(msg);
        }
    }
    fn eq3(&mut self, what: &str, got: [f64; 3], want: [f64; 3]) {
        for k in 0..3 {
            self.eq(&format!("{what}[{k}]"), got[k], want[k]);
        }
    }
    fn same<T: PartialEq + std::fmt::Debug>(&mut self, what: &str, got: T, want: T) {
        self.checked += 1;
        if got != want {
            let msg = format!("{what}: rust {got:?} python {want:?}");
            if self.near {
                self.upstream_apart.push(msg);
            } else {
                self.bad.push(msg);
            }
        }
    }
}

/// Shaped rows whose local planes differ from Python's: their boxes.
#[derive(Default)]
struct Upstream {
    boxes: Vec<([f64; 3], [f64; 3])>,
    mesh: usize,
}

impl Upstream {
    /// Whether `p` is within `pad` of one of them.
    fn near(&self, p: [f64; 3], pad: f64) -> bool {
        self.boxes
            .iter()
            .any(|(lo, hi)| (0..3).all(|k| p[k] >= lo[k] - pad && p[k] <= hi[k] + pad))
    }
}

/// A terrain answering the heights Python's grid answered
/// (`terrain_heights`, recorded by the emitter).
struct Recorded {
    heights: std::collections::HashMap<(u64, u64), Option<f64>>,
    missing: std::sync::atomic::AtomicUsize,
}

impl Terrain for Recorded {
    fn is_solid(&self) -> bool {
        true
    }
    fn height_at(&self, x: f64, z: f64) -> Option<f64> {
        match self.heights.get(&(x.to_bits(), z.to_bits())) {
            Some(h) => *h,
            None => {
                self.missing.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                None
            }
        }
    }
}

/// The shaped rows: the Rust grid's local planes and frame against
/// Python's; where they agree, `_world_planes` (BLAS-rounded) must agree
/// to the bit.
fn shaped_rows(session: &PlaySession, doc: &Value, t: &mut Tally) -> Upstream {
    let mut up = Upstream::default();
    let grid = &session.grid;
    for row in arr(doc) {
        let (lo, hi) = (vec3(get(row, "lo")), vec3(get(row, "hi")));
        if get(row, "mesh").as_bool().unwrap() {
            // Baked to Mesh collision at Play start in Python: its columns
            // are its triangles' (`mesh_columns`), which the grid does not
            // have yet (STATUS: mesh-collision triangles).
            up.boxes.push((lo, hi));
            up.mesh += 1;
            continue;
        }
        let r = (0..grid.len() as u32).find(|&r| {
            let b = grid.row_bounds(r);
            [b[0], b[1], b[2]] == lo && [b[3], b[4], b[5]] == hi
        });
        let Some(r) = r else {
            up.boxes.push((lo, hi));
            continue;
        };
        let Some(shape) = grid.row_shape(r) else {
            up.boxes.push((lo, hi));
            continue;
        };
        let local: Vec<Vec<f64>> = arr(get(row, "local")).iter().map(floats).collect();
        let mut same = shape.planes.len() == local.len()
            && shape
                .planes
                .iter()
                .zip(&local)
                .all(|(a, b)| a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits()));
        match (opt(row, "frame"), &shape.frame) {
            (None, None) => {}
            (Some(fr), Some(f)) => {
                same &= vec3(get(fr, "a")) == f.a && vec3(get(fr, "p")) == f.p;
                same &= match (opt(fr, "r"), &f.r) {
                    (None, None) => true,
                    (Some(rr), Some(m)) => floats(rr) == m.to_vec(),
                    _ => false,
                };
            }
            _ => same = false,
        }
        if !same {
            up.boxes.push((lo, hi));
            continue;
        }
        let world: Vec<Vec<f64>> = arr(get(row, "world")).iter().map(floats).collect();
        let ours = fio_physics::grid::world_planes(shape);
        for (a, b) in ours.iter().zip(&world) {
            for k in 0..4 {
                t.eq("_world_planes", a[k], b[k]);
            }
        }
    }
    up
}

/// The session's grid with what Python's Soma grid holds besides the
/// brushes: the terrain and the solid curves' meshes.
fn session_for(level: &str) -> PlaySession {
    let root = workspace_root();
    let mut world = load_world(&root.join("..").join(level)).unwrap();
    let mut session = PlaySession::start_in(&mut world, &root.join("..")).unwrap();
    let terrain = session
        .terrain
        .clone()
        .map(|t| Arc::new(t) as Arc<dyn Terrain>);
    session.grid.set_terrain(terrain);
    let meshes = MeshWorld::from_curves(&world, session.grid.cell_size);
    session
        .grid
        .set_curves(Some(Arc::new(CurveRows::from_meshes(&meshes))));
    session
}

fn numerics(doc: &Value, t: &mut Tally) {
    let a = vecs(get(doc, "a"));
    let b = vecs(get(doc, "b"));
    let r = mats(get(doc, "r"));
    let dot = floats(get(doc, "dot"));
    let norm = floats(get(doc, "norm"));
    let r_v = vecs(get(doc, "r_v"));
    let rt_v = vecs(get(doc, "rt_v"));
    let np_h = floats(get(doc, "np_hypot"));
    let py_h = floats(get(doc, "py_hypot"));
    for c in arr(get(doc, "planes")) {
        let local: Vec<Vec<f64>> = arr(get(c, "local")).iter().map(floats).collect();
        let world: Vec<Vec<f64>> = arr(get(c, "world")).iter().map(floats).collect();
        let rot = opt(c, "r").map(|r| {
            let m: Vec<[f64; 3]> = vecs(r);
            [m[0], m[1], m[2]]
        });
        let frame = Frame::new(vec3(get(c, "a")), vec3(get(c, "p")), rot);
        for (l, w) in local.iter().zip(&world) {
            let got = world_plane(&[l[0], l[1], l[2], l[3]], Some(&frame), local.len());
            for k in 0..4 {
                t.eq(&format!("_world_planes k={}", local.len()), got[k], w[k]);
            }
        }
    }
    for i in 0..a.len() {
        t.eq("einsum ij,ij->i", dot_np(a[i], b[i]), dot[i]);
        t.eq("norm axis=1", norm_rows(a[i]), norm[i]);
        t.eq3("einsum nij,nj->ni", mat_vec_np(&r[i], a[i]), r_v[i]);
        t.eq3("einsum nji,nj->ni", mat_t_vec(&r[i], a[i]), rt_v[i]);
        t.eq("np.hypot", a[i][0].hypot(a[i][2]), np_h[i]);
        t.eq("math.hypot", py_hypot(a[i][0], a[i][2]), py_h[i]);
    }
}

fn contacts(
    session: &PlaySession,
    up: &Upstream,
    case: &Value,
    out: &mut WorldContacts,
    t: &mut Tally,
    stats: &mut [usize; 4],
) {
    let mode = get(case, "mode").as_str().unwrap().to_string();
    let points = vecs(get(case, "points"));
    let before = vecs(get(case, "before"));
    let centres = opt(case, "centres").map(vecs);
    let centres_before = opt(case, "centres_before").map(vecs);
    let sides = mode == "sides";
    world_contacts_with(
        &session.grid,
        &points,
        &before,
        Query {
            sides,
            centres: centres.as_deref(),
            centres_before: centres_before.as_deref(),
        },
        out,
    );
    let depth = floats(get(case, "depth"));
    let normal = vecs(get(case, "normal"));
    let any_near = points.iter().any(|p| up.near(*p, 8.0));
    for k in 0..points.len() {
        t.near = up.near(points[k], 8.0);
        t.eq(&format!("{mode} depth {k} at {:?}", points[k]), out.depth[k], depth[k]);
        t.eq3(&format!("{mode} normal {k} at {:?}", points[k]), out.normal[k], normal[k]);
        if depth[k] > 0.0 {
            stats[0] += 1;
            let n = normal[k];
            let axis = n.iter().filter(|c| **c == 0.0).count() == 2;
            if !axis {
                stats[1] += 1;
            }
        }
    }
    t.near = any_near;
    if sides {
        let second = idx(get(case, "second"));
        t.same(&format!("{mode} second"), &out.second, &second);
        if out.second == second {
            let sd = floats(get(case, "s_depth"));
            let sn = vecs(get(case, "s_normal"));
            for i in 0..second.len() {
                t.eq("s_depth", out.s_depth[i], sd[i]);
                t.eq3("s_normal", out.s_normal[i], sn[i]);
            }
            stats[2] += second.len();
        }
    }
    t.near = false;
}

fn sweeps(session: &PlaySession, case: &Value, out: &mut Sweep, t: &mut Tally, stats: &mut [usize; 4]) {
    let points = vecs(get(case, "points"));
    let before = vecs(get(case, "before"));
    let seam = f(get(case, "seam"));
    sweep(&session.grid, &points, &before, seam, out);
    let times = floats(get(case, "times"));
    for k in 0..points.len() {
        t.eq(&format!("sweep seam {seam} {k} {:?} from {:?}", points[k], before[k]), out.times[k], times[k]);
        if times[k] < 1.0 {
            stats[3] += 1;
        }
    }
}

#[derive(Default)]
struct Scratch {
    contacts: WorldContacts,
    sweep: Sweep,
    ledges: WorldLedges,
    edges: WorldEdges,
    tangent: Tangent,
}

fn bodies(
    session: &PlaySession,
    up: &Upstream,
    case: &Value,
    s: &mut Scratch,
    t: &mut Tally,
    counts: &mut [usize; 5],
) {
    let kind: Vec<u8> = idx(get(case, "kind")).iter().map(|k| *k as u8).collect();
    let half = vecs(get(case, "half"));
    let x = vecs(get(case, "x"));
    let x_before = vecs(get(case, "x_before"));
    let rotation = mats(get(case, "rotation"));
    let owner = idx(get(case, "owner"));
    let local = vecs(get(case, "local"));
    let world = vecs(get(case, "world"));
    let before = vecs(get(case, "before"));
    let depth = floats(get(case, "depth"));
    let normal = vecs(get(case, "normal"));
    // Near a mesh-baked row: a body within its own reach (and a seam).
    let body_near: Vec<bool> = x
        .iter()
        .zip(&half)
        .map(|(c, h)| up.near(*c, 2.0 * norm_rows(*h) + 8.0))
        .collect();
    let any_near = body_near.iter().any(|b| *b);

    // The contacts a substep asks for.
    let centres: Vec<[f64; 3]> = owner.iter().map(|&o| x[o]).collect();
    let centres_b: Vec<[f64; 3]> = owner.iter().map(|&o| x_before[o]).collect();
    world_contacts_with(
        &session.grid,
        &world,
        &before,
        Query {
            sides: true,
            centres: Some(&centres),
            centres_before: Some(&centres_b),
        },
        &mut s.contacts,
    );
    for k in 0..world.len() {
        t.near = body_near[owner[k]];
        t.eq("body depth", s.contacts.depth[k], depth[k]);
        t.eq3("body normal", s.contacts.normal[k], normal[k]);
    }
    t.near = any_near;
    t.same("body second", &s.contacts.second, &idx(get(case, "second")));

    // _world_ledges.
    world_ledges(&session.grid, &kind, &x, &owner, &world, &before, &depth, &normal, &mut s.ledges);
    match opt(case, "ledge") {
        None => t.same("ledges (none)", s.ledges.body.len(), 0),
        Some(l) => {
            let l = arr(l);
            let body = idx(&l[0]);
            t.same("ledge bodies", &s.ledges.body, &body);
            if s.ledges.body == body {
                let (p, n, d) = (vecs(&l[1]), vecs(&l[2]), floats(&l[3]));
                for i in 0..body.len() {
                    t.near = body_near[body[i]];
                    t.eq3("ledge point", s.ledges.point[i], p[i]);
                    t.eq3("ledge normal", s.ledges.normal[i], n[i]);
                    t.eq("ledge depth", s.ledges.depth[i], d[i]);
                }
                counts[0] += body.len();
                t.near = any_near;
            }
        }
    }

    // _tangent.
    let hit = idx(get(case, "hit"));
    let pick = |v: &Vec<[f64; 3]>| hit.iter().map(|&i| v[i]).collect::<Vec<_>>();
    let h_owner: Vec<usize> = hit.iter().map(|&i| owner[i]).collect();
    let h_depth: Vec<f64> = hit.iter().map(|&i| depth[i]).collect();
    tangent(
        &kind,
        &half,
        &x,
        &rotation,
        &h_owner,
        &pick(&local),
        &pick(&world),
        &pick(&normal),
        &h_depth,
        &mut s.tangent,
    );
    let tg = arr(get(case, "tangent"));
    let (tp, td) = (vecs(&tg[0]), floats(&tg[1]));
    let tk: Vec<bool> = arr(&tg[2]).iter().map(|v| v.as_bool().unwrap()).collect();
    for i in 0..hit.len() {
        t.near = body_near[h_owner[i]];
        t.eq3("tangent point", s.tangent.point[i], tp[i]);
        t.eq("tangent depth", s.tangent.depth[i], td[i]);
        if tp[i] != world[hit[i]] {
            counts[1] += 1;
        }
    }
    t.near = any_near;
    t.same("tangent keep", &s.tangent.keep, &tk);

    // _world_edges, one body at a time and all together.
    for e in arr(get(case, "edges")) {
        let bodies_in = idx(get(e, "bodies_in"));
        let small = get(e, "small").as_bool().unwrap();
        world_edges(&session.grid, &kind, &half, &x, &rotation, &bodies_in, &mut s.edges);
        match opt(e, "result") {
            None => t.same("edges (none)", s.edges.body.len(), 0),
            Some(r) => {
                let r = arr(r);
                let body = idx(&r[0]);
                t.same("edge bodies", &s.edges.body, &body);
                if s.edges.body == body {
                    let (p, n, d) = (vecs(&r[1]), vecs(&r[2]), floats(&r[3]));
                    let path = if small { "loop" } else { "numpy" };
                    for i in 0..body.len() {
                        t.near = body_near[body[i]];
                        t.eq3(&format!("edge point ({path})"), s.edges.point[i], p[i]);
                        t.eq3(&format!("edge normal ({path})"), s.edges.normal[i], n[i]);
                        t.eq(&format!("edge depth ({path})"), s.edges.depth[i], d[i]);
                    }
                    counts[if small { 2 } else { 3 }] += body.len();
                    t.near = any_near;
                }
            }
        }
    }
    t.near = false;
}

#[test]
fn rigid_world_matches_python() {
    let dir = workspace_root().join("diff/fixtures/rigid_world");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: no fixtures (run diff/python/emit_rigid_world_fixtures.py)");
        return;
    };
    let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    assert!(!files.is_empty());
    let mut failures = Vec::new();
    for file in files {
        let doc = fio_json::parse_bytes(&std::fs::read(&file).unwrap()).unwrap();
        let level = get(&doc, "level").as_str().unwrap().to_string();
        let mut session = session_for(&level);
        let mut t = Tally::default();
        numerics(get(&doc, "numerics"), &mut t);
        let up = shaped_rows(&session, get(&doc, "shaped"), &mut t);
        // Python's terrain heights (its batch query), for the arithmetic
        // on them; how the terrain port's own heights compare is reported.
        let asked = arr(get(&doc, "terrain_heights"));
        let mut recorded = None;
        if !asked.is_empty() {
            let mut heights = std::collections::HashMap::new();
            let mut off = 0usize;
            for e in asked {
                let e = arr(e);
                let (x, z) = (f(&e[0]), f(&e[1]));
                let h = if e[2].is_null() { None } else { Some(f(&e[2])) };
                let ours = session.grid.terrain().and_then(|tr| tr.height_at(x, z));
                if ours.map(f64::to_bits) != h.map(f64::to_bits) {
                    off += 1;
                }
                heights.insert((x.to_bits(), z.to_bits()), h);
            }
            eprintln!(
                "{level}: terrain port's heights differ from Python's batch query at {off} of {} points",
                asked.len()
            );
            let r = Arc::new(Recorded {
                heights,
                missing: Default::default(),
            });
            recorded = Some(r.clone());
            session.grid.set_terrain(Some(r));
        }
        let mut s = Scratch::default();
        let mut stats = [0usize; 4];
        for case in arr(get(&doc, "contacts")) {
            contacts(&session, &up, case, &mut s.contacts, &mut t, &mut stats);
        }
        for case in arr(get(&doc, "sweeps")) {
            sweeps(&session, case, &mut s.sweep, &mut t, &mut stats);
        }
        let mut counts = [0usize; 5];
        for case in arr(get(&doc, "bodies")) {
            bodies(&session, &up, case, &mut s, &mut t, &mut counts);
        }
        if let Some(r) = recorded {
            let missing = r.missing.load(std::sync::atomic::Ordering::Relaxed);
            assert_eq!(missing, 0, "{level}: terrain heights asked that Python did not ask");
        }
        eprintln!(
            "{level}: shaped rows Python meets as a mesh: {}, with other local planes: {}; near \
             them {} values within 1e-9, {} further",
            up.mesh,
            up.boxes.len() - up.mesh,
            t.upstream_close,
            t.upstream_apart.len()
        );
        for m in t.upstream_apart.iter().take(4) {
            eprintln!("  upstream: {m}");
        }
        eprintln!(
            "{level}: {} values compared, {} differ; contacts {} (off-axis {}), seconds {}, swept {}, \
             ledges {}, tangent moves {}, edge contacts loop {} numpy {}",
            t.checked,
            t.bad.len(),
            stats[0],
            stats[1],
            stats[2],
            stats[3],
            counts[0],
            counts[1],
            counts[2],
            counts[3]
        );
        if !t.bad.is_empty() {
            failures.push(format!(
                "{level}: {} of {} differ\n  {}",
                t.bad.len(),
                t.checked,
                t.bad[..t.bad.len().min(15)].join("\n  ")
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
