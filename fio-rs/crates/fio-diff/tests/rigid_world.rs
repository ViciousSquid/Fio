//! The world side of Soma's rigid-body contacts, against the Python
//! reference, function by function.
//!
//! `diff/python/emit_rigid_world_fixtures.py` calls, on the grid a Play
//! session gives Soma, `engine/physics/rigid.py`'s `world_contacts` (plain,
//! with centres, with sides and centres before; through boxes, shaped
//! columns -- angled brushes baked to Mesh collision among them --, curves
//! and terrain), `sweep`, `_world_ledges`, `_world_edges` (its loop and its
//! NumPy path), `_tangent` and `_seconds`, and records NumPy's small sums
//! (`numerics`); also the baked brushes' columns (`engine/mesh_columns.py`),
//! the terrain's batch height query (NumPy `float32`, `get_heights_at_safe`)
//! for the map's terrain and variants of its record, and Mesh bodies
//! meeting others (`_pair_contacts` with `meshes`, `_mesh_meet`,
//! `Soma._standing_meshes`). The grid, its terrain and curves are the Play
//! session's own (`PlaySession::start_in`). Discrete outcomes, contact order
//! and positions remain exact. Only backend-sensitive numeric outputs have
//! narrow bounds: terrain heights allow two `float32` ULPs (NumPy SIMD power
//! kernels); contacts identified as terrain contacts allow 3 ppm depth and
//! 4.5e-6 normal differences from terrain interpolation; mesh normals/depths
//! allow sub-`1e-14` rounding differences; and world planes allow a few
//! `float64` ULPs (OpenBLAS reductions).

use std::sync::Arc;

use fio_diff::{load_world, workspace_root};
use fio_geometry::placement::Frame;
use fio_json::Value;
use fio_physics::grid::world_plane;
use fio_physics::mesh_columns::MeshColumns;
use fio_physics::num::py_hypot;
use fio_physics::rigid::bodies::{Contacts, MeshBodies, MeshModel};
use fio_physics::rigid::edges::{world_edges, WorldEdges};
use fio_physics::rigid::ledges::{world_ledges, WorldLedges};
use fio_physics::rigid::pairs::{mesh_meet, pair_contacts_meshed, MeshMeet, PairScratch};
use fio_physics::rigid::qmat;
use fio_physics::rigid::sweep::{sweep, Sweep};
use fio_physics::rigid::tangent::{tangent, Tangent};
use fio_physics::rigid::world::{
    dot_np, mat_t_vec, mat_vec_np, norm_rows, slope_normal, world_contacts_with, Query,
    WorldContacts,
};
use fio_physics::rigid::Mat3;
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
#[derive(Default)]
struct Tally {
    checked: usize,
    bad: Vec<String>,
}

fn ordered_f32(v: f32) -> u32 {
    let bits = v.to_bits();
    if bits & 0x8000_0000 != 0 {
        !bits
    } else {
        bits | 0x8000_0000
    }
}

fn within_f32_ulps(got: f64, want: f64, max_ulps: u32) -> bool {
    let (got, want) = (got as f32, want as f32);
    if got.is_nan() || want.is_nan() {
        return got.is_nan() && want.is_nan();
    }
    if got == want {
        return true;
    }
    if !got.is_finite() || !want.is_finite() {
        return false;
    }
    ordered_f32(got).abs_diff(ordered_f32(want)) <= max_ulps
}

impl Tally {
    fn eq(&mut self, what: &str, got: f64, want: f64) {
        self.checked += 1;
        if got.to_bits() != want.to_bits() {
            self.bad
                .push(format!("{what}: rust {got:?} python {want:?}"));
        }
    }
    /// NumPy's float32 power kernel may differ from the Rust emulation by up to
    /// two representable results. Use this only for terrain batch heights.
    fn eq_f32_ulp_nan(&mut self, what: &str, got: f64, want: &Value) {
        self.checked += 1;
        let same = if want.is_null() {
            got.is_nan()
        } else {
            within_f32_ulps(got, f(want), 2)
        };
        if !same {
            self.bad.push(format!(
                "{what}: rust {got:?} python {want:?} (more than 1 f32 ULP)"
            ));
        }
    }
    /// OpenBLAS/NumPy matrix reductions can change the final few f64 bits.
    /// These bounds are intentionally separate for normals, depths and planes.
    fn eq_backend_normal(&mut self, what: &str, got: f64, want: f64) {
        self.eq_bounded(what, got, want, 7.5e-16, 2.0e-15);
    }
    fn eq_backend_depth(&mut self, what: &str, got: f64, want: f64) {
        self.eq_bounded(what, got, want, 1.0e-14, 2.0e-15);
    }
    /// Terrain interpolation is float32 in Python and Rust. Its tiny height
    /// differences propagate through slope normals into contact depth.
    fn eq_terrain_contact_depth(&mut self, what: &str, got: f64, want: f64) {
        self.eq_bounded(what, got, want, 1.0e-7, 3.0e-6);
    }
    fn eq3_terrain_contact_normal(&mut self, what: &str, got: [f64; 3], want: [f64; 3]) {
        for k in 0..3 {
            self.eq_bounded(&format!("{what}[{k}]"), got[k], want[k], 4.5e-6, 0.0);
        }
    }
    fn eq_backend_plane(&mut self, what: &str, got: f64, want: f64) {
        self.eq_bounded(what, got, want, 1.0e-14, 8.0e-16);
    }
    fn eq_bounded(&mut self, what: &str, got: f64, want: f64, abs: f64, rel: f64) {
        self.checked += 1;
        let tolerance = abs + rel * got.abs().max(want.abs());
        if got.to_bits() != want.to_bits()
            && !(got.is_finite() && want.is_finite() && (got - want).abs() <= tolerance)
        {
            self.bad.push(format!(
                "{what}: rust {got:?} python {want:?} (tolerance {tolerance:?})"
            ));
        }
    }
    fn eq3_backend_normal(&mut self, what: &str, got: [f64; 3], want: [f64; 3]) {
        for k in 0..3 {
            self.eq_backend_normal(&format!("{what}[{k}]"), got[k], want[k]);
        }
    }
    fn eq3(&mut self, what: &str, got: [f64; 3], want: [f64; 3]) {
        for k in 0..3 {
            self.eq(&format!("{what}[{k}]"), got[k], want[k]);
        }
    }
    /// A float Python wrote as `null` for NaN.
    fn eq_nan(&mut self, what: &str, got: f64, want: &Value) {
        self.checked += 1;
        let same = if want.is_null() {
            got.is_nan()
        } else {
            got.to_bits() == f(want).to_bits()
        };
        if !same {
            self.bad
                .push(format!("{what}: rust {got:?} python {want:?}"));
        }
    }
    fn same<T: PartialEq + std::fmt::Debug>(&mut self, what: &str, got: T, want: T) {
        self.checked += 1;
        if got != want {
            self.bad
                .push(format!("{what}: rust {got:?} python {want:?}"));
        }
    }
}

/// The shaped rows: the Rust grid's local planes and frame against
/// Python's, and `_world_planes` (BLAS-rounded), to the bit. A row Python
/// baked to Mesh collision at Play start must be baked here too, and its
/// columns (`SpatialGrid.columns` through `mesh_columns.column`) the same.
/// Returns how many rows were baked.

/// True only when this exact result was emitted by the terrain branch of
/// `world_contacts_with`. That branch uses these same two samples, step and
/// operation order; a box, shaped brush or curve contact cannot opt into the
/// terrain-specific numerical allowance.
fn is_terrain_contact(
    session: &PlaySession,
    point: [f64; 3],
    depth: f64,
    normal: [f64; 3],
) -> bool {
    let Some(terrain) = session.grid.terrain() else {
        return false;
    };
    let at = |x: f64, z: f64| terrain.height_in_batch(x, z);
    let height = at(point[0], point[2]);
    if !height.is_finite() || point[1] >= height {
        return false;
    }
    let step = 2.0;
    let terrain_normal = slope_normal(
        height,
        at(point[0] + step, point[2]),
        at(point[0], point[2] + step),
        step,
    );
    let terrain_depth = (height - point[1]) * terrain_normal[1];
    depth.to_bits() == terrain_depth.to_bits()
        && normal
            .iter()
            .zip(terrain_normal)
            .all(|(got, want)| got.to_bits() == want.to_bits())
}

fn shaped_rows(session: &PlaySession, doc: &Value, t: &mut Tally) -> usize {
    let grid = &session.grid;
    let mut baked = 0;
    for row in arr(doc) {
        let (lo, hi) = (vec3(get(row, "lo")), vec3(get(row, "hi")));
        let r = (0..grid.len() as u32).find(|&r| {
            let b = grid.row_bounds(r);
            [b[0], b[1], b[2]] == lo && [b[3], b[4], b[5]] == hi
        });
        let Some(r) = r else {
            t.same(&format!("shaped row at {lo:?}..{hi:?}"), "missing", "filed");
            continue;
        };
        let mesh = get(row, "mesh").as_bool().unwrap();
        t.same(
            &format!("row at {lo:?} baked to Mesh collision"),
            grid.row_baked(r),
            mesh,
        );
        if mesh {
            baked += 1;
            let c = get(row, "columns");
            let (x, z) = (floats(get(c, "x")), floats(get(c, "z")));
            let (bottom, top) = (arr(get(c, "bottom")), arr(get(c, "top")));
            for k in 0..x.len() {
                let (b, tp) = grid.column(r, x[k], z[k]);
                t.eq_nan(
                    &format!("baked bottom at {}, {}", x[k], z[k]),
                    b,
                    &bottom[k],
                );
                t.eq_nan(&format!("baked top at {}, {}", x[k], z[k]), tp, &top[k]);
            }
            continue;
        }
        let Some(shape) = grid.row_shape(r) else {
            t.same(&format!("row at {lo:?} shape"), "none", "planes");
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
        t.same(&format!("row at {lo:?} local planes and frame"), same, true);
        let world: Vec<Vec<f64>> = arr(get(row, "world")).iter().map(floats).collect();
        let ours = fio_physics::grid::world_planes(shape);
        for (a, b) in ours.iter().zip(&world) {
            for k in 0..4 {
                t.eq_backend_plane("_world_planes", a[k], b[k]);
            }
        }
    }
    baked
}

/// The Play session: its grid holds what Python's Soma grid holds (the
/// angled brushes baked, the terrain, the solid curves' meshes).
fn session_for(level: &str) -> PlaySession {
    fio_sim::terrain::stack::open_edges();
    let root = workspace_root();
    let mut world = load_world(&root.join("..").join(level)).unwrap();
    PlaySession::start_in(&mut world, &root.join("..")).unwrap()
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
                t.eq_backend_plane(&format!("_world_planes k={}", local.len()), got[k], w[k]);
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
            ..Query::default()
        },
        out,
    );
    let depth = floats(get(case, "depth"));
    let normal = vecs(get(case, "normal"));
    for k in 0..points.len() {
        let what = format!("{mode} contact {k} at {:?}", points[k]);
        if is_terrain_contact(session, points[k], out.depth[k], out.normal[k]) {
            t.eq_terrain_contact_depth(&format!("{what} depth"), out.depth[k], depth[k]);
            t.eq3_terrain_contact_normal(&format!("{what} normal"), out.normal[k], normal[k]);
        } else {
            t.eq(&format!("{what} depth"), out.depth[k], depth[k]);
            t.eq3(&format!("{what} normal"), out.normal[k], normal[k]);
        }
        if depth[k] > 0.0 {
            stats[0] += 1;
            let n = normal[k];
            let axis = n.iter().filter(|c| **c == 0.0).count() == 2;
            if !axis {
                stats[1] += 1;
            }
        }
    }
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
}

fn sweeps(
    session: &PlaySession,
    case: &Value,
    out: &mut Sweep,
    t: &mut Tally,
    stats: &mut [usize; 4],
) {
    let points = vecs(get(case, "points"));
    let before = vecs(get(case, "before"));
    let seam = f(get(case, "seam"));
    sweep(&session.grid, &points, &before, seam, out);
    let times = floats(get(case, "times"));
    for k in 0..points.len() {
        t.eq(
            &format!("sweep seam {seam} {k} {:?} from {:?}", points[k], before[k]),
            out.times[k],
            times[k],
        );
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
            ..Query::default()
        },
        &mut s.contacts,
    );
    for k in 0..world.len() {
        if is_terrain_contact(session, world[k], s.contacts.depth[k], s.contacts.normal[k]) {
            t.eq_terrain_contact_depth("body terrain depth", s.contacts.depth[k], depth[k]);
            t.eq3_terrain_contact_normal("body terrain normal", s.contacts.normal[k], normal[k]);
        } else {
            t.eq("body depth", s.contacts.depth[k], depth[k]);
            t.eq3("body normal", s.contacts.normal[k], normal[k]);
        }
    }
    t.same("body second", &s.contacts.second, &idx(get(case, "second")));

    // _world_ledges.
    world_ledges(
        &session.grid,
        &kind,
        &x,
        &owner,
        &world,
        &before,
        &depth,
        &normal,
        &mut s.ledges,
    );
    match opt(case, "ledge") {
        None => t.same("ledges (none)", s.ledges.body.len(), 0),
        Some(l) => {
            let l = arr(l);
            let body = idx(&l[0]);
            t.same("ledge bodies", &s.ledges.body, &body);
            if s.ledges.body == body {
                let (p, n, d) = (vecs(&l[1]), vecs(&l[2]), floats(&l[3]));
                for i in 0..body.len() {
                    t.eq3("ledge point", s.ledges.point[i], p[i]);
                    t.eq3("ledge normal", s.ledges.normal[i], n[i]);
                    t.eq("ledge depth", s.ledges.depth[i], d[i]);
                }
                counts[0] += body.len();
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
        t.eq3("tangent point", s.tangent.point[i], tp[i]);
        t.eq("tangent depth", s.tangent.depth[i], td[i]);
        if tp[i] != world[hit[i]] {
            counts[1] += 1;
        }
    }
    t.same("tangent keep", &s.tangent.keep, &tk);

    // _world_edges, one body at a time and all together.
    for e in arr(get(case, "edges")) {
        let bodies_in = idx(get(e, "bodies_in"));
        let small = get(e, "small").as_bool().unwrap();
        world_edges(
            &session.grid,
            &kind,
            &half,
            &x,
            &rotation,
            &bodies_in,
            &mut s.edges,
        );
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
                        t.eq3(&format!("edge point ({path})"), s.edges.point[i], p[i]);
                        t.eq3(&format!("edge normal ({path})"), s.edges.normal[i], n[i]);
                        t.eq(&format!("edge depth ({path})"), s.edges.depth[i], d[i]);
                    }
                    counts[if small { 2 } else { 3 }] += body.len();
                }
            }
        }
    }
}

/// The terrain's batch query (`get_heights_at_safe`): the session's terrain
/// and terrains built from variants of its record.
fn terrain_batch(session: &PlaySession, doc: &Value, t: &mut Tally) -> usize {
    let mut n = 0;
    for v in arr(doc) {
        let name = get(v, "name").as_str().unwrap();
        let built;
        let terrain = if name == "session" {
            session.terrain.as_deref().expect("the session's terrain")
        } else {
            built = fio_sim::terrain::TerrainSet::single(
                fio_sim::terrain::Terrain::from_dict(get(v, "record").as_object().unwrap())
                    .expect("a terrain from the record"),
            );
            &built
        };
        let (x, z) = (floats(get(v, "x")), floats(get(v, "z")));
        let h = arr(get(v, "heights"));
        for k in 0..x.len() {
            let what = format!("terrain {name} at {}, {}", x[k], z[k]);
            t.eq_f32_ulp_nan(&what, terrain.height_in_batch(x[k], z[k]), &h[k]);
        }
        n += x.len();
    }
    n
}

fn u32s(v: &Value) -> Vec<u32> {
    idx(v).iter().map(|&i| i as u32).collect()
}

/// Bodies meeting Mesh bodies: which stand (`Soma._standing_meshes`),
/// `_pair_contacts` with `meshes`, `_mesh_meet`. Returns `(contacts,
/// standing, met)`.
fn mesh_pairs(doc: &Value, t: &mut Tally) -> [usize; 3] {
    let mut counts = [0usize; 3];
    let mut s = PairScratch::default();
    let mut c = Contacts::default();
    let mut meet = MeshMeet::default();
    for (ci, case) in arr(doc).iter().enumerate() {
        let kind: Vec<u8> = idx(get(case, "kind")).iter().map(|&k| k as u8).collect();
        let half = vecs(get(case, "half"));
        let x = vecs(get(case, "x"));
        let quat: Vec<[f64; 4]> = arr(get(case, "quat"))
            .iter()
            .map(|q| {
                let a = floats(q);
                [a[0], a[1], a[2], a[3]]
            })
            .collect();
        let rotation = mats(get(case, "rotation"));
        for (i, q) in quat.iter().enumerate() {
            let m = qmat(*q);
            for r in 0..3 {
                t.eq3(&format!("case {ci} qmat {i} row {r}"), m[r], rotation[i][r]);
            }
        }
        let mut meshes = MeshBodies {
            model: vec![None; x.len()],
            standing: Vec::new(),
        };
        for m in arr(get(case, "models")) {
            let tris: Vec<[[f64; 3]; 3]> = arr(get(m, "triangles"))
                .iter()
                .map(|tr| {
                    let v = vecs(tr);
                    [v[0], v[1], v[2]]
                })
                .collect();
            let p = floats(get(m, "placed"));
            meshes.model[f(get(m, "row")) as usize] = Some(Arc::new(MeshModel {
                mesh: Arc::new(MeshColumns::prepare(tris.iter()).expect("a model")),
                centre: vec3(get(m, "centre")),
                placed: [[p[0], p[1], p[2]], [p[3], p[4], p[5]], [p[6], p[7], p[8]]],
            }));
        }
        let any = meshes.stand(&kind, &quat);
        let standing: Vec<usize> = (0..x.len()).filter(|&i| meshes.standing[i]).collect();
        let want = idx(get(case, "standing"));
        t.same(&format!("case {ci} standing"), &standing, &want);
        t.same(&format!("case {ci} any standing"), any, !want.is_empty());
        counts[1] += standing.len();
        let (owner, world) = (u32s(get(case, "owner")), vecs(get(case, "world")));
        let (a, b) = (u32s(get(case, "a")), u32s(get(case, "b")));
        c.clear();
        pair_contacts_meshed(
            &kind,
            &half,
            &x,
            &rotation,
            &owner,
            &world,
            &a,
            &b,
            any.then_some(&meshes),
            &mut s,
            &mut c,
        );
        let w = arr(get(case, "contacts"));
        let cb = u32s(&w[0]);
        let co: Vec<i32> = idx(&w[1]).iter().map(|&i| i as i32).collect();
        let (cp, cn, cd) = (vecs(&w[2]), vecs(&w[3]), floats(&w[4]));
        t.same(&format!("case {ci} pair contact bodies"), &c.body, &cb);
        t.same(&format!("case {ci} pair contact others"), &c.other, &co);
        if c.body == cb && c.other == co {
            for k in 0..cb.len() {
                t.eq3(&format!("case {ci} pair point {k}"), c.point[k], cp[k]);
                t.eq3_backend_normal(&format!("case {ci} pair normal {k}"), c.normal[k], cn[k]);
                t.eq_backend_depth(&format!("case {ci} pair depth {k}"), c.depth[k], cd[k]);
            }
        }
        counts[0] += cb.len();
        if let Some(m) = opt(case, "meet") {
            let (mo, mp) = (u32s(get(m, "owner")), vecs(get(m, "points")));
            mesh_meet(&meshes, &x, &rotation, &mo, &mp, &mut meet);
            let inside: Vec<bool> = arr(get(m, "inside"))
                .iter()
                .map(|v| v.as_bool().unwrap())
                .collect();
            t.same(
                &format!("case {ci} _mesh_meet inside"),
                &meet.inside,
                &inside,
            );
            let (d, n) = (floats(get(m, "depth")), vecs(get(m, "normal")));
            for k in 0..mp.len() {
                t.eq_backend_depth(
                    &format!("case {ci} _mesh_meet depth {k}"),
                    meet.depth[k],
                    d[k],
                );
                t.eq3_backend_normal(
                    &format!("case {ci} _mesh_meet normal {k}"),
                    meet.normal[k],
                    n[k],
                );
            }
            counts[2] += inside.iter().filter(|v| **v).count();
        }
    }
    counts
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
        let session = session_for(&level);
        let mut t = Tally::default();
        numerics(get(&doc, "numerics"), &mut t);
        let baked = shaped_rows(&session, get(&doc, "shaped"), &mut t);
        // Every height world_contacts asked of Python's terrain: the
        // session's terrain, on the grid, answers the same batch query.
        let asked = arr(get(&doc, "terrain_heights"));
        if !asked.is_empty() {
            let terrain = session
                .grid
                .terrain()
                .expect("the grid has the session's terrain");
            for e in asked {
                let e = arr(e);
                let (x, z) = (f(&e[0]), f(&e[1]));
                t.eq_f32_ulp_nan(
                    &format!("terrain height asked at {x}, {z}"),
                    terrain.height_in_batch(x, z),
                    &e[2],
                );
            }
        }
        let batch = terrain_batch(&session, get(&doc, "terrain_batch"), &mut t);
        let meshed = mesh_pairs(get(&doc, "mesh_pairs"), &mut t);
        let mut s = Scratch::default();
        let mut stats = [0usize; 4];
        for case in arr(get(&doc, "contacts")) {
            contacts(&session, case, &mut s.contacts, &mut t, &mut stats);
        }
        for case in arr(get(&doc, "sweeps")) {
            sweeps(&session, case, &mut s.sweep, &mut t, &mut stats);
        }
        let mut counts = [0usize; 5];
        for case in arr(get(&doc, "bodies")) {
            bodies(&session, case, &mut s, &mut t, &mut counts);
        }
        eprintln!(
            "{level}: baked rows {baked}, terrain heights asked {}, terrain batch points {batch}, \
             Mesh pair contacts {} (standing {}, points met {})",
            asked.len(),
            meshed[0],
            meshed[1],
            meshed[2]
        );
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
