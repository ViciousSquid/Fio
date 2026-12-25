//! Brush-record operations (`brush_geometry.py`'s brush-level API) on
//! `fio_json::Map` records, plus the geometry epoch and the solved-shape
//! cache.
//!
//! **Caching.** Python caches the solved shape on the brush dict
//! (`_geo_cache`, keyed by `geometry_signature`). Rust records are plain JSON
//! maps, so solving goes through a [`Solver`]: [`Solve`] solves every time,
//! [`GeoCache`] memoises by the *content* of the plane list (every key of
//! every plane, floats by bit pattern). A content key cannot go stale — an
//! edit that changes anything a face carries (texture, basis, offset)
//! changes the key — so no invalidation is needed for correctness, and it
//! is safe to share between threads. Edit functions solve directly (they
//! are rare); readers on hot paths take a `&dyn Solver`.
//!
//! The geometry *epoch* (`_geo_epoch`, a process-wide counter) is still kept
//! on the record exactly as Python keeps it, because `geometry_signature`
//! is part of the observable API (renderer cache keys).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use fio_json::{Map, Value};
use fio_math::DVec3;

use crate::convex::ConvexGeometry;
use crate::faces;
use crate::kernel::{dot, normalize, plane_nd};
use crate::patch;
use crate::planes::{
    box_planes, carry_plane_metadata, clip_planes, convex_hull_planes, plane_to_json,
    rotate_planes, scale_planes, translate_planes, MAX_BRUSH_EXTENT,
};
use crate::py::{get_some, num, pos_of, py_round, vec3, vval};

pub use crate::kernel::EPS;

/// `engine.level_validation.MAX_BRUSH_PLANES`.
pub const MAX_BRUSH_PLANES: usize = 256;

/// Runtime-only keys written onto brush records (stripped before save /
/// undo). `brush_geometry.GEO_RUNTIME_KEYS`.
pub const GEO_RUNTIME_KEYS: &[&str] = &[
    "_geo_cache",
    "_geo_cache_sig",
    "_geo_epoch",
    "_world_cache",
    "_collision_mode",
    "_mesh_triangles",
    "_mesh_bounds",
    "_mesh_planes",
    "_mesh_columns",
    "_mesh_columns_turned",
    "_mesh_arrays",
    "_triangle_bounds",
    "_turned_mesh",
    "_world_planes",
    "_ball_planes",
    "_curve_planes",
    "_collision_simple",
    "_passes",
    "_patch_mesh",
    "_box_shape",
    "_box_shape_sig",
];

// ---------------------------------------------------------------------------
// Solving and caching
// ---------------------------------------------------------------------------

/// Turns a plane list into a solved shape.
pub trait Solver: Sync {
    fn solve(&self, planes: &[Map]) -> Arc<ConvexGeometry>;

    /// [`Solver::solve`] of the plane records as they lie in a brush
    /// (`brush['geometry']['planes']`, read as [`planes_of`] reads them): the
    /// same shape, with no copy of the records made to ask for it.
    fn solve_stored(&self, planes: &[Value]) -> Arc<ConvexGeometry> {
        self.solve(&records_of(planes))
    }
}

/// The plane records of a stored list: a non-object entry reads as an empty
/// record, keeping indices aligned ([`planes_of`]).
fn records_of(planes: &[Value]) -> Vec<Map> {
    planes
        .iter()
        .map(|p| p.as_object().cloned().unwrap_or_default())
        .collect()
}

/// Whether `records` are what [`records_of`] makes of `stored`.
fn same_records(records: &[Map], stored: &[Value]) -> bool {
    records.len() == stored.len()
        && records
            .iter()
            .zip(stored)
            .all(|(r, v)| match v.as_object() {
                Some(m) => m == r,
                None => r.is_empty(),
            })
}

/// Keeps no cache but the shape its thread solved last: whoever makes several
/// things of one brush in a row (its mesh, its shadow caster, its outlines,
/// its bounds) has it solved once. A shape never changes once built, so the
/// one handed out again is the one a new solve would give.
#[derive(Clone, Copy, Debug, Default)]
pub struct Solve;

thread_local! {
    static LAST: std::cell::RefCell<Option<Arc<ConvexGeometry>>> =
        const { std::cell::RefCell::new(None) };
}

impl Solve {
    /// The shape solved last on this thread when `same` knows its planes for
    /// the ones asked of now, else `make`'s, which is then the last.
    fn last(
        same: impl Fn(&[Map]) -> bool,
        make: impl FnOnce() -> ConvexGeometry,
    ) -> Arc<ConvexGeometry> {
        LAST.with(|last| {
            let known = last.borrow().as_ref().filter(|s| same(&s.planes)).cloned();
            known.unwrap_or_else(|| {
                let shape = Arc::new(make());
                *last.borrow_mut() = Some(shape.clone());
                shape
            })
        })
    }
}

impl Solver for Solve {
    fn solve(&self, planes: &[Map]) -> Arc<ConvexGeometry> {
        Solve::last(|p| p == planes, || ConvexGeometry::from_planes(planes))
    }
    fn solve_stored(&self, planes: &[Value]) -> Arc<ConvexGeometry> {
        // (The shape keeps the records: the one copy there is.)
        Solve::last(
            |p| same_records(p, planes),
            || ConvexGeometry::new(records_of(planes)),
        )
    }
}

/// A content-keyed memo of solved shapes, shareable across threads.
#[derive(Debug)]
pub struct GeoCache {
    inner: Mutex<CacheInner>,
    capacity: usize,
}

#[derive(Debug, Default)]
struct CacheInner {
    /// By the hash of their planes. A shape keeps the records it was solved
    /// from ([`ConvexGeometry::planes`]): they are what it is found by.
    map: HashMap<u64, Vec<Arc<ConvexGeometry>>>,
    len: usize,
    hits: u64,
    misses: u64,
}

impl Default for GeoCache {
    fn default() -> Self {
        Self::with_capacity(16384)
    }
}

impl GeoCache {
    pub fn new() -> Self {
        Self::default()
    }
    /// A cache holding at most `capacity` shapes (cleared whole when full).
    pub fn with_capacity(capacity: usize) -> Self {
        GeoCache {
            inner: Mutex::new(CacheInner::default()),
            capacity: capacity.max(1),
        }
    }
    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().len
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// `(hits, misses)` so far.
    pub fn stats(&self) -> (u64, u64) {
        let g = self.inner.lock().unwrap();
        (g.hits, g.misses)
    }
    pub fn clear(&self) {
        let mut g = self.inner.lock().unwrap();
        g.map.clear();
        g.len = 0;
    }
}

impl GeoCache {
    /// The shape filed under `key` that `same` knows for its own.
    fn found(&self, key: u64, same: impl Fn(&[Map]) -> bool) -> Option<Arc<ConvexGeometry>> {
        let mut g = self.inner.lock().unwrap();
        let found = g
            .map
            .get(&key)
            .and_then(|b| b.iter().find(|s| same(&s.planes)))
            .cloned();
        g.hits += u64::from(found.is_some());
        found
    }

    /// `shape`, solved outside the lock, filed under `key`.
    fn keep(&self, key: u64, shape: ConvexGeometry) -> Arc<ConvexGeometry> {
        let shape = Arc::new(shape);
        let mut g = self.inner.lock().unwrap();
        g.misses += 1;
        if g.len >= self.capacity {
            g.map.clear();
            g.len = 0;
        }
        g.map.entry(key).or_default().push(shape.clone());
        g.len += 1;
        shape
    }
}

impl Solver for GeoCache {
    fn solve(&self, planes: &[Map]) -> Arc<ConvexGeometry> {
        let key = hash_planes(planes.iter().map(Some));
        match self.found(key, |p| p == planes) {
            Some(found) => found,
            None => self.keep(key, ConvexGeometry::from_planes(planes)),
        }
    }
    fn solve_stored(&self, planes: &[Value]) -> Arc<ConvexGeometry> {
        // A shape that is known is found by the records where they lie: no
        // copy of them is made but the one a new shape keeps.
        let key = hash_planes(planes.iter().map(Value::as_object));
        match self.found(key, |p| same_records(p, planes)) {
            Some(found) => found,
            None => self.keep(key, ConvexGeometry::new(records_of(planes))),
        }
    }
}

/// The hash of plane records; `None` is an empty one ([`records_of`]).
fn hash_planes<'a>(planes: impl ExactSizeIterator<Item = Option<&'a Map>>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    planes.len().hash(&mut h);
    for p in planes {
        match p {
            Some(p) => hash_map(p, &mut h),
            None => 0usize.hash(&mut h),
        }
    }
    h.finish()
}

fn hash_map(m: &Map, h: &mut impl Hasher) {
    m.len().hash(h);
    for (k, v) in m.iter() {
        k.hash(h);
        hash_value(v, h);
    }
}

fn hash_value(v: &Value, h: &mut impl Hasher) {
    match v {
        Value::Null => 0u8.hash(h),
        Value::Bool(b) => (1u8, *b).hash(h),
        Value::Int(i) => (2u8, *i).hash(h),
        Value::BigInt(s) => (3u8, s).hash(h),
        // Equal floats hash equal (-0.0 == 0.0); NaN never compares equal,
        // so it only costs a miss.
        Value::Float(f) => (4u8, if *f == 0.0 { 0 } else { f.to_bits() }).hash(h),
        Value::Str(s) => (5u8, s).hash(h),
        Value::Array(a) => {
            (6u8, a.len()).hash(h);
            for x in a {
                hash_value(x, h);
            }
        }
        Value::Object(m) => {
            7u8.hash(h);
            hash_map(m, h);
        }
    }
}

// ---------------------------------------------------------------------------
// Epoch and signature
// ---------------------------------------------------------------------------

static EPOCH: AtomicU64 = AtomicU64::new(1);

fn next_epoch() -> u64 {
    EPOCH.fetch_add(1, Ordering::Relaxed)
}

/// This brush's geometry epoch, assigned the first time it is asked.
pub fn brush_epoch(brush: &mut Map) -> u64 {
    if let Some(e) = brush.get("_geo_epoch").and_then(Value::as_i64) {
        return e as u64;
    }
    let e = next_epoch();
    brush.insert("_geo_epoch", Value::Int(e as i64));
    e
}

/// `geometry_signature(brush)`: the brush's epoch and its planes rounded
/// (`n` to 6 decimals, `d` to 4); `None` without geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct Signature {
    pub epoch: u64,
    pub planes: Vec<[f64; 4]>,
}

pub fn geometry_signature(brush: &mut Map) -> Option<Signature> {
    if !brush.get("geometry").is_some_and(Value::truthy) {
        return None;
    }
    let epoch = brush_epoch(brush);
    let planes = planes_of(brush)
        .iter()
        .map(|p| {
            let (n, d) = plane_nd(p);
            [
                py_round(n.x, 6),
                py_round(n.y, 6),
                py_round(n.z, 6),
                py_round(d, 4),
            ]
        })
        .collect();
    Some(Signature { epoch, planes })
}

/// `invalidate_geometry_cache(brush)` / `_invalidate`: a new epoch, and the
/// runtime cache keys Python keeps on the dict dropped.
pub fn invalidate_geometry_cache(brush: &mut Map) {
    brush.insert("_geo_epoch", Value::Int(next_epoch() as i64));
    for key in [
        "_geo_cache",
        "_geo_cache_sig",
        "_world_cache",
        "_box_shape",
        "_box_shape_sig",
        "_aabb_sig",
        "_aabb_box",
    ] {
        brush.remove(key);
    }
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

/// `brush_has_geometry(brush)`: a truthy `geometry` with a non-empty plane list.
pub fn brush_has_geometry(brush: &Map) -> bool {
    match brush.get("geometry") {
        Some(Value::Object(g)) => g.get("planes").is_some_and(Value::truthy),
        _ => false,
    }
}

/// `is_plain_aabb_brush`.
pub fn is_plain_aabb_brush(brush: &Map) -> bool {
    !brush_has_geometry(brush)
}

/// `_is_curve`: the brush carries a `patch` block.
pub fn is_curve(brush: &Map) -> bool {
    matches!(brush.get("patch"), Some(Value::Object(_)))
}

/// The plane records of `brush['geometry']['planes']` (a non-object entry
/// reads as an empty record, keeping indices aligned).
pub fn planes_of(brush: &Map) -> Vec<Map> {
    brush
        .get("geometry")
        .and_then(|g| g.get("planes"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|p| p.as_object().cloned().unwrap_or_default())
                .collect()
        })
        .unwrap_or_default()
}

/// Mutable access to `brush['geometry']['planes']`.
pub fn planes_mut(brush: &mut Map) -> Option<&mut Vec<Value>> {
    brush
        .get_mut("geometry")?
        .as_object_mut()?
        .get_mut("planes")?
        .as_array_mut()
}

fn set_planes(brush: &mut Map, planes: &[Map]) {
    let mut g = Map::new();
    g.insert(
        "planes",
        Value::Array(
            planes
                .iter()
                .map(|p| Value::Object(plane_to_json(p)))
                .collect(),
        ),
    );
    brush.insert("geometry", Value::Object(g));
}

/// `local_convex(brush)`: the shape of the stored planes (the brush's local
/// frame), or `None` without geometry.
pub fn local_convex(brush: &Map, solver: &dyn Solver) -> Option<Arc<ConvexGeometry>> {
    if !brush_has_geometry(brush) {
        return None;
    }
    let stored = brush
        .get("geometry")
        .and_then(|g| g.get("planes"))
        .and_then(Value::as_array);
    Some(solver.solve_stored(stored.map_or(&[], Vec::as_slice)))
}

/// `get_convex(brush)`: the shape in world space (local shape carried by `pos`).
pub fn get_convex(brush: &Map, solver: &dyn Solver) -> Option<Arc<ConvexGeometry>> {
    let local = local_convex(brush, solver)?;
    let pos = pos_of(brush);
    if pos.x != 0.0 || pos.y != 0.0 || pos.z != 0.0 {
        Some(Arc::new(local.translated(pos)))
    } else {
        Some(local)
    }
}

/// `get_shape(brush)`: [`get_convex`], or for a box the shape of its
/// `pos`/`size` (the record is not changed).
pub fn get_shape(brush: &Map, solver: &dyn Solver) -> Option<Arc<ConvexGeometry>> {
    if brush_has_geometry(brush) {
        return get_convex(brush, solver);
    }
    let pos = brush.get("pos").filter(|v| !v.is_null()).and_then(vec3)?;
    let size = brush.get("size").filter(|v| !v.is_null()).and_then(vec3)?;
    let planes = box_planes(
        pos,
        size,
        brush.get("textures").and_then(Value::as_object),
        brush.get("uv_scale").and_then(Value::as_object),
    );
    Some(solver.solve(&planes))
}

/// `brush_points(brush)`: corners of [`get_shape`] (empty when invalid).
pub fn brush_points(brush: &Map, solver: &dyn Solver) -> Vec<DVec3> {
    match get_shape(brush, solver) {
        Some(s) if s.is_valid() => s.verts().to_vec(),
        _ => Vec::new(),
    }
}

/// `plane_face_vertex_indices(brush, plane_index)`.
pub fn plane_face_vertex_indices(brush: &Map, plane_index: usize, solver: &dyn Solver) -> Vec<u32> {
    match get_shape(brush, solver) {
        Some(s) if s.is_valid() => s
            .faces()
            .find(|f| f.plane == plane_index)
            .map(|f| f.indices.to_vec())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// `iter_surface_faces(brush)`: the world shape and `(key, face index)` for
/// each surface face (a curve has one, keyed `"curve"`).
pub fn surface_faces(
    brush: &Map,
    solver: &dyn Solver,
) -> Option<(Arc<ConvexGeometry>, Vec<(String, usize)>)> {
    let convex = get_convex(brush, solver)?;
    let keys = if is_curve(brush) {
        if convex.face_count() > 0 {
            vec![("curve".to_string(), 0)]
        } else {
            Vec::new()
        }
    } else {
        convex.faces().map(|f| (f.key(), f.index)).collect()
    };
    Some((convex, keys))
}

/// `find_surface_face(brush, key)`.
pub fn find_surface_face(
    brush: &Map,
    key: &str,
    solver: &dyn Solver,
) -> Option<(Arc<ConvexGeometry>, usize)> {
    let (convex, keys) = surface_faces(brush, solver)?;
    let idx = keys.into_iter().find(|(k, _)| k == key)?.1;
    Some((convex, idx))
}

/// `face_plane_index(brush, key)`.
pub fn face_plane_index(brush: &Map, key: &str, solver: &dyn Solver) -> Option<usize> {
    let (convex, f) = find_surface_face(brush, key, solver)?;
    Some(convex.face(f).plane)
}

/// `is_axis_aligned_box(brush, eps)`.
pub fn is_axis_aligned_box(brush: &Map, eps: f64, solver: &dyn Solver) -> bool {
    let Some(convex) = get_convex(brush, solver) else {
        return true;
    };
    if convex.face_count() != 6 {
        return false;
    }
    let aligned = convex.mesh.face_normal.iter().all(|n| {
        (0..3).any(|a| {
            (n[a].abs() - 1.0).abs() < eps
                && n[(a + 1) % 3].abs() < eps
                && n[(a + 2) % 3].abs() < eps
        })
    });
    aligned
}

/// `face_uses_natural_scale(brush, face_tag, plane)`.
pub fn face_uses_natural_scale(brush: &Map, face_tag: Option<&str>, plane: Option<&Map>) -> bool {
    if let Some(tag) = face_tag.filter(|t| !t.is_empty()) {
        if let Some(Value::Object(flags)) = brush.get("uv_natural") {
            if flags.get(tag).is_some_and(Value::truthy) {
                return true;
            }
        }
        if let Some(Value::Object(textures)) = brush.get("textures") {
            if faces::is_tool_texture_value(textures.get(tag)) {
                return true;
            }
        }
    }
    if let Some(p) = plane {
        if p.get("uv_natural").is_some_and(Value::truthy)
            || faces::is_tool_texture_value(p.get("texture"))
        {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------
// Conversions
// ---------------------------------------------------------------------------

/// `_BOX_SIDE_BASIS`: the cube VAO's basis for the two X-facing sides.
fn box_side_basis(tag: &str) -> Option<([f64; 3], [f64; 3])> {
    match tag {
        "west" | "east" => Some(([0.0, 1.0, 0.0], [0.0, 0.0, -1.0])),
        _ => None,
    }
}

/// `box_face_planes(brush)`: the six world planes of a box, each with its
/// face's material record and the cube's basis where it differs.
pub fn box_face_planes(brush: &Map) -> Vec<Map> {
    let pos = brush.get("pos").and_then(vec3).unwrap_or(DVec3::ZERO);
    let size = brush
        .get("size")
        .and_then(vec3)
        .unwrap_or(DVec3::splat(64.0));
    let mut planes = box_planes(pos, size, None, None);
    for plane in &mut planes {
        let tag = plane
            .get("face")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if let Some((u, v)) = box_side_basis(&tag) {
            plane.insert("uv_u", vval(DVec3::from_array(u)));
            plane.insert("uv_v", vval(DVec3::from_array(v)));
        }
    }
    faces::tag_material_onto_planes(brush, &mut planes);
    planes
}

/// `box_to_geometry(brush)`: give a box its plane set (in its own frame,
/// centred on `pos`), its faces' material moved onto the planes. Idempotent.
pub fn box_to_geometry(brush: &mut Map) {
    if brush_has_geometry(brush) {
        return;
    }
    let pos = brush.get("pos").and_then(vec3).unwrap_or(DVec3::ZERO);
    let planes = translate_planes(&box_face_planes(brush), -pos);
    set_planes(brush, &planes);
    faces::drop_tag_copies(brush);
    invalidate_geometry_cache(brush);
}

/// `drop_geometry(brush)`: back to the box form, tagged faces' material
/// moved into the per-tag dicts. A curve keeps its planes.
pub fn drop_geometry(brush: &mut Map) {
    if !brush_has_geometry(brush) || is_curve(brush) {
        return;
    }
    faces::planes_onto_tags(brush);
    brush.remove("geometry");
    brush.remove("_geo_cache");
    brush.remove("_geo_cache_sig");
    invalidate_geometry_cache(brush);
}

/// `sync_brush_bounds(brush)`: `size` follows the local shape's extents.
pub fn sync_brush_bounds(brush: &mut Map) {
    if let Some(convex) = local_convex(brush, &Solve) {
        sync_size_from(brush, &convex);
    }
}

fn sync_size_from(brush: &mut Map, convex: &ConvexGeometry) {
    if !convex.is_valid() {
        return;
    }
    let sb = convex.shape_box();
    brush.insert(
        "size",
        vval(DVec3::new(sb[3] * 2.0, sb[4] * 2.0, sb[5] * 2.0)),
    );
}

/// `_commit_local_planes`: install a validated plane set given in the
/// brush's frame, re-centred on its bounds (`pos` moves by as much).
pub fn commit_local_planes(brush: &mut Map, planes: &[Map], trial: Option<ConvexGeometry>) -> bool {
    let trial = trial.unwrap_or_else(|| ConvexGeometry::from_planes(planes));
    if !trial.is_valid() {
        return false;
    }
    let ext = trial.extents();
    let max_ext = ext.x.max(ext.y).max(ext.z);
    if max_ext > MAX_BRUSH_EXTENT {
        return false;
    }
    let centre = trial.center();
    let max_c = centre.x.abs().max(centre.y.abs()).max(centre.z.abs());
    let recentred = max_c > 1e-9 * 1.0f64.max(max_ext);
    let planes = if recentred {
        let moved = translate_planes(planes, -centre);
        let pos = brush.get("pos").and_then(vec3).unwrap_or(DVec3::ZERO);
        brush.insert(
            "pos",
            vval(DVec3::new(
                pos.x + centre.x,
                pos.y + centre.y,
                pos.z + centre.z,
            )),
        );
        moved
    } else {
        planes.to_vec()
    };
    set_planes(brush, &planes);
    invalidate_geometry_cache(brush);
    if recentred {
        // What is drawn is the stored planes solved, as a reload solves them.
        let stored = ConvexGeometry::from_planes(&planes_of(brush));
        sync_size_from(brush, &stored);
    } else {
        sync_size_from(brush, &trial);
    }
    true
}

/// `_commit_world_planes`: [`commit_local_planes`] for a world-space set.
pub fn commit_world_planes(brush: &mut Map, planes: &[Map]) -> bool {
    let pos = brush.get("pos").and_then(vec3).unwrap_or(DVec3::ZERO);
    let local = translate_planes(planes, -pos);
    commit_local_planes(brush, &local, None)
}

// ---------------------------------------------------------------------------
// Edits
// ---------------------------------------------------------------------------

/// `clip_brush(brush, clip_normal, clip_d, keep_positive, texture, uv_scale)`:
/// cut with a world plane. `true` only when the plane really cut the brush.
pub fn clip_brush(
    brush: &mut Map,
    clip_normal: DVec3,
    clip_d: f64,
    keep_positive: bool,
    texture: Option<Value>,
    uv_scale: Option<Value>,
) -> bool {
    if is_curve(brush) {
        return false;
    }
    box_to_geometry(brush);
    let existing = planes_of(brush);
    if existing.len() >= MAX_BRUSH_PLANES {
        return false;
    }
    let n = normalize(clip_normal);
    let pos = brush.get("pos").and_then(vec3).unwrap_or(DVec3::ZERO);
    let local_d = clip_d - dot(n, pos);
    let new_planes = clip_planes(
        &existing,
        n,
        local_d,
        keep_positive,
        texture,
        uv_scale,
        None,
    );
    if new_planes.len() == existing.len() {
        return false;
    }
    let trial = ConvexGeometry::from_planes(&new_planes);
    if !trial.is_valid() {
        return false;
    }
    let cut = new_planes.len() - 1;
    if !trial.faces().any(|f| f.plane == cut) {
        return false;
    }
    commit_local_planes(brush, &new_planes, Some(trial))
}

/// `translate_brush(brush, delta)`: a placement change (`pos` only). `false`
/// for a box.
pub fn translate_brush(brush: &mut Map, delta: DVec3) -> bool {
    if !brush_has_geometry(brush) {
        return false;
    }
    let pos = brush.get("pos").and_then(vec3).unwrap_or(DVec3::ZERO);
    brush.insert("pos", vval(pos + delta));
    true
}

/// `fit_brush_to_bounds(brush, new_lo, new_hi)`: stretch the shape so its
/// world AABB becomes the given box. `false` for a box brush.
pub fn fit_brush_to_bounds(brush: &mut Map, new_lo: DVec3, new_hi: DVec3) -> bool {
    if !brush_has_geometry(brush) {
        return false;
    }
    if is_curve(brush) {
        return patch::fit_to_bounds(brush, new_lo, new_hi);
    }
    let Some(convex) = get_convex(brush, &Solve) else {
        return false;
    };
    if !convex.is_valid() {
        return false;
    }
    let (old_lo, old_hi) = convex.bounds();
    let old_ext = old_hi - old_lo;
    let mut s = DVec3::ONE;
    let mut t = DVec3::ZERO;
    for i in 0..3 {
        if old_ext[i].abs() > 1e-9 {
            s[i] = (new_hi[i] - new_lo[i]) / old_ext[i];
        }
        if s[i].abs() < 1e-9 {
            s[i] = 1e-9;
        }
        t[i] = new_lo[i] - s[i] * old_lo[i];
    }
    let new_planes = scale_planes(&convex.planes, s, t);
    let trial = ConvexGeometry::from_planes(&new_planes);
    if !trial.is_valid() {
        return false;
    }
    commit_world_planes(brush, &new_planes)
}

/// `rotate_brush(brush, angle_deg, axis, pivot)`: turn about `pivot` (its
/// `pos` by default); a box becomes angled; a curve's points turn.
pub fn rotate_brush(brush: &mut Map, angle_deg: f64, axis: DVec3, pivot: Option<DVec3>) -> bool {
    if is_curve(brush) {
        return patch::rotate(brush, angle_deg, axis, pivot);
    }
    box_to_geometry(brush);
    let pos = brush.get("pos").and_then(vec3).unwrap_or(DVec3::ZERO);
    let pivot = pivot.unwrap_or(pos);
    let local_pivot = pivot - pos;
    let new_planes = rotate_planes(&planes_of(brush), angle_deg, axis, local_pivot);
    let trial = ConvexGeometry::from_planes(&new_planes);
    if !trial.is_valid() {
        return false;
    }
    commit_local_planes(brush, &new_planes, Some(trial))
}

/// `build_collision_mesh(brush)`: mark an angled brush for mesh collision.
///
/// Python stores the triangles and planes on the dict; here the record only
/// gets `_collision_mode = 'mesh'` and `_mesh_bounds = [[lo], [hi]]` (what
/// placement reads), and the shape's collision data is returned.
pub fn build_collision_mesh(brush: &mut Map, solver: &dyn Solver) -> Option<Arc<ConvexGeometry>> {
    let convex = get_convex(brush, solver)?;
    if !convex.is_valid() {
        return None;
    }
    let (lo, hi) = convex.collision_bounds();
    brush.insert("_collision_mode", Value::Str("mesh".into()));
    brush.insert("_mesh_bounds", Value::Array(vec![vval(lo), vval(hi)]));
    brush.remove("_aabb_sig");
    brush.remove("_aabb_box");
    Some(convex)
}

/// `rebuild_brush_from_points(brush, points)`: the hull of world `points`,
/// the current faces' material carried across. A curve takes them as its
/// control points.
pub fn rebuild_brush_from_points(brush: &mut Map, points: &[DVec3]) -> bool {
    if is_curve(brush) {
        let Some(g) = brush
            .get("patch")
            .and_then(Value::as_object)
            .and_then(patch::grid)
        else {
            return false;
        };
        if points.len() != g.width * g.height {
            return false;
        }
        return patch::set_world_points(brush, points);
    }
    let mut planes = convex_hull_planes(points, EPS);
    if planes.is_empty() {
        return false;
    }
    let mut old: Vec<Map> = planes_of(brush);
    let was_box = old.is_empty();
    if was_box {
        old = box_face_planes(brush).iter().map(plane_to_json).collect();
    }
    carry_plane_metadata(&mut planes, &old);
    if !commit_world_planes(brush, &planes) {
        return false;
    }
    if was_box {
        faces::drop_tag_copies(brush);
    }
    true
}

/// `offset_brush_planes(brush, {index: new_d})`: slide whole face planes.
pub fn offset_brush_planes(brush: &mut Map, offsets: &[(usize, f64)]) -> bool {
    if offsets.is_empty() || is_curve(brush) {
        return false;
    }
    box_to_geometry(brush);
    let mut planes = planes_of(brush);
    let mut changed = false;
    for &(idx, new_d) in offsets {
        if idx < planes.len() {
            let d = planes[idx].get("d").and_then(num).unwrap_or(0.0);
            if (d - new_d).abs() > 1e-9 {
                changed = true;
            }
            planes[idx].insert("d", Value::Float(new_d));
        }
    }
    if !changed {
        return false;
    }
    commit_local_planes(brush, &planes, None)
}

/// A plane's `texture` value, for callers that only want text.
pub fn plane_texture(p: &Map) -> Option<&str> {
    get_some(p, "texture").and_then(Value::as_str)
}
