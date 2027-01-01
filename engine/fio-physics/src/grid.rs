//! The collision spatial grid (`engine/spatial_grid.py`'s `SpatialGrid`).
//!
//! Every query that asks "what solid is here?" -- player movement, monster
//! AI, line of sight, line of sound, rigid bodies -- asks this grid.
//!
//! # Layout
//!
//! The grid owns packed **rows**, one per filed solid brush, in the world's
//! authored order, keyed by the brush's [`Handle`]:
//!
//! * `bounds` -- `world_bounds` (`f64`), what the AI and batched queries
//!   read (`_CellRows.lo/hi`, `_BoxRows`);
//! * `aabb` -- `brush_aabb_bounds`, the **`f32`-rounded** box the player's
//!   passes and line of sight compare against (PyGLM arithmetic);
//! * `shape` -- the true convex shape (planes in its own frame + the frame)
//!   for an angled brush or a turning mover, `None` for a box;
//! * `kind`, `passes`, `live` -- classification bits.
//!
//! Cells (`(cx, cz)` -> rows, in filing order) follow `fio_world::spatial`'s
//! 512-unit convention. A mover or door is filed for its whole travel and
//! its row is re-derived from the [`MoverRuntime`] when its generation
//! changes; one that has left its filed box is *off range* and every query
//! adds it, as in Python.
//!
//! # Staying current
//!
//! Python's player re-reads `hidden`, `disabled`, `is_water`, ... from each
//! brush dict every tick "because any script can write them". In Rust every
//! such write goes through `World::set_brush_field`, which journals the row;
//! [`SpatialGrid::sync`] drains the journal and re-derives exactly the rows
//! that changed, so the grid's columns cannot go stale and no query reads a
//! record. Flag changes refresh the row's live bits (Python's per-tick
//! predicates). They do not refile it, but for a brush hidden or shown by
//! the map (an I/O Hide, not the streaming's parking): that repopulates when
//! the tick ends (Python's `mark_collision_dirty`). A placement or shape
//! change, or a brush added or removed, repopulates at once (Python's
//! `authored_generation` path). A thing that comes or goes does nothing.
//!
//! # Not ported
//!
//! The NumPy dense line-of-sight narrow phase (`_los_dense`) and the
//! vector/loop switch points (`PAIRS_VECTOR_FROM`, `BOX_PAIRS_VECTOR_FROM`)
//! are dispatch-cost optimisations whose answers equal the scalar paths;
//! only the scalar paths exist here. Parked ("asleep") movers are answered
//! by the [`MoverRuntime`], which always knows where a brush is. Solid
//! scenery models' proxies are rows after the brushes
//! ([`SpatialGrid::set_scenery`], handles from [`SCENERY_SLOT`]), carried
//! and turning ones among the movers; the solid curves' are rows between
//! the two ([`SpatialGrid::set_curves`]). A row of triangles
//! ([`kind::PROXY`]) answers sight, monsters and rays down by its box and
//! physics by its columns (a curve's: triangle by triangle), as Python's
//! does; the player meets those triangles in the `MeshWorld`, so its row
//! never blocks the player. Solid angled brushes baked to Mesh collision at Play start are world brushes and are
//! ported ([`SpatialGrid::bake_angled`]).

pub mod along;
mod ray;
mod refile;

use fio_world::fasthash::{FastMap as HashMap, FastSet as HashSet};
use std::sync::Arc;

use fio_geometry::brush::{local_convex, Solver};
use fio_geometry::convex::ConvexGeometry;
use fio_geometry::kinds::{self, PASS_MONSTERS, PASS_PLAYER, PASS_PROPS, PASS_SHOTS};
use fio_geometry::placement::{
    self, authored_box, rotation_matrix, turned_half, Bounds, CentreHalf, Frame, Runtime,
};
use fio_json::{Map, Value};
use fio_math::{DVec3, Vec3};
use fio_world::journal::{Cursor, Drained, MOVED, SHAPE, VISIBILITY};
use fio_world::spatial::{self, cell_of_point, cell_range, filed_in, Cell, CellIndex, CELL_SIZE};
use fio_world::{Handle, World};

use crate::classify::{self, Filing};
use crate::grid_prep::{BrushPrep, Data};
use crate::inputs::{MoverRuntime, Terrain};
use crate::mesh_columns::MeshColumns;
use crate::num::{floor_i, glm_length, rd, vdiv};
use crate::travel::{travel_range, Travel};

/// The most cells one mover's or door's travel is filed under.
pub const MAX_TRAVEL_CELLS: i64 = 1 << 16;
/// The most cells one brush that does not move is filed under.
pub const MAX_STATIC_CELLS: i64 = 1 << 19;
/// The most cells one `box_pairs` box is walked cell by cell.
pub const MAX_WALK_CELLS: f64 = 64.0;
/// A plane this close to vertical bounds a column's sides, not its ends.
const UPRIGHT: f64 = 1e-6;

/// Row classification bits.
pub mod kind {
    /// A mover or door (filed for its travel, read where it is now).
    pub const MOVING: u8 = 1;
    pub const MOVER: u8 = 2;
    pub const DOOR: u8 = 4;
    /// `'geometry' in brush`.
    pub const GEOMETRY: u8 = 8;
    /// `'is_mover' in brush or 'is_door' in brush` (key present).
    pub const MOVER_KEY: u8 = 16;
    /// May be other than its box (`_CellRows.shaped`).
    pub const SHAPED: u8 = 32;
    /// An angled brush baked to Mesh collision at Play start
    /// ([`SpatialGrid::bake_angled`]): its column is its triangles', or
    /// its box when none is usable.
    pub const BAKED: u8 = 64;
    /// A mesh proxy that is no brush: a Mesh / Simplified scenery model's
    /// ([`SpatialGrid::set_scenery`]; also `BAKED`, its column its
    /// triangles') or a solid curve's ([`SpatialGrid::set_curves`]; not
    /// `BAKED`: a surface with no inside, met triangle by triangle). The
    /// player meets both as triangles (`crate::mesh::MeshWorld`), so its
    /// row never blocks it as a box.
    pub const PROXY: u8 = 128;
}

/// Live bits, re-derived when the journal says the row changed.
pub mod live {
    /// `_blocks_player(brush)`.
    pub const BLOCKS_PLAYER: u8 = 1;
    /// It would, were it not parked by the streaming.
    pub const SOLID: u8 = 2;

    /// The bits of a row whose brush blocks the player by its record, parked
    /// or not.
    pub fn now(solid: bool, parked: bool) -> u8 {
        match (solid, parked) {
            (false, _) => 0,
            (true, true) => SOLID,
            (true, false) => SOLID | BLOCKS_PLAYER,
        }
    }
}

/// A solid shape in its own frame (`collision_shape`'s
/// `(planes, triangles, bounds, frame)` less the triangles).
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    /// `(nx, ny, nz, d)`, inside where `n . p <= d`.
    pub planes: Vec<[f64; 4]>,
    pub bounds: Option<([f64; 3], [f64; 3])>,
    /// Carries a world query into the shape's coordinates (`None`: world).
    pub frame: Option<Frame>,
    /// Its sides in the world, once somebody has asked ([`Shape::in_world`]).
    pub(crate) world: InWorld,
}

/// A shape's sides in the world ([`world_planes`]), worked out the first time
/// they are asked for and kept with the shape: a shape is made once and then
/// only read, and monsters that look for their way ask for the sides of every
/// solid near them, tick after tick. It is no part of what a shape is: two
/// shapes are the same whether or not either has been asked, and a copy
/// begins without.
#[derive(Default)]
pub struct InWorld(std::sync::OnceLock<Vec<[f64; 4]>>);

impl Clone for InWorld {
    fn clone(&self) -> InWorld {
        InWorld::default()
    }
}

impl PartialEq for InWorld {
    fn eq(&self, _: &InWorld) -> bool {
        true
    }
}

impl std::fmt::Debug for InWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.get().is_some() { "asked" } else { "not asked" })
    }
}

impl Shape {
    /// [`world_planes`], kept: the same numbers, worked out once.
    pub fn in_world(&self) -> &[[f64; 4]] {
        self.world.0.get_or_init(|| world_planes(self))
    }
}

/// Everything collision needs to know about one brush right now.
#[derive(Clone, Debug)]
pub struct Collider {
    pub handle: Handle,
    /// `brush_aabb_bounds`: `f32` values, `(lo_x, lo_y, lo_z, hi_x, hi_y, hi_z)`.
    pub aabb: [f64; 6],
    /// `world_bounds`: `f64`.
    pub bounds: [f64; 6],
    /// The solid shape the gather resolves in its own frame, if not a box.
    pub shape: Option<Arc<Shape>>,
    pub kind: u8,
    pub blocks_player: bool,
}

impl Collider {
    /// The box `_has_headroom` tests: an angled brush with a shape by its
    /// `f64` derived bounds, anything else by its `f32` AABB.
    #[inline]
    pub fn headroom_box(&self) -> &[f64; 6] {
        if self.kind & kind::GEOMETRY != 0 && self.shape.is_some() {
            &self.bounds
        } else {
            &self.aabb
        }
    }
}

/// `brush_aabb_bounds` from a `(centre, half)` box: `glm.vec3(c) -/+
/// glm.vec3(h)`, i.e. both rounded to `f32`, then `f32` arithmetic.
pub fn aabb_of(b: &CentreHalf) -> [f64; 6] {
    let c = Vec3::new(b[0] as f32, b[1] as f32, b[2] as f32);
    let h = Vec3::new(b[3] as f32, b[4] as f32, b[5] as f32);
    let lo = c - h;
    let hi = c + h;
    [rd(lo.x), rd(lo.y), rd(lo.z), rd(hi.x), rd(hi.y), rd(hi.z)]
}

fn to_bounds(b: &CentreHalf) -> Bounds {
    [
        b[0] - b[3],
        b[1] - b[4],
        b[2] - b[5],
        b[0] + b[3],
        b[1] + b[4],
        b[2] + b[5],
    ]
}

/// The shape `_gather` resolves for a brush with transform `runtime`
/// (`collision_shape_at`, or `None` for the AABB fast path).
pub fn gather_shape(
    rec: &Map,
    solver: &dyn Solver,
    runtime: Option<&Runtime>,
) -> Option<Arc<Shape>> {
    let dynamic = classify::is_mover_or_door(rec);
    if !rec.contains_key("_collision_mode") && dynamic {
        let turned = runtime.is_some_and(|r| r.angle != 0.0);
        if !rec.contains_key("geometry") && !rec.contains_key("_ball_planes") && !turned {
            return None;
        }
    } else if !(rec.contains_key("geometry")
        || rec.contains_key("_collision_mode")
        || rec.contains_key("is_mover")
        || rec.contains_key("is_door"))
    {
        return None;
    }
    let bc = placement::collision_shape_at(rec, solver, runtime)?;
    Some(Arc::new(shape_of(&bc)))
}

fn shape_of(bc: &placement::BrushCollision) -> Shape {
    match bc {
        placement::BrushCollision::Convex { shape, frame } => {
            let cs = shape.collision_shape();
            Shape {
                planes: cs.planes.clone(),
                bounds: Some((cs.bounds.0.to_array(), cs.bounds.1.to_array())),
                frame: Some(*frame),
                world: InWorld::default(),
            }
        }
        placement::BrushCollision::TurnedBox {
            planes,
            bounds,
            frame,
        } => Shape {
            planes: planes.clone(),
            bounds: Some((bounds.0.to_array(), bounds.1.to_array())),
            frame: Some(*frame),
            world: InWorld::default(),
        },
    }
}

/// Classification bits of a record.
pub fn kind_of(rec: &Map) -> u8 {
    let mut k = 0;
    let t = |key: &str| rec.get(key).is_some_and(Value::truthy);
    if t("is_mover") {
        k |= kind::MOVER | kind::MOVING;
    }
    if t("is_door") {
        k |= kind::DOOR | kind::MOVING;
    }
    if rec.contains_key("geometry") {
        k |= kind::GEOMETRY;
    }
    if classify::has_mover_key(rec) {
        k |= kind::MOVER_KEY;
    }
    if rec.contains_key("geometry")
        || k & kind::MOVING != 0
        || rec.get("_collision_mode").and_then(Value::as_str) == Some("mesh")
    {
        k |= kind::SHAPED;
    }
    k
}

/// A collider for any brush of the world, derived from its record (the
/// no-grid path, and movers outside a grid).
pub fn collider_from_record(
    h: Handle,
    rec: &Map,
    solver: &dyn Solver,
    runtime: Option<&Runtime>,
    passes: u32,
) -> Collider {
    let runtime = if placement::is_dynamic(rec) {
        runtime
    } else {
        None
    };
    let b = placement::world_box(rec, solver, runtime);
    Collider {
        handle: h,
        aabb: aabb_of(&b),
        bounds: placement::world_bounds(rec, solver, runtime),
        shape: gather_shape(rec, solver, runtime),
        kind: kind_of(rec),
        blocks_player: classify::blocks_player(rec, passes),
    }
}

/// The collider of a plain solid box that never moves, `size` round
/// `centre`: [`collider_from_record`]'s of a record that says only that.
pub fn box_collider(h: Handle, centre: [f64; 3], size: [f64; 3]) -> Collider {
    let b = [
        centre[0],
        centre[1],
        centre[2],
        size[0] * 0.5,
        size[1] * 0.5,
        size[2] * 0.5,
    ];
    Collider {
        handle: h,
        aabb: aabb_of(&b),
        bounds: to_bounds(&b),
        shape: None,
        kind: 0,
        blocks_player: true,
    }
}

/// A mover's or door's filing state.
#[derive(Clone, Debug)]
struct MoverRow {
    row: u32,
    /// The authored box (`authored_box`).
    authored: CentreHalf,
    /// The valid local convex shape, if angled.
    convex: Option<Arc<ConvexGeometry>>,
    travel: Travel,
    /// The XZ-and-Y box it is filed for (`_travel_filed[3]`).
    filed: Bounds,
    /// Travel too long to file: off range always.
    always_off: bool,
    /// How far its centre is from the authored one now.
    shift: [f64; 3],
    /// Where it is now, as [`MoverRuntime::runtime`] had it.
    at: Option<Runtime>,
}

/// How far `rt` has carried the box authored at `a`.
fn shift_of(a: &CentreHalf, rt: Option<&Runtime>) -> [f64; 3] {
    rt.map_or([0.0; 3], |t| {
        [t.centre[0] - a[0], t.centre[1] - a[1], t.centre[2] - a[2]]
    })
}

#[derive(Clone, Debug)]
pub struct WaterRow {
    pub handle: Handle,
    pub bounds: Bounds,
    /// Live `hidden`.
    pub hidden: bool,
    pub tint: Option<Vec<f64>>,
}

/// Line of sight's view of one cell (`_LosRows`).
#[derive(Clone, Debug, Default)]
struct LosCell {
    /// Static rows sight does not pass through.
    statics: Vec<u32>,
    /// Movers and doors sight does not pass through.
    moving: Vec<u32>,
    /// The doors among `moving`.
    doors: Vec<u32>,
}

/// Grid construction options.
#[derive(Clone, Copy, Debug)]
pub struct GridOptions {
    pub cell_size: f64,
    /// `is_physics` brushes are simulated by Soma this session (Python marks
    /// them `_physics_body` at play start and the grid leaves them out).
    pub physics_bodies: bool,
}

impl Default for GridOptions {
    fn default() -> Self {
        GridOptions {
            cell_size: CELL_SIZE,
            physics_bodies: false,
        }
    }
}

/// The first handle slot of the solid scenery models' boxes
/// ([`SpatialGrid::set_scenery`]): far above any brush slot, so a scenery
/// row's handle names no brush (`world.brushes.record` answers `None`).
pub const SCENERY_SLOT: u32 = 1 << 31;

/// The handle of scenery proxy `i` (`build_model_collision_brushes`' `i`th
/// proxy that is not a body).
pub fn scenery_handle(i: usize) -> Handle {
    Handle {
        slot: SCENERY_SLOT + i as u32,
        gen: 0,
    }
}

/// The first handle slot of the solid curves' rows (one bit under the
/// scenery's): like those, no brush of the world.
const CURVE_SLOT: u32 = 1 << 30;

/// The triangles of a mesh proxy as the grid reads them: their solid
/// columns, prepared when first asked about (`mesh_columns.prepare`, kept
/// on the proxy): most of a level's models are never touched by a body.
pub struct ProxyMesh {
    shape: Arc<crate::mesh::MeshShape>,
    columns: std::sync::OnceLock<Option<MeshColumns>>,
}

impl ProxyMesh {
    pub fn new(shape: Arc<crate::mesh::MeshShape>) -> Self {
        ProxyMesh {
            shape,
            columns: std::sync::OnceLock::new(),
        }
    }
    fn columns(&self) -> Option<&MeshColumns> {
        self.columns
            .get_or_init(|| MeshColumns::prepare(self.shape.triangles.iter().map(|t| &t.0)))
            .as_ref()
    }
    /// `_mesh_box`: `(centre, half)` of its triangles' bounds.
    fn centre_half(&self) -> CentreHalf {
        let (lo, hi) = self.shape.bounds;
        [
            (lo[0] + hi[0]) * 0.5,
            (lo[1] + hi[1]) * 0.5,
            (lo[2] + hi[2]) * 0.5,
            (hi[0] - lo[0]) * 0.5,
            (hi[1] - lo[1]) * 0.5,
            (hi[2] - lo[2]) * 0.5,
        ]
    }
}

impl std::fmt::Debug for ProxyMesh {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ProxyMesh({} triangles)", self.shape.triangles.len())
    }
}

/// Which scenery proxy `h` names, if it names one.
pub fn scenery_index(h: Handle) -> Option<usize> {
    (h.slot >= SCENERY_SLOT).then(|| (h.slot - SCENERY_SLOT) as usize)
}

/// Rays from which [`SpatialGrid::raycast_down_batch`] splits across cores:
/// fewer are done before the others are awake.
pub const RAY_BATCH_PARALLEL_MIN: usize = 4096;

/// Changed brushes from which [`SpatialGrid::sync`] reads their records on
/// every core.
const SYNC_PARALLEL_MIN: usize = 512;

/// What one changed brush asks of the filed grid ([`SpatialGrid::sync`]).
enum Change {
    Nothing,
    /// The grid is to be filed again.
    Repopulate,
    /// The same, for a brush I/O showed (or a gravity volume it hid): in
    /// Python the tick that did it ends first (`rebuild_if_dirty`).
    RepopulateAfter,
    /// A filed row's live bits, and whether the map itself now hides it
    /// (then it is refiled without it, as for `RepopulateAfter`).
    /// The `classify::shots` its record gives now, if it was written to.
    Live(usize, u8, bool, Option<u8>),
    /// A water volume's `hidden` and tint, and as for `Live`.
    Water(usize, bool, Option<Vec<f64>>, bool),
    /// A water volume parked, or brought back.
    Parked(usize, bool),
}

#[derive(Default)]
pub struct SpatialGrid {
    pub cell_size: f64,
    opts: GridOptions,
    // -- rows (SoA) ---------------------------------------------------------
    handles: Vec<Handle>,
    bounds: Vec<Bounds>,
    aabb: Vec<[f64; 6]>,
    shape: Vec<Option<Arc<Shape>>>,
    kinds: Vec<u8>,
    passes: Vec<u8>,
    live: Vec<u8>,
    /// `classify::shots` of a brush (0 of a proxy): with its box, all that a
    /// shot asks of it.
    shots: Vec<u8>,
    /// The first cell each row is filed in and its place there
    /// ([`cell_order`](SpatialGrid::cell_order)): what is filed stays where
    /// it is until everything is filed again.
    filed_at: Vec<(i64, i64, usize)>,
    row_of_slot: HashMap<u32, u32>,
    // -- cells --------------------------------------------------------------
    index: CellIndex<u32>,
    los: HashMap<Cell, LosCell>,
    /// Static rows sight does not pass through, each once (`_LosRows.lo/hi`).
    los_static_rows: Vec<u32>,
    any_doors: bool,
    // -- movers -------------------------------------------------------------
    movers: Vec<MoverRow>,
    mover_of_row: HashMap<u32, usize>,
    movers_by_cell: HashMap<Cell, Vec<u32>>,
    /// Rows off their filed travel: every query adds them.
    off_range: Vec<u32>,
    mover_generation: Option<u64>,
    // -- not solid ----------------------------------------------------------
    water: Vec<WaterRow>,
    water_of_slot: HashMap<u32, usize>,
    gravity_handles: Vec<Handle>,
    gravity_index: CellIndex<u32>,
    pub gravity_epoch: u64,
    /// What nobody sees through ([`sees`](Self::sees)).
    pub smoke: Vec<crate::smoke::Smoke>,
    /// What is filed is what filing every brush gave, or gives: nothing was
    /// put in beside it that only the next filing has in its place.
    filed_whole: bool,
    /// The movers among the scenery were filed where they are authored, and
    /// are where their runtimes have them at the next filing.
    filed_still: bool,
    /// The grid is to be filed again when the tick ends.
    refile_after: bool,
    /// The slots of the brushes it is to be filed again for.
    awaited: Vec<u32>,
    /// Brushes that may stop a shot and are no rows of the grid: Soma's, and
    /// those too large to file ([`brushes_along`](Self::brushes_along)).
    apart: Vec<Handle>,
    pub populations: u64,
    /// Moves on when what stands still, brushes or terrain, may have changed
    /// ([`ground_stamp`](SpatialGrid::ground_stamp)).
    ground_stamp: u64,
    /// Of those, the ones that filed every brush of the map again.
    pub filed_all: u64,
    terrain: Option<Arc<dyn Terrain>>,
    /// The solid curves' collision meshes: Python's rows flagged `curves`
    /// (met triangle by triangle by `rigid::curves`, never by their boxes).
    curves: Option<Arc<crate::rigid::curves::CurveRows>>,
    /// The solid scenery models' boxes (`_model_collision_brushes` in
    /// `_collision_mode` `'aabb'` that are not bodies), filed after the
    /// world's brushes by every population, as Python's
    /// `world_collision_brushes()` lists them.
    scenery: Vec<Collider>,
    /// Some were added after the others ([`add_scenery`](Self::add_scenery)):
    /// put in order before they are filed again.
    scenery_added: bool,
    /// The row from which on the scenery is filed.
    scenery_from: u32,
    /// The Mesh / Simplified ones' triangles, by scenery handle; their
    /// boxes are in `scenery` with the others.
    scenery_mesh: HashMap<Handle, Arc<ProxyMesh>>,
    /// Those of them a turn has turned now (`_mesh_columns_turned`), where
    /// it put them ([`set_turned_mesh`](Self::set_turned_mesh)).
    turned_mesh: HashMap<Handle, Arc<ProxyMesh>>,
    /// Those of them that are parked ([`park_scenery`](Self::park_scenery)),
    /// by slot.
    scenery_off: HashSet<u32>,
    /// The scenery proxies a brush group carries or Rotate turns
    /// (`logic_groups.CarriedModels`): their records (`is_mover`, with
    /// `_carried_travel`), filed as movers, by their scenery handle.
    scenery_carried: HashMap<Handle, Map>,
    /// The angled brushes baked to Mesh collision at Play start
    /// (`prepare_angled_brush_collision`), by handle: their triangles'
    /// columns as baked (`None`: no usable triangle, its box).
    baked: HashMap<Handle, Option<Arc<MeshColumns>>>,
    /// Per row: a baked brush's columns (`_mesh_columns`).
    row_mesh: Vec<Option<Arc<MeshColumns>>>,
    /// The brushes made `prop_physics` that Soma simulates this session
    /// (Python's `_physics_body` brushes, `prepare_physics_brushes`): left
    /// out of the grid whatever their records say later
    /// ([`set_physics_bodies`](Self::set_physics_bodies)).
    bodies: HashSet<Handle>,
    // -- change tracking ----------------------------------------------------
    cursor: Option<Cursor>,
    /// What each brush's record gives the grid, kept between populations
    /// (and, handed over, between the editor and Play): `crate::grid_prep`.
    prep: Option<BrushPrep>,
    /// `World::brush_epoch` when the brushes were last filed.
    world_epoch: u64,
}

impl std::fmt::Debug for SpatialGrid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpatialGrid")
            .field("rows", &self.handles.len())
            .field("cells", &self.index.cells.len())
            .field("movers", &self.movers.len())
            .field("water", &self.water.len())
            .finish()
    }
}

fn travel_cells(b: &[f64; 6], cs: f64) -> i64 {
    let (cx0, cz0, cx1, cz1) = cell_range(b[0], b[2], b[3], b[5], cs);
    cx1.saturating_sub(cx0)
        .saturating_add(1)
        .saturating_mul(cz1.saturating_sub(cz0).saturating_add(1))
}

impl SpatialGrid {
    pub fn new() -> Self {
        Self::with_options(GridOptions::default())
    }

    pub fn with_options(opts: GridOptions) -> Self {
        SpatialGrid {
            cell_size: opts.cell_size,
            opts,
            index: CellIndex::new(opts.cell_size),
            gravity_index: CellIndex::new(opts.cell_size),
            ..Default::default()
        }
    }

    // ------------------------------------------------------------------
    // Build
    // ------------------------------------------------------------------

    /// `clear()`.
    pub fn clear(&mut self) {
        self.ground_stamp += 1;
        self.handles.clear();
        self.bounds.clear();
        self.aabb.clear();
        self.shape.clear();
        self.row_mesh.clear();
        self.kinds.clear();
        self.passes.clear();
        self.live.clear();
        self.shots.clear();
        self.filed_at.clear();
        self.row_of_slot.clear();
        self.index.clear();
        self.los.clear();
        self.los_static_rows.clear();
        self.any_doors = false;
        self.movers.clear();
        self.mover_of_row.clear();
        self.movers_by_cell.clear();
        self.off_range.clear();
        self.mover_generation = None;
        self.water.clear();
        self.water_of_slot.clear();
        self.apart.clear();
        self.awaited.clear();
    }

    fn push_row(&mut self, h: Handle, c: Collider, passes: u32, shots: u8) -> u32 {
        let row = self.handles.len() as u32;
        self.put_row(row, h, c, passes, shots);
        row
    }

    /// `h` is `row`, before what had that number (whose numbers the caller
    /// sees to).
    fn put_row(&mut self, row: u32, h: Handle, c: Collider, passes: u32, shots: u8) {
        self.ground_stamp += 1;
        let r = row as usize;
        self.handles.insert(r, h);
        self.bounds.insert(r, c.bounds);
        self.aabb.insert(r, c.aabb);
        self.shape.insert(r, c.shape);
        let mesh = self.baked.get(&h).cloned();
        let baked = if mesh.is_some() { kind::BAKED } else { 0 };
        self.row_mesh.insert(r, mesh.flatten());
        self.kinds.insert(r, c.kind | baked);
        self.passes.insert(r, passes as u8);
        // `classify::blocks_player(rec, passes)`, as the collider has it.
        self.live.insert(r, live::now(c.blocks_player, false));
        self.shots.insert(r, shots);
        self.row_of_slot.insert(h.slot, row);
    }

    /// File `row`, the newest, under every cell `b` touches.
    fn file_row(&mut self, row: u32, b: &Bounds) {
        debug_assert_eq!(
            row as usize,
            self.filed_at.len(),
            "a row is filed once, as it is made"
        );
        let (cx0, cz0, cx1, cz1) = cell_range(b[0], b[2], b[3], b[5], self.cell_size);
        self.filed_at.push(if cx0 <= cx1 && cz0 <= cz1 {
            (cx0, cz0, self.index.cell((cx0, cz0)).len())
        } else {
            (i64::MAX, i64::MAX, row as usize)
        });
        self.index.insert(row, b[0], b[2], b[3], b[5]);
    }

    /// Keep `prep` with the grid: every population from now on files from
    /// it (refreshing it first), and Play's writes re-derive only the
    /// brushes they touch. The editor hands its own over at F5.
    pub fn adopt_prep(&mut self, prep: BrushPrep) {
        self.filed_whole = false;
        self.prep = Some(prep);
    }

    /// Stop listening to `world`'s brush journal (the grid is done with
    /// it: Play stopped). The kept per-brush data still listens.
    pub fn detach(&mut self, world: &mut World) {
        if let Some(c) = self.cursor.take() {
            world.unsubscribe_brushes(c);
        }
    }

    /// Brush `h`'s record is about to go away (`World::page_out_brush`):
    /// what the grid keeps of it is made to stand for it as it is now.
    pub fn settle(&mut self, h: Handle, rec: &Map, revision: u32) {
        if let Some(p) = self.prep.as_mut() {
            p.settle(h, rec, revision);
        }
    }

    /// Give the kept per-brush data back (Stop: the editor keeps it).
    pub fn take_prep(&mut self) -> Option<BrushPrep> {
        self.prep.take()
    }

    /// Populate from `world`, refreshing the kept per-brush data first
    /// when there is any: where only a few brushes are others, by putting
    /// those in their places.
    fn repopulate(&mut self, world: &mut World, movers: &dyn MoverRuntime, solver: &dyn Solver) {
        let mut prep = self.prep.take();
        let renewed = prep.as_mut().and_then(|p| {
            p.refresh(world);
            p.take_renewed()
        });
        let some = match (&prep, renewed) {
            (Some(p), Some(renewed)) => self.refile_some(world, movers, solver, p, &renewed),
            _ => false,
        };
        if !some {
            self.filed_all += 1;
            self.fill(world, movers, solver, prep.as_ref());
        } else if cfg!(debug_assertions) {
            let (made, counts) = (self.filing_dump(), (self.populations, self.gravity_epoch));
            self.fill(world, movers, solver, prep.as_ref());
            (self.populations, self.gravity_epoch) = counts;
            for ((what, made), (_, whole)) in made.iter().zip(self.filing_dump()) {
                assert_eq!(*made, whole, "{what}: brushes put in their places");
            }
        }
        self.prep = prep;
    }

    /// `populate(brushes)`: build the grid from every brush of `world`, the
    /// movers where `movers` says they are. Subscribes to the world's brush
    /// journal the first time, so [`sync`](Self::sync) can keep it current.
    pub fn populate(&mut self, world: &mut World, movers: &dyn MoverRuntime, solver: &dyn Solver) {
        if self.cursor.is_none() {
            self.cursor = Some(world.subscribe_brushes(fio_world::journal::ALL));
        } else if let Some(c) = self.cursor {
            let _ = world.drain_brushes(c); // everything is re-read below
        }
        self.repopulate(world, movers, solver);
    }

    /// [`populate`](Self::populate) without change tracking (a read-only
    /// world; the caller repopulates when it changes).
    pub fn populate_from(&mut self, world: &World, movers: &dyn MoverRuntime, solver: &dyn Solver) {
        let prep = self.prep.take();
        // Kept data is used only while nothing was written since it was
        // refreshed (this world cannot be drained here).
        let current = prep.as_ref().filter(|p| p.is_current(world));
        self.fill(world, movers, solver, current);
        self.prep = prep;
    }

    /// `populate`'s filing, from the kept per-brush data where `prep` has
    /// it (each entry is what the record gives: `crate::grid_prep`), else
    /// from the records.
    fn fill(
        &mut self,
        world: &World,
        movers: &dyn MoverRuntime,
        solver: &dyn Solver,
        prep: Option<&BrushPrep>,
    ) {
        fio_prof::scope!("grid filed");
        self.clear();
        self.refile_after = false;
        self.filed_whole = true;
        self.filed_still = false;
        self.gravity_handles.clear();
        self.gravity_index.clear();
        self.gravity_epoch += 1;
        self.populations += 1;
        let cs = self.cell_size;
        let store = &world.brushes;
        for r in 0..store.len() {
            let rec = &store.records[r];
            let h = store.handle(r);
            let made;
            let kept = match prep.and_then(|p| p.get(h)) {
                Some(k) => {
                    // Debug builds check every kept entry against its record:
                    // a write that bypassed the journal shows up here, not
                    // as a physics difference later.
                    #[cfg(debug_assertions)]
                    if !store.is_away(r) {
                        let fresh = crate::grid_prep::prepare(h, rec, store.revision[r], solver);
                        debug_assert_eq!(
                            format!("{k:?}"),
                            format!("{fresh:?}"),
                            "kept grid data of brush {h:?} is stale: a write to it was not journalled"
                        );
                    }
                    k
                }
                None => {
                    made = crate::grid_prep::prepare(h, rec, store.revision[r], solver);
                    &made
                }
            };
            let passes = kept.passes;
            let filing = self.filing_of(h, kept);
            match filing {
                Filing::Skip if kept.body || self.bodies.contains(&h) => self.apart.push(h),
                Filing::Skip => {}
                Filing::Gravity => {
                    let Data::Gravity(b) = kept.data else {
                        unreachable!("filed as gravity")
                    };
                    if travel_cells(&b, cs) > MAX_STATIC_CELLS {
                        eprintln!(
                            "[SpatialGrid] a gravity volume covering {:.0} x {:.0} units is too large to file and was left out",
                            b[3] - b[0],
                            b[5] - b[2]
                        );
                        continue;
                    }
                    let i = self.gravity_handles.len() as u32;
                    self.gravity_handles.push(h);
                    self.gravity_index.insert(i, b[0], b[2], b[3], b[5]);
                }
                Filing::Water => {
                    let Data::Water {
                        bounds,
                        hidden,
                        tint,
                    } = &kept.data
                    else {
                        unreachable!("filed as water")
                    };
                    // A moving water brush: where its runtime puts it.
                    let bounds = match bounds {
                        Some(b) => *b,
                        None => placement::world_bounds(rec, solver, movers.runtime(h).as_ref()),
                    };
                    self.water_of_slot.insert(h.slot, self.water.len());
                    self.water.push(WaterRow {
                        handle: h,
                        bounds,
                        hidden: *hidden || store.is_parked(r),
                        tint: tint.clone(),
                    });
                }
                Filing::Static => {
                    let Data::Static(c) = &kept.data else {
                        unreachable!("filed as static")
                    };
                    let c = c.clone();
                    if self.too_large(&c.bounds) {
                        self.apart.push(h);
                        continue;
                    }
                    let b = c.bounds;
                    let row = self.push_row(h, c, passes, kept.shots);
                    self.file_row(row, &b);
                }
                Filing::Moving => {
                    let rt = movers.runtime(h);
                    self.file_moving(h, rec, solver, rt, passes);
                }
            }
            if store.is_parked(r) {
                if let Some(&row) = self.row_of_slot.get(&h.slot) {
                    let live = &mut self.live[row as usize];
                    *live = live::now(*live & live::SOLID != 0, true);
                }
            }
        }
        self.file_curves();
        self.file_scenery(Some(movers));
        self.mover_generation = Some(movers.generation());
        self.recompute_off_range();
        self.build_los();
        self.world_epoch = world.brush_epoch();
    }

    /// File a mover or door (`populate`'s moving branch): a row where it is
    /// now, filed for every centre its travel can give it.
    fn file_moving(
        &mut self,
        h: Handle,
        rec: &Map,
        solver: &dyn Solver,
        rt: Option<Runtime>,
        passes: u32,
    ) {
        let (c, mut mover) = self.moving(h, rec, solver, rt, passes);
        let row = self.push_row(h, c, passes, classify::shots(rec));
        mover.row = row;
        self.mover_of_row.insert(row, self.movers.len());
        let filed = mover.filed;
        self.movers.push(mover);
        self.file_row(row, &filed);
    }

    /// What a mover or door is filed as; its row's number is the caller's.
    fn moving(
        &self,
        h: Handle,
        rec: &Map,
        solver: &dyn Solver,
        rt: Option<Runtime>,
        passes: u32,
    ) -> (Collider, MoverRow) {
        let cs = self.cell_size;
        let c = collider_from_record(h, rec, solver, rt.as_ref(), passes);
        let now = c.bounds;
        let mut travel = travel_range(rec, solver);
        let reach = travel.reach;
        let union = |lo: [f64; 3], hi: [f64; 3]| {
            [
                now[0].min(lo[0] - reach[0]),
                now[1].min(lo[1] - reach[1]),
                now[2].min(lo[2] - reach[2]),
                now[3].max(hi[0] + reach[0]),
                now[4].max(hi[1] + reach[1]),
                now[5].max(hi[2] + reach[2]),
            ]
        };
        let mut filed = union(travel.lo, travel.hi);
        let mut always_off = false;
        if travel_cells(&filed, cs) > MAX_TRAVEL_CELLS {
            let a = authored_box(rec, solver);
            let centre = [a[0], a[1], a[2]];
            let margin = 1.0
                + 1e-6
                    * centre
                        .iter()
                        .fold(0.0f64, |m, v| if v.abs() > m { v.abs() } else { m });
            travel.lo = [centre[0] - margin, centre[1] - margin, centre[2] - margin];
            travel.hi = [centre[0] + margin, centre[1] + margin, centre[2] + margin];
            filed = union(travel.lo, travel.hi);
            if travel_cells(&filed, cs) > MAX_TRAVEL_CELLS {
                filed = now;
            }
            always_off = true;
        }
        let mover = MoverRow {
            row: 0,
            authored: authored_box(rec, solver),
            convex: local_convex(rec, solver).filter(|c| c.is_valid()),
            travel,
            filed,
            always_off,
            shift: shift_of(&authored_box(rec, solver), rt.as_ref()),
            at: rt,
        };
        (c, mover)
    }

    /// File the scenery boxes after the brushes (`populate`'s list goes on
    /// with `_model_collision_brushes`; a box too large is left out).
    fn file_scenery(&mut self, movers: Option<&dyn MoverRuntime>) {
        if std::mem::take(&mut self.scenery_added) {
            self.scenery.sort_by_key(|c| c.handle.slot);
        }
        self.scenery_from = self.handles.len() as u32;
        for i in 0..self.scenery.len() {
            if let Some(rec) = self.scenery_carried.get(&self.scenery[i].handle).cloned() {
                let h = self.scenery[i].handle;
                let rt = movers.and_then(|m| m.runtime(h));
                self.file_moving(h, &rec, &fio_geometry::brush::Solve, rt, 0);
                if self.scenery_off.contains(&h.slot) {
                    if let Some(live) = self.live.last_mut() {
                        *live = live::now(*live & live::SOLID != 0, true);
                    }
                }
                if self.scenery_mesh.contains_key(&h) {
                    let r = self.handles.len() - 1;
                    self.kinds[r] |= kind::BAKED | kind::PROXY;
                    self.live[r] = 0;
                    self.shape[r] = None;
                }
                continue;
            }
            self.file_proxy(self.scenery[i].clone());
        }
    }

    /// File the solid curves' boxes, between the brushes and the scenery
    /// (`world_collision_brushes`).
    fn file_curves(&mut self) {
        let Some(curves) = self.curves.clone() else {
            return;
        };
        for (i, b) in curves.filed.iter().enumerate() {
            self.file_proxy(Collider {
                handle: Handle {
                    slot: CURVE_SLOT + i as u32,
                    gen: 0,
                },
                aabb: aabb_of(b),
                bounds: to_bounds(b),
                shape: None,
                kind: kind::SHAPED | kind::PROXY,
                blocks_player: false,
            });
        }
    }

    /// File one proxy that never moves (`_passes` 0).
    fn file_proxy(&mut self, c: Collider) {
        let b = c.bounds;
        if let Some(row) = self.push_proxy(c) {
            self.file_row(row, &b);
        }
    }

    /// Its row, in no cell yet; `None` for one too large.
    fn push_proxy(&mut self, c: Collider) -> Option<u32> {
        if self.too_large(&c.bounds) {
            return None;
        }
        let row = self.handles.len() as u32;
        self.handles.push(c.handle);
        self.bounds.push(c.bounds);
        self.aabb.push(c.aabb);
        self.shape.push(c.shape);
        self.row_mesh.push(None);
        self.kinds.push(c.kind);
        self.passes.push(0);
        let parked = self.scenery_off.contains(&c.handle.slot);
        self.live.push(live::now(c.blocks_player, parked));
        self.shots.push(0);
        self.row_of_slot.insert(c.handle.slot, row);
        Some(row)
    }

    /// The solid scenery models' boxes for the session (Play start's
    /// `build_model_collision_brushes`): each a [`Collider`] of its proxy
    /// record under [`scenery_handle`], never moving, blocking nothing it
    /// lets through (`_passes` 0). Filed now after the rows there are, and
    /// after the brushes by every later population. Replaces any filed
    /// before only at the next population: give them once, right after
    /// the first.
    ///
    /// `meshes`: the Mesh / Simplified ones, by scenery handle, whose row is
    /// their triangles' box and whose solid is the triangles' columns.
    pub fn set_scenery(
        &mut self,
        boxes: Vec<Collider>,
        meshes: Vec<(Handle, Arc<crate::mesh::MeshShape>)>,
    ) {
        debug_assert!(self.scenery.is_empty(), "scenery is set once per session");
        self.scenery = boxes;
        self.keep_meshes(meshes);
        // In the things' order, boxes and meshes among each other: as the
        // next filing has them, but for where the movers among them are.
        self.scenery.sort_by_key(|c| c.handle.slot);
        self.filed_still = !self.scenery_carried.is_empty();
        self.file_scenery(None);
        self.recompute_off_range();
        self.build_los();
    }

    /// The rows of mesh proxies, among the scenery, and their triangles.
    fn keep_meshes(&mut self, meshes: Vec<(Handle, Arc<crate::mesh::MeshShape>)>) {
        for (handle, shape) in meshes {
            let mesh = ProxyMesh::new(shape);
            let b = mesh.centre_half();
            self.scenery.push(Collider {
                handle,
                aabb: aabb_of(&b),
                bounds: to_bounds(&b),
                shape: None,
                kind: kind::SHAPED | kind::BAKED | kind::PROXY,
                blocks_player: false,
            });
            self.scenery_mesh.insert(handle, Arc::new(mesh));
        }
    }

    /// More of the scenery ([`set_scenery`](Self::set_scenery)'s, none of it
    /// moving), filed while Play runs: what the cells hold then is what they
    /// would hold had it been given with the rest. Costs what is added.
    pub fn add_scenery(
        &mut self,
        boxes: Vec<Collider>,
        meshes: Vec<(Handle, Arc<crate::mesh::MeshShape>)>,
    ) {
        let first = self.scenery.len();
        self.scenery.extend(boxes);
        self.keep_meshes(meshes);
        if self.scenery.len() == first {
            return;
        }
        // (In the cells it is where a filing would have it; its row is not,
        // so the next brush that changes has everything filed, once.)
        self.scenery_added = true;
        self.filed_whole = false;
        for i in first..self.scenery.len() {
            let c = self.scenery[i].clone();
            let (slot, b) = (c.handle.slot, c.bounds);
            let Some(row) = self.push_proxy(c) else {
                continue;
            };
            let range = cell_range(b[0], b[2], b[3], b[5], self.cell_size);
            self.filed_at.push((i64::MAX, i64::MAX, row as usize));
            self.los_static_rows.push(row);
            for coord in spatial::cells_in(range) {
                // Before the scenery of later things, and what was filed
                // after the scenery.
                let before = |&r: &u32| {
                    let s = self.handles[r as usize].slot;
                    r < self.scenery_from || (s >= SCENERY_SLOT && s < slot)
                };
                let cell = self.index.cells.entry(coord).or_default();
                let at = cell.partition_point(before);
                cell.insert(at, row);
                if (coord.0, coord.1) == (range.0, range.1) {
                    self.filed_at[row as usize] = (coord.0, coord.1, at);
                }
                for (k, &r) in cell.iter().enumerate().skip(at + 1) {
                    let filed = &mut self.filed_at[r as usize];
                    if (filed.0, filed.1) == coord {
                        filed.2 = k;
                    }
                }
                self.los.entry(coord).or_default().statics.push(row);
            }
        }
    }

    /// [`set_scenery`](Self::set_scenery), with the proxies a brush group
    /// carries or Rotate turns (`(index, record)`: the index of its
    /// [`scenery_handle`]; `is_mover`, with its `_carried_travel`) filed as
    /// movers.
    pub fn set_scenery_carried(
        &mut self,
        boxes: Vec<Collider>,
        meshes: Vec<(Handle, Arc<crate::mesh::MeshShape>)>,
        carried: Vec<(usize, Map)>,
    ) {
        self.scenery_carried = carried
            .into_iter()
            .map(|(i, r)| (scenery_handle(i), r))
            .collect();
        self.set_scenery(boxes, meshes);
    }

    /// The scenery proxy `h`, filed or yet to be ([`scenery_handle`]), is
    /// parked: there for no player and no shot, as a parked brush is. Or it
    /// is back.
    pub fn park_scenery(&mut self, h: Handle, parked: bool) {
        match parked {
            true => self.scenery_off.insert(h.slot),
            false => self.scenery_off.remove(&h.slot),
        };
        if let Some(&row) = self.row_of_slot.get(&h.slot) {
            let live = &mut self.live[row as usize];
            *live = live::now(*live & live::SOLID != 0, parked);
        }
    }

    /// The scenery proxies, taken out (`toggle_model_collision` off) or put
    /// back: what the grid holds changes at the next population. A mesh's
    /// triangles stay, for when its box is back.
    pub fn swap_scenery(&mut self, boxes: Vec<Collider>) -> Vec<Collider> {
        self.scenery_added = true;
        self.filed_whole = false;
        std::mem::replace(&mut self.scenery, boxes)
    }

    /// Scenery proxies are others now: those of `gone` go, and `boxes` and
    /// `meshes` come. Filed when the grid next is as a whole (`populate`).
    pub fn replace_scenery(
        &mut self,
        gone: &HashSet<Handle>,
        boxes: Vec<Collider>,
        meshes: Vec<(Handle, Arc<crate::mesh::MeshShape>)>,
    ) {
        self.scenery.retain(|c| !gone.contains(&c.handle));
        for h in gone {
            self.scenery_mesh.remove(h);
        }
        self.scenery.extend(boxes);
        self.keep_meshes(meshes);
        self.scenery_added = true;
        self.filed_whole = false;
    }

    /// The scenery boxes (not the mesh proxies) filed in the cells a ray or
    /// a point is over, each once: their rows, where they are now.
    pub fn scenery_along(&self, start: [f64; 3], dir: [f64; 3], reach: f64) -> Vec<u32> {
        let mut out = Vec::new();
        if self.scenery.is_empty() || !start.iter().chain(&dir).all(|v| v.is_finite()) {
            return out;
        }
        let mut take = |rows: &[u32]| {
            for &row in rows {
                let slot = self.handles[row as usize].slot;
                if slot >= SCENERY_SLOT
                    && !self.scenery_off.contains(&slot)
                    && self.kinds[row as usize] & kind::PROXY == 0
                    && !out.contains(&row)
                {
                    out.push(row);
                }
            }
        };
        for cell in self.cells_along_ray(start, dir, reach) {
            take(self.index.cell(cell));
        }
        take(&self.off_range);
        // In the things' order: one made late has a late row.
        out.sort_unstable_by_key(|&r| self.handles[r as usize].slot);
        out
    }

    /// Where a turn has put a carried mesh proxy's triangles now
    /// (`turned_mesh_array`), or `None` when nothing turns it any more: the
    /// grid's columns of it are theirs.
    pub fn set_turned_mesh(&mut self, h: Handle, shape: Option<Arc<crate::mesh::MeshShape>>) {
        match shape {
            Some(s) => self.turned_mesh.insert(h, Arc::new(ProxyMesh::new(s))),
            None => self.turned_mesh.remove(&h),
        };
    }

    /// The scenery proxies' boxes (a mesh's too, `kind::PROXY`) given by [`set_scenery`](Self::set_scenery).
    pub fn scenery(&self) -> &[Collider] {
        &self.scenery
    }

    /// `add_static(brushes)`: file more never-moving solids without a
    /// rebuild. `false` (nothing filed) when one is a kind only `populate`
    /// files: the caller populates instead.
    pub fn add_static(&mut self, world: &World, handles: &[Handle], solver: &dyn Solver) -> bool {
        self.filed_whole = false;
        let recs: Vec<(Handle, &Map)> = handles
            .iter()
            .filter_map(|&h| world.brushes.record(h).map(|r| (h, r)))
            .collect();
        if recs.iter().any(|(_, r)| classify::add_static_refuses(r)) {
            return false;
        }
        let cs = self.cell_size;
        let mut touched: HashSet<Cell> = HashSet::default();
        for (h, rec) in recs {
            if rec.get("hidden").is_some_and(Value::truthy)
                || rec.get("is_fog").is_some_and(Value::truthy)
                || rec.get("_physics_body").is_some_and(Value::truthy)
                || self.bodies.contains(&h)
            {
                self.apart.push(h);
                continue;
            }
            let passes = kinds::passes_mask(rec);
            let c = collider_from_record(h, rec, solver, None, passes);
            if self.too_large(&c.bounds) {
                self.apart.push(h);
                continue;
            }
            let b = c.bounds;
            let row = self.push_row(h, c, passes, classify::shots(rec));
            self.file_row(row, &b);
            let (cx0, cz0, cx1, cz1) = cell_range(b[0], b[2], b[3], b[5], cs);
            for cx in cx0..=cx1 {
                for cz in cz0..=cz1 {
                    touched.insert((cx, cz));
                }
            }
        }
        for coord in touched {
            self.build_los_cell(coord);
        }
        self.world_epoch = world.brush_epoch();
        true
    }

    /// What sight meets in a cell.
    fn los_cell(&self, coord: Cell) -> LosCell {
        let mut cell = LosCell::default();
        for &row in self.index.cell(coord) {
            let r = row as usize;
            if self.passes[r] as u32 & PASS_SHOTS != 0 {
                continue;
            }
            if self.kinds[r] & kind::MOVING != 0 {
                cell.moving.push(row);
                if self.kinds[r] & kind::DOOR != 0 {
                    cell.doors.push(row);
                }
            } else {
                cell.statics.push(row);
            }
        }
        cell
    }

    fn build_los_cell(&mut self, coord: Cell) {
        let cell = self.los_cell(coord);
        if !cell.doors.is_empty() {
            self.any_doors = true;
        }
        let new_statics: Vec<u32> = cell.statics.clone();
        self.los.insert(coord, cell);
        let known: HashSet<u32> = self.los_static_rows.iter().copied().collect();
        for row in new_statics {
            if !known.contains(&row) {
                self.los_static_rows.push(row);
            }
        }
    }

    fn build_los(&mut self) {
        self.los.clear();
        self.los_static_rows.clear();
        self.movers_by_cell.clear();
        self.any_doors = false;
        let mut seen: HashSet<u32> = HashSet::default();
        let mut coords: Vec<Cell> = self.index.cells.keys().copied().collect();
        coords.sort_unstable();
        for coord in coords {
            let movers: Vec<u32> = self
                .index
                .cell(coord)
                .iter()
                .copied()
                .filter(|&r| self.kinds[r as usize] & kind::MOVING != 0)
                .collect();
            if !movers.is_empty() {
                self.movers_by_cell.insert(coord, movers);
            }
            let cell = self.los_cell(coord);
            for &row in &cell.statics {
                if seen.insert(row) {
                    self.los_static_rows.push(row);
                }
            }
            if !cell.doors.is_empty() {
                self.any_doors = true;
            }
            self.los.insert(coord, cell);
        }
    }

    /// Keep the grid current: drain the world's brush journal (re-deriving
    /// changed rows, repopulating on structural or placement edits) and
    /// re-derive the movers' rows when their runtime generation moved.
    pub fn sync(&mut self, world: &mut World, movers: &dyn MoverRuntime, solver: &dyn Solver) {
        self.sync_in_tick(world, movers, solver);
        if self.refile_after {
            self.repopulate(world, movers, solver);
        }
    }

    /// [`sync`](Self::sync) inside a tick: a brush shown is filed when the
    /// tick ends (its `sync` then: Python's `rebuild_if_dirty`).
    pub fn sync_in_tick(
        &mut self,
        world: &mut World,
        movers: &dyn MoverRuntime,
        solver: &dyn Solver,
    ) {
        let Some(cursor) = self.cursor else {
            self.populate(world, movers, solver);
            return;
        };
        // (A thing that comes or goes, a shot's light, a dropped weapon, is
        // nothing to a grid of brushes.)
        if world.brush_epoch() != self.world_epoch {
            self.populate(world, movers, solver);
            return;
        }
        let mut repopulate = false;
        match world.drain_brushes(cursor) {
            Drained::Overflow => repopulate = true,
            Drained::Rows(rows) => {
                // Read on every core when streaming parked a whole world at
                // Play start; a tick's few rows inline.
                fio_prof::scope!("grid changes");
                let this = &*self;
                let read = fio_par::map(&rows, SYNC_PARALLEL_MIN, |&(slot, flags)| {
                    this.read_change(world, slot, flags)
                });
                for (&(slot, _), change) in rows.iter().zip(read) {
                    match change {
                        Change::Nothing => {}
                        // (The rest are read too: those parked are told of
                        // here alone.)
                        Change::Repopulate => repopulate = true,
                        Change::RepopulateAfter => self.refile(slot),
                        Change::Live(r, bits, gone, shots) => {
                            self.live[r] = bits;
                            self.shots[r] = shots.unwrap_or(self.shots[r]);
                            if gone {
                                self.refile(slot);
                            }
                        }
                        Change::Parked(w, parked) => self.water[w].hidden = parked,
                        Change::Water(w, hidden, tint, gone) => {
                            self.water[w].hidden = hidden;
                            self.water[w].tint = tint;
                            if gone {
                                self.refile(slot);
                            }
                        }
                    }
                }
            }
        }
        if repopulate {
            self.repopulate(world, movers, solver);
            return;
        }
        if self.mover_generation != Some(movers.generation()) {
            self.refresh_movers(movers);
        }
    }

    /// The grid is to be filed again when the tick ends, for this brush.
    fn refile(&mut self, slot: u32) {
        self.refile_after = true;
        self.awaited.push(slot);
    }

    /// What one journalled brush change asks of the filed grid.
    fn read_change(&self, world: &World, slot: u32, flags: u8) -> Change {
        if flags == VISIBILITY {
            // Parked, or brought back: its record is what it was.
            let parked = world
                .brushes
                .slot_row(slot)
                .is_some_and(|r| world.brushes.is_parked(r));
            return if let Some(&row) = self.row_of_slot.get(&slot) {
                let solid = self.live[row as usize] & live::SOLID != 0;
                Change::Live(row as usize, live::now(solid, parked), false, None)
            } else if let Some(&w) = self.water_of_slot.get(&slot) {
                Change::Parked(w, parked)
            } else {
                Change::Nothing
            };
        }
        let refile = flags & (MOVED | SHAPE) != 0;
        if let Some(&row) = self.row_of_slot.get(&slot) {
            let r = row as usize;
            let Some(rec) = world.brushes.record(self.handles[r]) else {
                return Change::Repopulate;
            };
            // A placement or shape edit (the journal's SHAPE flag) moves the
            // box: refile. So does a brush becoming a mover or door, or
            // ceasing to be one (its travel is filed, or no longer). One
            // hidden by the map's own flag leaves the grid when the tick
            // ends (Python's `mark_collision_dirty`), for the player at
            // once; one the streaming has parked stays filed, as do those
            // otherwise switched off, and only its live bits change.
            if refile
                || (kind_of(rec) ^ self.kinds[r]) & (kind::MOVING | kind::MOVER | kind::DOOR) != 0
            {
                return Change::Repopulate;
            }
            let blocks = classify::blocks_player(rec, self.passes[r] as u32);
            // So does one that is no longer a solid (a trigger, fog, water)
            // or lets others through than it did. (A record that is away
            // was not written to, and says only whether it is hidden.)
            let row = world.brushes.row(self.handles[r]);
            let away = row.is_some_and(|row| world.brushes.is_away(row));
            let parked = row.is_some_and(|row| world.brushes.is_parked(row));
            let other = || {
                !matches!(
                    classify::filing(rec, self.opts.physics_bodies),
                    Filing::Static | Filing::Moving
                ) || kinds::passes_mask(rec) != self.passes[r] as u32
            };
            Change::Live(
                r,
                live::now(blocks, parked),
                rec.get("hidden").is_some_and(Value::truthy) || (!away && other()),
                (!away).then(|| classify::shots(rec)),
            )
        } else if let Some(&w) = self.water_of_slot.get(&slot) {
            match world.brushes.record(self.water[w].handle) {
                Some(rec) if !refile => Change::Water(
                    w,
                    world
                        .brushes
                        .slot_row(slot)
                        .is_some_and(|r| world.brushes.hidden(r)),
                    water_tint(rec),
                    rec.get("hidden").is_some_and(Value::truthy)
                        || (!world
                            .brushes
                            .slot_row(slot)
                            .is_some_and(|r| world.brushes.is_away(r))
                            && classify::filing(rec, self.opts.physics_bodies) != Filing::Water),
                ),
                _ => Change::Repopulate,
            }
        } else if let Some(r) = world
            .brushes
            .slot_row(slot)
            .filter(|&r| !self.bodies.contains(&world.brushes.handle(r)))
        {
            // Not filed as a solid (skipped: hidden at authoring, a trigger,
            // fog, ...): one the grid would now file -- a hidden wall or
            // water shown by I/O (Python's `mark_collision_dirty` rebuild) --
            // refiles;
            // so does a gravity volume hidden, shown, moved or resized.
            let pulls = self.gravity_handles.contains(&world.brushes.handle(r));
            match classify::filing(&world.brushes.records[r], self.opts.physics_bodies) {
                Filing::Static | Filing::Moving | Filing::Water => Change::RepopulateAfter,
                Filing::Gravity if refile || !pulls => Change::RepopulateAfter,
                Filing::Skip if pulls => Change::RepopulateAfter,
                _ => Change::Nothing,
            }
        } else {
            Change::Nothing
        }
    }

    /// Re-derive the rows of the movers and doors that have moved since this
    /// was last done, from `movers` (`refresh_movers`): numbers only, no
    /// record is read.
    pub fn refresh_movers(&mut self, movers: &dyn MoverRuntime) {
        let since = self.mover_generation;
        let moved = since.and_then(|since| movers.moved_since(since));
        self.mover_generation = Some(movers.generation());
        let Some(moved) = moved.filter(|m| m.len() < self.movers.len()) else {
            (0..self.movers.len()).for_each(|i| self.refresh_mover(i, movers));
            self.recompute_off_range();
            return;
        };
        for h in moved {
            let row = self.row_of_slot.get(&h.slot);
            let Some(&i) = row.and_then(|row| self.mover_of_row.get(row)) else {
                continue;
            };
            self.refresh_mover(i, movers);
            let row = self.movers[i].row;
            let is = self.is_off_range(&self.movers[i]);
            match (is, self.off_range.binary_search(&row)) {
                (true, Err(at)) => {
                    self.off_range.insert(at, row);
                    self.ground_stamp += 1;
                }
                (false, Ok(at)) => _ = self.off_range.remove(at),
                _ => {}
            }
        }
        if cfg!(debug_assertions) {
            let made = (self.bounds.clone(), self.off_range.clone());
            (0..self.movers.len()).for_each(|i| self.refresh_mover(i, movers));
            self.recompute_off_range();
            let all = (&self.bounds, &self.off_range);
            assert_eq!((&made.0, &made.1), all, "a mover moved and did not say so");
        }
    }

    fn refresh_mover(&mut self, i: usize, movers: &dyn MoverRuntime) {
        let m = &mut self.movers[i];
        let r = m.row as usize;
        let rt = movers.runtime(self.handles[r]);
        let a = m.authored;
        m.shift = shift_of(&a, rt.as_ref());
        m.at = rt;
        let b: CentreHalf = match &rt {
            None => a,
            Some(t) => {
                let [hx, hy, hz] = if t.angle != 0.0 {
                    turned_half(a[3], a[4], a[5], t.axis, t.angle)
                } else {
                    [a[3], a[4], a[5]]
                };
                [t.centre[0], t.centre[1], t.centre[2], hx, hy, hz]
            }
        };
        self.bounds[r] = to_bounds(&b);
        self.aabb[r] = aabb_of(&b);
        self.shape[r] = if self.kinds[r] & kind::PROXY != 0 {
            None // met as triangles
        } else {
            mover_shape(m, self.kinds[r], rt.as_ref())
        };
    }

    /// Everything the grid filed, as text, each map in key order: two grids
    /// filed alike give the same dump (floats print exactly). For tests
    /// that a grid filed from kept data is the grid filed from the records.
    #[doc(hidden)]
    pub fn filing_dump(&self) -> Vec<(&'static str, String)> {
        fn sorted<K: Ord + std::fmt::Debug + Copy, V: std::fmt::Debug>(
            m: &HashMap<K, V>,
        ) -> String {
            let mut v: Vec<(&K, &V)> = m.iter().collect();
            v.sort_by_key(|(k, _)| **k);
            format!("{v:?}")
        }
        let mut baked: Vec<(Handle, &Option<Arc<MeshColumns>>)> =
            self.baked.iter().map(|(h, m)| (*h, m)).collect();
        baked.sort_by_key(|(h, _)| (h.slot, h.gen));
        let mut bodies: Vec<(u32, u32)> = self.bodies.iter().map(|h| (h.slot, h.gen)).collect();
        bodies.sort();
        let mut carried: Vec<String> = self
            .scenery_carried
            .iter()
            .map(|(h, m)| format!("{h:?} {m:?}"))
            .collect();
        carried.sort();
        vec![
            ("handles", format!("{:?}", self.handles)),
            ("bounds", format!("{:?}", self.bounds)),
            ("aabb", format!("{:?}", self.aabb)),
            ("shape", format!("{:?}", self.shape)),
            ("kinds", format!("{:?}", self.kinds)),
            ("passes", format!("{:?}", self.passes)),
            ("live", format!("{:?}", self.live)),
            ("shots", format!("{:?}", self.shots)),
            ("row_of_slot", sorted(&self.row_of_slot)),
            ("cells", sorted(&self.index.cells)),
            ("los", sorted(&self.los)),
            ("los_static_rows", format!("{:?}", self.los_static_rows)),
            ("any_doors", format!("{:?}", self.any_doors)),
            ("movers", format!("{:?}", self.movers)),
            ("mover_of_row", sorted(&self.mover_of_row)),
            ("movers_by_cell", sorted(&self.movers_by_cell)),
            ("off_range", format!("{:?}", self.off_range)),
            ("mover_generation", format!("{:?}", self.mover_generation)),
            ("water", format!("{:?}", self.water)),
            ("water_of_slot", sorted(&self.water_of_slot)),
            ("gravity_handles", format!("{:?}", self.gravity_handles)),
            ("gravity_cells", sorted(&self.gravity_index.cells)),
            ("scenery", format!("{:?}", self.scenery)),
            ("scenery_carried", format!("{carried:?}")),
            ("baked", format!("{baked:?}")),
            ("row_mesh", format!("{:?}", self.row_mesh)),
            ("bodies", format!("{bodies:?}")),
        ]
    }

    fn recompute_off_range(&mut self) {
        let off = self.movers.iter().filter(|m| self.is_off_range(m));
        let off: Vec<u32> = off.map(|m| m.row).collect();
        // (It may be over anybody from here on: `moving_over`.)
        if off.iter().any(|row| !self.off_range.contains(row)) {
            self.ground_stamp += 1;
        }
        self.off_range = off;
        debug_assert!(self.off_range.is_sorted());
    }

    /// Whether a mover is beyond where it is filed.
    fn is_off_range(&self, m: &MoverRow) -> bool {
        let b = &self.bounds[m.row as usize];
        let f = &m.filed;
        let inside = b[0] >= f[0]
            && b[1] >= f[1]
            && b[2] >= f[2]
            && b[3] <= f[3]
            && b[4] <= f[4]
            && b[5] <= f[5];
        m.always_off || !inside
    }

    // ------------------------------------------------------------------
    // Rows
    // ------------------------------------------------------------------

    pub fn len(&self) -> usize {
        self.handles.len()
    }
    pub fn is_empty(&self) -> bool {
        self.handles.is_empty()
    }
    pub fn handle(&self, row: u32) -> Handle {
        self.handles[row as usize]
    }
    pub fn row_of(&self, h: Handle) -> Option<u32> {
        self.row_of_slot
            .get(&h.slot)
            .copied()
            .filter(|&r| self.handles[r as usize] == h)
    }
    /// `world_bounds` of a row (movers where they are now).
    pub fn row_bounds(&self, row: u32) -> &Bounds {
        &self.bounds[row as usize]
    }
    /// `brush_aabb_bounds` of a row (`f32` values).
    pub fn row_aabb(&self, row: u32) -> &[f64; 6] {
        &self.aabb[row as usize]
    }
    pub fn row_kind(&self, row: u32) -> u8 {
        self.kinds[row as usize]
    }
    pub fn row_passes(&self, row: u32) -> u32 {
        self.passes[row as usize] as u32
    }
    /// `classify::shots` of a row.
    pub fn row_shots(&self, row: u32) -> u8 {
        self.shots[row as usize]
    }
    pub fn row_shape(&self, row: u32) -> Option<&Arc<Shape>> {
        self.shape[row as usize].as_ref()
    }
    pub fn collider(&self, row: u32) -> Collider {
        let r = row as usize;
        Collider {
            handle: self.handles[r],
            aabb: self.aabb[r],
            bounds: self.bounds[r],
            shape: self.shape[r].clone(),
            kind: self.kinds[r],
            blocks_player: self.live[r] & live::BLOCKS_PLAYER != 0,
        }
    }
    /// The cell buckets (rows in filing order). Read, never edited.
    pub fn cells(&self) -> &HashMap<Cell, Vec<u32>> {
        &self.index.cells
    }
    /// Rows a query adds wherever it looks (movers off their filed travel).
    pub fn off_range(&self) -> &[u32] {
        &self.off_range
    }
    /// A mover's filed box and whether it turns (`_travel_filed`).
    pub fn mover_filed(&self, row: u32) -> Option<(&Bounds, bool)> {
        self.mover_of_row
            .get(&row)
            .map(|&i| (&self.movers[i].filed, self.movers[i].travel.turns))
    }
    /// The brushes that may be solid and have no row: Soma's, those too large
    /// to file, those shown in this tick and filed when it ends.
    pub fn unfiled<'a>(&'a self, world: &'a World) -> impl Iterator<Item = Handle> + 'a {
        let store = &world.brushes;
        let awaited = self.awaited.iter().filter_map(|&slot| store.slot_row(slot));
        let apart = self.apart.iter().copied();
        apart.chain(awaited.map(|r| store.handle(r)))
    }
    /// Every row that is a mover or door, in filing order.
    pub fn mover_rows(&self) -> impl Iterator<Item = u32> + '_ {
        self.movers.iter().map(|m| m.row)
    }
    /// Where the rows of movers are now: the generation of the runtimes
    /// they were last derived from.
    pub fn mover_generation(&self) -> Option<u64> {
        self.mover_generation
    }
    /// Where a mover's row is now: `None` where it was authored
    /// ([`mover_home`](Self::mover_home)), or for a row that is none.
    pub fn mover_at(&self, row: u32) -> Option<Runtime> {
        self.movers[*self.mover_of_row.get(&row)?].at
    }
    /// Where a mover's row was authored.
    pub fn mover_home(&self, row: u32) -> Option<Runtime> {
        let a = self.movers[*self.mover_of_row.get(&row)?].authored;
        Some(Runtime::moved([a[0], a[1], a[2]]))
    }
    /// Whether `p` is in row `row`'s solid, or on its face.
    pub fn solid_at(&self, row: u32, p: [f64; 3]) -> bool {
        let (low, top) = self.column(row, p[0], p[2]);
        low <= p[1] && p[1] <= top
    }
    /// Non-solid water volumes, for swim queries.
    pub fn water(&self) -> &[WaterRow] {
        &self.water
    }

    // ------------------------------------------------------------------
    // Terrain and gravity volumes
    // ------------------------------------------------------------------

    /// `set_terrain`.
    pub fn set_terrain(&mut self, terrain: Option<Arc<dyn Terrain>>) {
        self.ground_stamp += 1;
        self.terrain = terrain;
    }
    /// The terrain bodies can stand on now (solid), or `None`.
    pub fn terrain(&self) -> Option<&dyn Terrain> {
        self.terrain.as_deref().filter(|t| t.is_solid())
    }
    /// The terrain it was given, solid or not.
    pub fn terrain_shared(&self) -> Option<&Arc<dyn Terrain>> {
        self.terrain.as_ref()
    }
    /// The terrain monsters stand on: [`Self::terrain`].
    pub fn monster_terrain(&self) -> Option<&dyn Terrain> {
        self.terrain()
    }
    /// `terrain_heights(x, z)`: NaN outside; `None` without a solid terrain.
    pub fn terrain_heights(&self, x: &[f64], z: &[f64]) -> Option<Vec<f64>> {
        self.terrain().map(|t| t.heights(x, z))
    }
    /// Where `row` stands in Python's numbering of the grid's rows
    /// (`_CellRows`: the cells walked in key order, x then z, each cell's
    /// rows in filing order, a row numbered where first met): `(cx, cz,
    /// position)` of the first cell it is filed in. Ordering rows by it
    /// orders them as Python's row numbers do (`np.unique` over rows).
    /// Rows added by `add_static` are numbered after the others in Python;
    /// this does not know them apart.
    pub fn cell_order(&self, row: u32) -> (i64, i64, usize) {
        self.filed_at[row as usize]
    }
    /// `LogicCollision.prepare_angled_brush_collision` (with
    /// `angled_brush_is_solid` and `build_collision_mesh`), as Play starts:
    /// every solid angled brush of `world` (not hidden, fog, water,
    /// subtractive, a mover or door, a trigger or gravity volume, or a
    /// curve) whose shape is valid is baked to Mesh collision -- its
    /// world-space faces' triangles (`get_convex(...).collision_triangles()`),
    /// prepared once (`mesh_columns.prepare`). From then on the grid's
    /// columns of that brush are its triangles' (`SpatialGrid.columns`),
    /// for as long as the grid lives (Python strips the keys at Stop), also
    /// when the brush is filed again later. Returns how many were baked.
    ///
    /// Python's player and the grid's other queries are not changed by the
    /// bake here: only `columns` reads `_collision_mode`. The record is not
    /// written.
    pub fn bake_angled(&mut self, world: &World, solver: &dyn Solver) -> usize {
        self.baked.clear();
        let store = &world.brushes;
        let prep = self.prep.as_ref().filter(|p| p.is_current(world));
        for r in 0..store.len() {
            let h = store.handle(r);
            let baked = match prep.and_then(|p| p.get(h)) {
                Some(kept) => kept.baked.clone(),
                None => crate::grid_prep::baked(&store.records[r], solver),
            };
            if let Some(mesh) = baked {
                self.baked.insert(h, mesh);
            }
        }
        for r in 0..self.handles.len() {
            if self.kinds[r] & kind::PROXY != 0 {
                continue; // a mesh of its own
            }
            match self.baked.get(&self.handles[r]) {
                Some(mesh) => {
                    self.kinds[r] |= kind::BAKED;
                    self.row_mesh[r] = mesh.clone();
                }
                None => {
                    self.kinds[r] &= !kind::BAKED;
                    self.row_mesh[r] = None;
                }
            }
        }
        self.baked.len()
    }
    /// `_collision_mode == 'mesh'` on a brush: baked to Mesh collision at
    /// Play start ([`bake_angled`](Self::bake_angled)), whether or not it is
    /// filed (a brush made `prop_physics` is not).
    pub fn is_baked(&self, h: Handle) -> bool {
        self.baked.contains_key(&h)
    }
    /// A baked brush's prepared triangles (`mesh_columns.prepare`'s, in the
    /// world as placed), if it was baked and any is usable.
    pub fn baked_columns(&self, h: Handle) -> Option<Arc<MeshColumns>> {
        self.baked.get(&h).cloned().flatten()
    }
    /// The brushes made `prop_physics` this session: Soma's bodies, left out
    /// of the grid from the next [`populate`](Self::populate) on (Python
    /// marks them `_physics_body` before it populates).
    pub fn set_physics_bodies(&mut self, bodies: impl IntoIterator<Item = Handle>) {
        self.filed_whole = false;
        self.bodies.clear();
        self.bodies.extend(bodies);
    }
    /// Whether the brush is one of Soma's bodies this session.
    pub fn is_physics_body(&self, h: Handle) -> bool {
        self.bodies.contains(&h)
    }
    /// Whether `row` is a baked angled brush ([`bake_angled`](Self::bake_angled)).
    pub fn row_baked(&self, row: u32) -> bool {
        self.kinds[row as usize] & kind::BAKED != 0
    }
    /// Whether `row` is a solid curve's (`rows.curves`).
    pub fn row_curve(&self, row: u32) -> bool {
        self.kinds[row as usize] & (kind::PROXY | kind::BAKED) == kind::PROXY
    }
    /// The curve rows (`build_curve_collision_brushes`' proxies), or `None`.
    pub fn set_curves(&mut self, curves: Option<Arc<crate::rigid::curves::CurveRows>>) {
        // (The first ones go where the next filing has them.)
        self.filed_whole &= self.curves.is_none();
        debug_assert!(
            self.scenery.is_empty(),
            "curves are filed before the scenery"
        );
        self.curves = curves.filter(|c| !c.is_empty());
        if self.curves.is_some() {
            self.file_curves();
            self.build_los();
        }
    }
    /// The curve rows, if any (`rows.any_curves`).
    pub fn curves(&self) -> Option<&crate::rigid::curves::CurveRows> {
        self.curves.as_deref()
    }
    /// `rows.any_curves`.
    pub fn any_curves(&self) -> bool {
        self.curves.is_some()
    }
    /// `gravity_volumes_at(x, z)`: the volumes filed in the point's cell.
    pub fn gravity_volumes_at(&self, x: f64, z: f64) -> Vec<Handle> {
        if self.gravity_index.cells.is_empty() {
            return Vec::new();
        }
        self.gravity_index
            .cell(cell_of_point(x, z, self.cell_size))
            .iter()
            .map(|&i| self.gravity_handles[i as usize])
            .collect()
    }
    /// `grid.gravity_volumes`: every gravity volume filed, in filing order.
    pub fn gravity_volumes(&self) -> &[Handle] {
        &self.gravity_handles
    }
    /// [`gravity_volumes_at`](Self::gravity_volumes_at) without a list: the
    /// point's bucket as indices into [`gravity_volumes`](Self::gravity_volumes).
    #[inline]
    pub fn gravity_bucket_at(&self, x: f64, z: f64) -> &[u32] {
        if self.gravity_index.cells.is_empty() {
            return &[];
        }
        self.gravity_index.cell(cell_of_point(x, z, self.cell_size))
    }
    /// `gravity_volume_cells()`.
    pub fn gravity_volume_cells(&self) -> HashMap<Cell, Vec<Handle>> {
        self.gravity_index
            .cells
            .iter()
            .map(|(c, v)| {
                (
                    *c,
                    v.iter()
                        .map(|&i| self.gravity_handles[i as usize])
                        .collect(),
                )
            })
            .collect()
    }

    // ------------------------------------------------------------------
    // Player and monster queries
    // ------------------------------------------------------------------

    /// `get_potential_colliders(player_min, player_max)`: unique rows sharing
    /// a cell with the box, in bucket order, then the off-range rows.
    pub fn get_potential_colliders(&self, lo: Vec3, hi: Vec3) -> Vec<u32> {
        let cs = self.cell_size;
        let min_x = floor_i(rd(lo.x) / cs);
        let max_x = floor_i(rd(hi.x) / cs);
        let min_z = floor_i(rd(lo.z) / cs);
        let max_z = floor_i(rd(hi.z) / cs);
        let off = &self.off_range;
        let mut out: Vec<u32>;
        let mut seen: HashSet<u32>;
        if min_x == max_x && min_z == max_z {
            out = self.index.cell((min_x, min_z)).to_vec();
            if off.is_empty() {
                return out;
            }
            seen = out.iter().copied().collect();
        } else {
            out = Vec::new();
            seen = HashSet::default();
            for c in filed_in((min_x, min_z, max_x, max_z), &self.index.cells) {
                for &row in self.index.cell(c) {
                    if seen.insert(row) {
                        out.push(row);
                    }
                }
            }
        }
        for &row in off {
            if seen.insert(row) {
                out.push(row);
            }
        }
        out
    }

    /// `get_nearby_brushes(x, z, radius)`: unique solids in the cells the
    /// point's square reaches.
    pub fn get_nearby_brushes(&self, x: f64, z: f64, radius: f64) -> Vec<Handle> {
        self.nearby_rows(x, z, radius)
            .into_iter()
            .map(|r| self.handles[r as usize])
            .collect()
    }

    pub fn nearby_rows(&self, x: f64, z: f64, radius: f64) -> Vec<u32> {
        let cs = self.cell_size;
        let (min_cx, max_cx) = (floor_i((x - radius) / cs), floor_i((x + radius) / cs));
        let (min_cz, max_cz) = (floor_i((z - radius) / cs), floor_i((z + radius) / cs));
        if min_cx == max_cx && min_cz == max_cz {
            return self.index.cell((min_cx, min_cz)).to_vec();
        }
        let mut out = Vec::new();
        let mut seen = HashSet::default();
        for (cx, cz) in filed_in((min_cx, min_cz, max_cx, max_cz), &self.index.cells) {
            for &row in self.index.cell((cx, cz)) {
                if seen.insert(row) {
                    out.push(row);
                }
            }
        }
        out
    }

    /// The `_pass_ids[passes]` skip: only a single PASS_* bit selects one.
    #[inline]
    fn skip_bit(passes: u32) -> u32 {
        if matches!(
            passes,
            PASS_PLAYER | PASS_PROPS | PASS_MONSTERS | PASS_SHOTS
        ) {
            passes
        } else {
            0
        }
    }

    #[inline]
    fn box_hits(&self, row: u32, m: &[f64; 6]) -> bool {
        let b = &self.bounds[row as usize];
        m[3] > b[0]
            && m[0] < b[3]
            && m[4] > b[1]
            && m[1] < b[4]
            && m[5] > b[2]
            && m[2] < b[5]
            && self.shape_meets(row, m)
            && self.surface(row).is_none_or(|c| c.meets(m))
    }

    /// The surface of a solid curve's row: what of its box is solid.
    #[inline]
    fn surface(&self, row: u32) -> Option<&crate::rigid::curves::CurveRow> {
        if !self.row_curve(row) {
            return None;
        }
        let at = self.handles[row as usize].slot.checked_sub(CURVE_SLOT)?;
        Some(self.curves.as_ref()?.of_filed(at as usize))
    }

    /// [`CurveRow::slabs`](crate::rigid::curves::CurveRow::slabs) of `row`,
    /// a solid curve's; `None` for any other.
    pub fn curve_slabs(
        &self,
        row: u32,
        lo: [f64; 3],
        hi: [f64; 3],
        f: &mut dyn FnMut([f64; 3], [f64; 3], &[[f64; 4]]) -> bool,
    ) -> Option<bool> {
        Some(self.surface(row)?.slabs(lo, hi, f))
    }

    /// Whether `row` is in the way of a ray before `limit`.
    #[inline]
    fn blocks_ray(&self, row: u32, o: [f64; 3], d: [f64; 3], limit: f64) -> bool {
        slab_blocks(&self.aabb[row as usize], o, d, limit)
            && self.surface(row).is_none_or(|c| c.met(o, d, limit).is_some())
    }

    /// Whether a box that meets `row`'s bounds meets the brush itself: not
    /// so where one side of an angled brush has all of the box outside it.
    #[inline]
    pub fn shape_meets(&self, row: u32, m: &[f64; 6]) -> bool {
        let Some(shape) = &self.shape[row as usize] else {
            return true;
        };
        let k = shape.planes.len();
        shape.planes.iter().all(|p| {
            let [x, y, z, d] = world_plane(p, shape.frame.as_ref(), k);
            // The box's corner furthest inside this side.
            let c = |n: f64, i: usize| n * if n > 0.0 { m[i] } else { m[3 + i] };
            c(x, 0) + c(y, 1) + c(z, 2) < d
        })
    }

    /// Whether any of `row`'s brush inside the box `m` reaches further along
    /// `n` than `d`.
    pub fn reaches_past(&self, row: u32, m: &[f64; 6], n: [f64; 3], d: f64) -> bool {
        let mut sides: Vec<[f64; 4]> = Vec::with_capacity(16);
        for i in 0..3 {
            let mut out = [0.0; 3];
            out[i] = 1.0;
            sides.push([out[0], out[1], out[2], m[3 + i]]);
            sides.push([-out[0], -out[1], -out[2], -m[i]]);
        }
        match &self.shape[row as usize] {
            Some(shape) => sides.extend_from_slice(shape.in_world()),
            None => {
                let b = &self.bounds[row as usize];
                for i in 0..3 {
                    sides[2 * i][3] = sides[2 * i][3].min(b[3 + i]);
                    sides[2 * i + 1][3] = sides[2 * i + 1][3].min(-b[i]);
                }
            }
        }
        furthest(&sides, n).is_some_and(|f| f > d)
    }

    /// `overlaps_wall(mx, my, mz, margin, passes)`: a monster box
    /// (`margin` wide, 128 tall from `my`) overlaps any solid.
    pub fn overlaps_wall(&self, mx: f64, my: f64, mz: f64, margin: f64, passes: u32) -> bool {
        let m = [
            mx - margin,
            my,
            mz - margin,
            mx + margin,
            my + 128.0,
            mz + margin,
        ];
        let cs = self.cell_size;
        let (min_cx, max_cx) = (floor_i(m[0] / cs), floor_i(m[3] / cs));
        let (min_cz, max_cz) = (floor_i(m[2] / cs), floor_i(m[5] / cs));
        let skip = Self::skip_bit(passes);
        if min_cx == max_cx && min_cz == max_cz {
            // Single-cell fast path: no de-duplication needed.
            for &row in self.index.cell((min_cx, min_cz)) {
                let r = row as usize;
                if self.kinds[r] & kind::MOVING == 0
                    && skip != 0
                    && self.passes[r] as u32 & skip != 0
                {
                    continue;
                }
                if self.box_hits(row, &m) {
                    return true;
                }
            }
            return self.off_range.iter().any(|&row| self.box_hits(row, &m));
        }
        // (One that is in two cells is measured twice, which costs less than
        // to know it again.)
        for (cx, cz) in filed_in((min_cx, min_cz, max_cx, max_cz), &self.index.cells) {
            for &row in self.index.cell((cx, cz)) {
                let r = row as usize;
                if self.kinds[r] & kind::MOVING == 0
                    && skip != 0
                    && self.passes[r] as u32 & skip != 0
                {
                    continue;
                }
                if self.box_hits(row, &m) {
                    return true;
                }
            }
        }
        self.off_range.iter().any(|&row| self.box_hits(row, &m))
    }

    /// `overlaps_wall_batch`: the batched form (its `passes` test is the
    /// rows' mask `& passes`, as `_drop_passing` does).
    pub fn overlaps_wall_batch(
        &self,
        mx: &[f64],
        my: &[f64],
        mz: &[f64],
        margin: f64,
        passes: u32,
    ) -> Vec<bool> {
        // Each body is answered alone, so large batches split across cores
        // with the same answers.
        fio_par::map_range(mx.len(), RAY_BATCH_PARALLEL_MIN, |i| {
            self.overlaps_wall_one(mx[i], my[i], mz[i], margin, passes)
        })
    }

    /// One row of [`Self::overlaps_wall_batch`]: the cells under the box's
    /// corners (at most four, no allocation), else the general test.
    fn overlaps_wall_one(&self, x: f64, y: f64, z: f64, margin: f64, passes: u32) -> bool {
        let cs = self.cell_size;
        let m = [x - margin, y, z - margin, x + margin, y + 128.0, z + margin];
        let (cx0, cx1) = ((m[0] / cs).floor(), (m[3] / cs).floor());
        let (cz0, cz1) = ((m[2] / cs).floor(), (m[5] / cs).floor());
        if (cx1 - cx0) > 1.0 || (cz1 - cz0) > 1.0 {
            return self.overlaps_wall(x, y, z, margin, passes);
        }
        let mut corners = [(cx0, cz0); 4];
        let mut n = 1;
        if cx1 != cx0 {
            corners[n] = (cx1, cz0);
            n += 1;
        }
        if cz1 != cz0 {
            corners[n] = (cx0, cz1);
            n += 1;
        }
        if cx1 != cx0 && cz1 != cz0 {
            corners[n] = (cx1, cz1);
            n += 1;
        }
        for &(cx, cz) in &corners[..n] {
            let filed: &[u32] = if cx.is_finite() && cz.is_finite() {
                self.index.cell((cx as i64, cz as i64))
            } else {
                &[]
            };
            for &row in filed.iter().chain(self.off_range.iter()) {
                if passes != 0 && self.passes[row as usize] as u32 & passes != 0 {
                    continue;
                }
                if self.box_hits(row, &m) {
                    return true;
                }
            }
        }
        false
    }

    /// The answer of a [`raycast_down`](Self::raycast_down) with nothing that
    /// can move over the point ([`moving_over`](Self::moving_over)), and the
    /// terrain's, stay what they are until this number changes. It changes as
    /// well when a mover comes to be off its travel, and so over any point.
    pub fn ground_stamp(&self) -> u64 {
        self.ground_stamp
    }

    /// Whether a mover or a door is filed over `(x, z)`, or off its travel
    /// and so perhaps there: what is solid there may be elsewhere next tick.
    pub fn moving_over(&self, x: f64, z: f64) -> bool {
        let cell = (floor_i(x / self.cell_size), floor_i(z / self.cell_size));
        !self.off_range.is_empty()
            || (!self.movers.is_empty() && self.movers_by_cell.contains_key(&cell))
    }

    /// `raycast_down(x, z, start_y, passes)`: the highest solid top at or
    /// below `start_y` over `(x, z)`, from the point's cell.
    pub fn raycast_down(&self, x: f64, z: f64, start_y: f64, passes: u32) -> Option<f64> {
        let cs = self.cell_size;
        let cell = (floor_i(x / cs), floor_i(z / cs));
        let skip = Self::skip_bit(passes);
        let mut best: Option<f64> = None;
        let test = |row: u32, best: &mut Option<f64>| {
            let top = self.top_under(row, x, z, start_y, passes);
            if top > best.unwrap_or(f64::NEG_INFINITY) {
                *best = Some(top);
            }
        };
        for &row in self.index.cell(cell) {
            let r = row as usize;
            if self.kinds[r] & kind::MOVING != 0 {
                continue;
            }
            if skip != 0 && self.passes[r] as u32 & skip != 0 {
                continue;
            }
            test(row, &mut best);
        }
        for &row in self.index.cell(cell) {
            if self.kinds[row as usize] & kind::MOVING != 0 {
                test(row, &mut best);
            }
        }
        for &row in &self.off_range {
            test(row, &mut best);
        }
        best
    }

    /// `raycast_down_batch`: NaN where nothing is below.
    pub fn raycast_down_batch(
        &self,
        x: &[f64],
        z: &[f64],
        start_y: &[f64],
        passes: u32,
    ) -> Vec<f64> {
        // Each ray is answered alone (the highest top under it), so large
        // batches split across cores with the same answers.
        fio_par::map_range(x.len(), RAY_BATCH_PARALLEL_MIN, |i| {
            let sy = if start_y.len() == 1 {
                start_y[0]
            } else {
                start_y[i]
            };
            self.raycast_down_one(x[i], z[i], sy, passes)
        })
    }

    /// How high `row` is at `(x, z)`, if it is under it and no higher than
    /// `most`; minus infinity otherwise. A monster stands on a ramp's slope,
    /// anything else on its box.
    #[inline]
    fn top_under(&self, row: u32, x: f64, z: f64, most: f64, passes: u32) -> f64 {
        let b = &self.bounds[row as usize];
        if !(b[0] <= x && x <= b[3] && b[2] <= z && z <= b[5]) {
            return f64::NEG_INFINITY;
        }
        if let Some(c) = self.surface(row) {
            return c.top(x, z, most).unwrap_or(f64::NEG_INFINITY);
        }
        let top = match &self.shape[row as usize] {
            Some(_) if passes == PASS_MONSTERS => self.column(row, x, z).1,
            _ => b[4],
        };
        if top <= most {
            top
        } else {
            f64::NEG_INFINITY // (or its slope is not under it: NaN)
        }
    }

    /// One ray of [`SpatialGrid::raycast_down_batch`].
    #[inline]
    fn raycast_down_one(&self, x: f64, z: f64, sy: f64, passes: u32) -> f64 {
        let cs = self.cell_size;
        let mut out = f64::NEG_INFINITY;
        let (fx, fz) = ((x / cs).floor(), (z / cs).floor());
        let filed: &[u32] = if fx.is_finite() && fz.is_finite() {
            self.index.cell((fx as i64, fz as i64))
        } else {
            &[]
        };
        for &row in filed.iter().chain(self.off_range.iter()) {
            if passes != 0 && self.passes[row as usize] as u32 & passes != 0 {
                continue;
            }
            out = out.max(self.top_under(row, x, z, sy, passes));
        }
        if out == f64::NEG_INFINITY {
            f64::NAN
        } else {
            out
        }
    }

    /// `box_pairs(lo, hi, passes)`: for each box, every row filed in a cell
    /// its XZ footprint touches (a row sharing two cells with a box comes
    /// twice), then the off-range rows for each; the broad phase only.
    pub fn box_pairs(&self, lo: &[[f64; 3]], hi: &[[f64; 3]], passes: u32) -> (Vec<u32>, Vec<u32>) {
        let mut pairs = Vec::new();
        self.visit_box_pairs(lo, hi, passes, |q, row| pairs.push((q, row)));
        pairs.into_iter().unzip()
    }

    /// Hands each pair of [`box_pairs`](Self::box_pairs) to `each`, in
    /// Python's order: each box's own cell, the off-range rows, the spanning
    /// scan for boxes too wide to walk, then the walk offset by offset.
    ///
    /// Python makes the whole list and then masks it. Of a furnished room's
    /// pairs, hundreds for a point, a few are near enough to matter: whoever
    /// asks tests each as it comes and keeps those.
    #[inline]
    pub fn visit_box_pairs(
        &self,
        lo: &[[f64; 3]],
        hi: &[[f64; 3]],
        passes: u32,
        mut each: impl FnMut(u32, u32),
    ) {
        if self.index.cells.is_empty() {
            return;
        }
        let cs = self.cell_size;
        let mut give = |q: u32, rows: &[u32]| {
            for &row in rows {
                if passes == 0 || self.passes[row as usize] as u32 & passes == 0 {
                    each(q, row);
                }
            }
        };
        // The points of one body follow each other and are mostly in one
        // cell.
        let (mut at, mut here): (Option<[f64; 2]>, &[u32]) = (None, &[]);
        let mut cell = |cx: f64, cz: f64| {
            if at != Some([cx, cz]) {
                at = Some([cx, cz]);
                here = if cx.is_finite() && cz.is_finite() {
                    self.index.cell((cx as i64, cz as i64))
                } else {
                    &[]
                };
            }
            here
        };
        // A box that reaches out of its own cell: that cell, and how many
        // further it goes.
        struct Wider {
            q: u32,
            cell: [f64; 2],
            more: [f64; 2],
        }
        let mut wider: Vec<Wider> = Vec::new();
        for (q, (l, h)) in lo.iter().zip(hi).enumerate() {
            let own = [(l[0] / cs).floor(), (l[2] / cs).floor()];
            let more = [(h[0] / cs).floor() - own[0], (h[2] / cs).floor() - own[1]];
            give(q as u32, cell(own[0], own[1]));
            if more != [0.0; 2] {
                wider.push(Wider {
                    q: q as u32,
                    cell: own,
                    more,
                });
            }
        }
        if !self.off_range.is_empty() {
            for q in 0..lo.len() as u32 {
                give(q, &self.off_range);
            }
        }
        if wider.is_empty() {
            return;
        }
        let too_wide = |w: &Wider| {
            let side = w.more[0].max(w.more[1]) + 1.0;
            side * side > MAX_WALK_CELLS || !side.is_finite()
        };
        if wider.iter().any(too_wide) {
            let mut coords: Vec<Cell> = self.index.cells.keys().copied().collect();
            coords.sort_unstable();
            for w in wider.iter_mut().filter(|w| too_wide(w)) {
                let [x0, z0] = w.cell;
                let (x1, z1) = (x0 + w.more[0], z0 + w.more[1]);
                for &(cx, cz) in &coords {
                    let (fx, fz) = (cx as f64, cz as f64);
                    if fx >= x0 && fx <= x1 && fz >= z0 && fz <= z1 && !(fx == x0 && fz == z0) {
                        give(w.q, self.index.cell((cx, cz)));
                    }
                }
                w.more = [0.0; 2];
            }
        }
        let span = |axis: usize| wider.iter().fold(0.0f64, |m, w| m.max(w.more[axis])) as i64;
        for dx in 0..=span(0) {
            for dz in 0..=span(1) {
                if dx == 0 && dz == 0 {
                    continue;
                }
                let (dx, dz) = (dx as f64, dz as f64);
                for w in wider.iter().filter(|w| w.more[0] >= dx && w.more[1] >= dz) {
                    give(w.q, cell(w.cell[0] + dx, w.cell[1] + dz));
                }
            }
        }
    }

    /// `columns(rows, row, x, z)` for one point: `(bottom, top)` of the
    /// row's solid over `(x, z)`, NaN where the vertical line misses it.
    pub fn column(&self, row: u32, x: f64, z: f64) -> (f64, f64) {
        let r = row as usize;
        let b = &self.bounds[r];
        let (mut bottom, mut top) = (f64::NAN, f64::NAN);
        if b[0] <= x && x <= b[3] && b[2] <= z && z <= b[5] {
            bottom = b[1];
            top = b[4];
        }
        if self.kinds[r] & kind::SHAPED == 0 {
            return (bottom, top);
        }
        if self.kinds[r] & kind::PROXY != 0 {
            let h = self.handles[r];
            let Some(mesh) = self.scenery_mesh.get(&h) else {
                return (bottom, top);
            };
            let home = mesh.columns();
            if home.is_none() {
                return (bottom, top); // nothing usable: its box
            }
            let (mesh, shift) = match self.turned_mesh.get(&h) {
                Some(turned) => (turned.columns(), [0.0; 3]),
                None => (
                    home,
                    match self.mover_of_row.get(&row).map(|&m| &self.movers[m]) {
                        Some(m) => m.shift,
                        None => [0.0; 3],
                    },
                ),
            };
            return mesh.map_or((bottom, top), |m| m.column(x, z, shift));
        }
        if self.kinds[r] & kind::BAKED != 0 {
            // `_collision_mode == 'mesh'`: its triangles (mesh_columns), or
            // its box when none is usable. A baked brush never moves.
            return match &self.row_mesh[r] {
                Some(mesh) => mesh.column(x, z, [0.0; 3]),
                None => (bottom, top),
            };
        }
        let Some(shape) = &self.shape[r] else {
            return (bottom, top);
        };
        if shape.planes.is_empty() {
            return (bottom, top);
        }
        let k = shape.planes.len();
        column_iter(
            shape
                .planes
                .iter()
                .map(|p| world_plane(p, shape.frame.as_ref(), k)),
            x,
            z,
        )
    }

    // ------------------------------------------------------------------
    // Line of sight
    // ------------------------------------------------------------------

    /// `_cells_along_ray(start, ray_dir, ray_len)`: Amanatides & Woo over
    /// the XZ projection, start cell first; an exact corner steps both axes.
    pub fn cells_along_ray(&self, start: [f64; 3], ray_dir: [f64; 3], ray_len: f64) -> Vec<Cell> {
        let cs = self.cell_size;
        let (x0, z0) = (start[0], start[2]);
        let dx = ray_dir[0] * ray_len;
        let dz = ray_dir[2] * ray_len;
        let mut cx = floor_i(x0 / cs);
        let mut cz = floor_i(z0 / cs);
        let mut cells = vec![(cx, cz)];
        // (`MOST_CELLS` of them: a walk no ray in a world is as long as.)
        let mut remaining = ((floor_i((x0 + dx) / cs) - cx).abs()
            + (floor_i((z0 + dz) / cs) - cz).abs())
        .min(spatial::MOST_CELLS as i64);
        if remaining == 0 {
            return cells;
        }
        let (step_x, mut t_max_x, t_delta_x) = if dx > 0.0 {
            (1, ((cx + 1) as f64 * cs - x0) / dx, cs / dx)
        } else if dx < 0.0 {
            (-1, (cx as f64 * cs - x0) / dx, -cs / dx)
        } else {
            (0, f64::INFINITY, f64::INFINITY)
        };
        let (step_z, mut t_max_z, t_delta_z) = if dz > 0.0 {
            (1, ((cz + 1) as f64 * cs - z0) / dz, cs / dz)
        } else if dz < 0.0 {
            (-1, (cz as f64 * cs - z0) / dz, -cs / dz)
        } else {
            (0, f64::INFINITY, f64::INFINITY)
        };
        while remaining > 0 {
            if remaining > 1 && (t_max_x - t_max_z).abs() <= 1e-9 {
                cells.push((cx + step_x, cz));
                cells.push((cx, cz + step_z));
                cx += step_x;
                cz += step_z;
                t_max_x += t_delta_x;
                t_max_z += t_delta_z;
                remaining -= 2;
            } else if t_max_x < t_max_z {
                cx += step_x;
                t_max_x += t_delta_x;
                remaining -= 1;
            } else {
                cz += step_z;
                t_max_z += t_delta_z;
                remaining -= 1;
            }
            cells.push((cx, cz));
        }
        cells
    }

    /// `has_line_of_sight(start, end, doors)`: no solid box (sight passes
    /// clip brushes) blocks the segment, `start`/`end` as PyGLM vectors.
    pub fn has_line_of_sight(&self, start: Vec3, end: Vec3, doors: bool) -> bool {
        self.sight_past(start, end, doors, |_| false)
    }

    /// Whether an eye at `start` sees what is at `end`: no wall is between
    /// them, and no smoke.
    pub fn sees(&self, start: Vec3, end: Vec3) -> bool {
        let wide = |v: Vec3| [v.x, v.y, v.z].map(f64::from);
        !crate::smoke::hides(&self.smoke, wide(start), wide(end))
            && self.has_line_of_sight(start, end, true)
    }

    /// The same past the brushes that `through` lets it.
    pub fn sight_past(
        &self,
        start: Vec3,
        end: Vec3,
        doors: bool,
        through: impl Fn(Handle) -> bool,
    ) -> bool {
        let ray = end - start;
        let ray_len = glm_length(ray);
        if (ray_len as f64) < 0.001 {
            return true;
        }
        let dir = vdiv(ray, ray_len as f64);
        let o = [rd(start.x), rd(start.y), rd(start.z)];
        let d = [rd(dir.x), rd(dir.y), rd(dir.z)];
        let len = rd(ray_len);
        let coords = self.cells_along_ray(o, d, len);
        let limit = len - 0.1;
        let mut seen: HashSet<u32> = HashSet::default();
        for coord in &coords {
            if let Some(cell) = self.los.get(coord) {
                for &row in &cell.statics {
                    if seen.insert(row)
                        && self.blocks_ray(row, o, d, limit)
                        && !through(self.handles[row as usize])
                    {
                        return false;
                    }
                }
            }
        }
        let mut seen: HashSet<u32> = HashSet::default();
        for coord in &coords {
            if let Some(cell) = self.los.get(coord) {
                for &row in &cell.moving {
                    if !doors && self.any_doors && self.kinds[row as usize] & kind::DOOR != 0 {
                        continue;
                    }
                    if seen.insert(row)
                        && self.blocks_ray(row, o, d, limit)
                        && !through(self.handles[row as usize])
                    {
                        return false;
                    }
                }
            }
        }
        let mut seen: HashSet<u32> = HashSet::default();
        for &row in &self.off_range {
            if !doors && self.kinds[row as usize] & kind::DOOR != 0 {
                continue;
            }
            if seen.insert(row)
                && self.blocks_ray(row, o, d, limit)
                && !through(self.handles[row as usize])
            {
                return false;
            }
        }
        true
    }

    /// Whether nothing solid is on the straight line between two places:
    /// [`has_line_of_sight`](Self::has_line_of_sight), but an angled brush is
    /// in the way only where it is, not in all of its box (Rust only).
    pub fn has_clear_line(&self, start: Vec3, end: Vec3) -> bool {
        let [a, b] = [start, end].map(|v| [v.x, v.y, v.z].map(f64::from));
        self.sight_past(start, end, true, |h| {
            let shape = self.row_of(h).and_then(|r| self.shape[r as usize].as_ref());
            shape.is_some_and(|shape| !crosses(shape.in_world(), a, b))
        })
    }

    /// `has_line_of_sound`: line of sight with every door left out.
    pub fn has_line_of_sound(&self, start: Vec3, end: Vec3) -> bool {
        self.has_line_of_sight(start, end, false)
    }

    /// `ray_hit_distances(origin, directions, reach, doors)`: how far each
    /// unit ray gets before a wall, `reach` where nothing is met.
    pub fn ray_hit_distances(
        &self,
        origin: [f64; 3],
        dirs: &[[f64; 3]],
        reach: f64,
        doors: bool,
    ) -> Vec<f64> {
        let mut out = vec![reach; dirs.len()];
        if dirs.is_empty() || reach <= 0.0 {
            return out;
        }
        let o = origin;
        let near = |r: u32| {
            let b = &self.aabb[r as usize];
            b[0] <= o[0] + reach
                && b[3] >= o[0] - reach
                && b[2] <= o[2] + reach
                && b[5] >= o[2] - reach
        };
        let mut boxes: Vec<[f64; 6]> = self
            .los_static_rows
            .iter()
            .filter(|&&r| near(r) && self.surface(r).is_none())
            .map(|&r| self.aabb[r as usize])
            .collect();
        let curves: Vec<_> = (self.los_static_rows.iter())
            .filter(|&&r| near(r))
            .filter_map(|&r| self.surface(r))
            .collect();
        let mut moving: Vec<u32> = Vec::new();
        let mut seen = HashSet::default();
        let mut coords: Vec<&Cell> = self.los.keys().collect();
        coords.sort_unstable();
        for c in coords {
            for &row in &self.los[c].moving {
                if !doors && self.any_doors && self.kinds[row as usize] & kind::DOOR != 0 {
                    continue;
                }
                if seen.insert(row) {
                    moving.push(row);
                }
            }
        }
        for &row in &self.off_range {
            if (doors || self.kinds[row as usize] & kind::DOOR == 0) && seen.insert(row) {
                moving.push(row);
            }
        }
        boxes.extend(moving.iter().map(|&r| self.aabb[r as usize]));
        if boxes.is_empty() && curves.is_empty() {
            return out;
        }
        for (i, d) in dirs.iter().enumerate() {
            let hits = curves.iter().filter_map(|c| c.met(o, *d, reach));
            let mut best = hits.fold(reach, f64::min);
            for b in &boxes {
                let mut t_min = 0.0f64;
                let mut t_max = reach;
                let mut alive = true;
                for axis in 0..3 {
                    let rdv = d[axis];
                    let (lo, hi) = (b[axis], b[axis + 3]);
                    if -1e-6 < rdv && rdv < 1e-6 {
                        alive &= lo <= o[axis] && o[axis] <= hi;
                        continue;
                    }
                    let inv = 1.0 / rdv;
                    let ta = (lo - o[axis]) * inv;
                    let tb = (hi - o[axis]) * inv;
                    t_min = np_maximum(t_min, np_minimum(ta, tb));
                    t_max = np_minimum(t_max, np_maximum(ta, tb));
                }
                alive &= t_min <= t_max;
                let hit = if alive { t_min } else { reach };
                best = np_minimum(best, hit);
            }
            out[i] = np_minimum(best, reach);
        }
        out
    }

    /// `sound_hit_distances`.
    pub fn sound_hit_distances(&self, origin: [f64; 3], dirs: &[[f64; 3]], reach: f64) -> Vec<f64> {
        self.ray_hit_distances(origin, dirs, reach, false)
    }

    /// `doors_near(lo_x, lo_z, hi_x, hi_z)`: doors filed in the rectangle's
    /// cells (each once), and any off range.
    pub fn doors_near(&self, lo_x: f64, lo_z: f64, hi_x: f64, hi_z: f64) -> Vec<Handle> {
        let off_doors: Vec<u32> = self
            .off_range
            .iter()
            .copied()
            .filter(|&r| self.kinds[r as usize] & kind::DOOR != 0)
            .collect();
        if !self.any_doors && self.off_range.is_empty() {
            return Vec::new();
        }
        let cs = self.cell_size;
        let (x0, x1) = (floor_i(lo_x / cs), floor_i(hi_x / cs));
        let (z0, z1) = (floor_i(lo_z / cs), floor_i(hi_z / cs));
        let mut found = Vec::new();
        let mut seen = HashSet::default();
        for (cx, cz) in filed_in((x0, z0, x1, z1), &self.los) {
            if let Some(cell) = self.los.get(&(cx, cz)) {
                for &row in &cell.doors {
                    if seen.insert(row) {
                        found.push(row);
                    }
                }
            }
        }
        for row in off_doors {
            if seen.insert(row) {
                found.push(row);
            }
        }
        found
            .into_iter()
            .map(|r| self.handles[r as usize])
            .collect()
    }

    /// `has_doors`.
    pub fn has_doors(&self) -> bool {
        self.any_doors
    }

    /// The movers and doors filed in each cell, in filing order
    /// (`_BoxRows.moving`): the player's mover broad phase reads these.
    pub fn movers_by_cell(&self) -> &HashMap<Cell, Vec<u32>> {
        &self.movers_by_cell
    }
}

/// NumPy's `np.maximum` (NaN-propagating).
#[inline]
fn np_maximum(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a >= b {
        a
    } else {
        b
    }
}

#[inline]
fn np_minimum(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a <= b {
        a
    } else {
        b
    }
}

/// The scalar ray/AABB slab test of `_los_walk`: whether the box is met
/// before `limit` (`ray_len - 0.1`).
#[inline]
fn slab_blocks(b: &[f64; 6], o: [f64; 3], d: [f64; 3], limit: f64) -> bool {
    let mut t_min = 0.0f64;
    let mut t_max = 10000.0f64;
    for axis in 0..3 {
        let rdv = d[axis];
        let (lo, hi) = (b[axis], b[axis + 3]);
        if -1e-6 < rdv && rdv < 1e-6 {
            if o[axis] < lo || o[axis] > hi {
                return false;
            }
        } else {
            let inv = 1.0 / rdv;
            let mut ta = (lo - o[axis]) * inv;
            let mut tb = (hi - o[axis]) * inv;
            if ta > tb {
                std::mem::swap(&mut ta, &mut tb);
            }
            if ta > t_min {
                t_min = ta;
            }
            if tb < t_max {
                t_max = tb;
            }
            if t_min > t_max {
                return false;
            }
        }
    }
    t_min < limit
}

/// `LogicCollision.angled_brush_is_solid(brush)`: which angled brushes
/// are baked to Mesh collision at Play start.
pub(crate) fn angled_brush_is_solid(rec: &Map) -> bool {
    let t = |k: &str| rec.get(k).is_some_and(Value::truthy);
    if t("hidden") || t("is_fog") || kinds::is_water_brush(rec) {
        return false;
    }
    if rec.get("operation").and_then(Value::as_str) == Some("subtract") {
        return false;
    }
    if t("is_mover")
        || t("is_door")
        || t("is_trigger")
        || t("is_gravity_volume")
        || kinds::is_section(rec)
    {
        return false;
    }
    !classify::is_curve(rec) && !classify::is_only_seen(rec)
}

pub(crate) fn water_tint(rec: &Map) -> Option<Vec<f64>> {
    rec.get("water_tint")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
}

fn mover_shape(m: &MoverRow, k: u8, rt: Option<&Runtime>) -> Option<Arc<Shape>> {
    // _gather's rule for a mover or door with no `_collision_mode`.
    let turned = rt.is_some_and(|r| r.angle != 0.0);
    if let Some(convex) = &m.convex {
        let sb = convex.shape_box();
        let origin = [sb[0], sb[1], sb[2]];
        let frame = match rt {
            None => Frame::new(origin, [m.authored[0], m.authored[1], m.authored[2]], None),
            Some(r) => Frame::new(
                origin,
                r.centre,
                if r.angle != 0.0 {
                    rotation_matrix(r.axis, r.angle)
                } else {
                    None
                },
            ),
        };
        let cs = convex.collision_shape();
        return Some(Arc::new(Shape {
            planes: cs.planes.clone(),
            bounds: Some((cs.bounds.0.to_array(), cs.bounds.1.to_array())),
            frame: Some(frame),
            world: Default::default(),
        }));
    }
    if k & kind::GEOMETRY != 0 && !turned {
        // An invalid plane set: its box.
        return None;
    }
    let r = rt.filter(|r| r.angle != 0.0)?;
    let rotation = rotation_matrix(r.axis, r.angle)?;
    let [cx, cy, cz, hx, hy, hz] = m.authored;
    let planes = vec![
        [1.0, 0.0, 0.0, cx + hx],
        [-1.0, 0.0, 0.0, -(cx - hx)],
        [0.0, 1.0, 0.0, cy + hy],
        [0.0, -1.0, 0.0, -(cy - hy)],
        [0.0, 0.0, 1.0, cz + hz],
        [0.0, 0.0, -1.0, -(cz - hz)],
    ];
    Some(Arc::new(Shape {
        planes,
        bounds: Some(([cx - hx, cy - hy, cz - hz], [cx + hx, cy + hy, cz + hz])),
        frame: Some(Frame::new([cx, cy, cz], r.centre, Some(rotation))),
        world: Default::default(),
    }))
}

/// How far the solid inside `sides` (`n . p <= d`; it must be bounded)
/// reaches along `n`: `None` when nothing is inside all of them. Its corners
/// lie on the lines where two sides meet, so each line is cut to what is
/// inside the others. (So it costs as the number of sides cubed: give it
/// the sides that matter first, and none that cannot cut what is asked
/// about, as [`fio_nav`'s `Block::climbs`] does.)
pub fn furthest(sides: &[[f64; 4]], n: [f64; 3]) -> Option<f64> {
    let dot = |a: &[f64; 4], p: &[f64; 3]| a[0] * p[0] + a[1] * p[1] + a[2] * p[2];
    let cross = |a: &[f64; 3], b: &[f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let mut best: Option<f64> = None;
    for (i, a) in sides.iter().enumerate() {
        for b in &sides[..i] {
            let (na, nb) = ([a[0], a[1], a[2]], [b[0], b[1], b[2]]);
            let along = cross(&na, &nb);
            let size = along.iter().map(|v| v * v).sum::<f64>();
            if size < 1e-9 {
                continue;
            }
            let (u, v) = (cross(&nb, &along), cross(&along, &na));
            let at: [f64; 3] = std::array::from_fn(|k| (a[3] * u[k] + b[3] * v[k]) / size);
            let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
            for c in sides {
                let (speed, room) = (dot(c, &along), c[3] - dot(c, &at));
                if speed.abs() < 1e-9 {
                    if room < -1e-6 {
                        t1 = f64::NEG_INFINITY;
                    }
                } else if speed > 0.0 {
                    t1 = t1.min(room / speed);
                } else {
                    t0 = t0.max(room / speed);
                }
                // (Nothing is left of the line, and no side gives any back.)
                if t0 > t1 {
                    break;
                }
            }
            if t0 <= t1 && t0.is_finite() && t1.is_finite() {
                for t in [t0, t1] {
                    let f = (0..3).map(|k| n[k] * (at[k] + along[k] * t)).sum::<f64>();
                    best = Some(best.map_or(f, |b| b.max(f)));
                }
            }
        }
    }
    best
}

/// `_world_planes(brush)`: the shape's planes in world space.
pub fn world_planes(shape: &Shape) -> Vec<[f64; 4]> {
    let k = shape.planes.len();
    shape
        .planes
        .iter()
        .map(|p| world_plane(p, shape.frame.as_ref(), k))
        .collect()
}

/// One row of NumPy's `(k, 3) @ (3,)` matmul (OpenBLAS `dgemv`) on the
/// reference machine: one row (`k == 1`) is `fma(a2, b2, fma(a1, b1,
/// a0 * b0))`, more are `fma(a2, b2, fma(a0, b0, a1 * b1))` (measured for
/// k = 1..69).
#[inline]
fn blas_gemv_row(a: [f64; 3], b: [f64; 3], k: usize) -> f64 {
    if k == 1 {
        a[2].mul_add(b[2], a[1].mul_add(b[1], a[0] * b[0]))
    } else {
        a[2].mul_add(b[2], a[0].mul_add(b[0], a[1] * b[1]))
    }
}

/// One entry of NumPy's `(k, 3) @ (3, 3)` matmul (`dgemm`): the other way
/// round from [`blas_gemv_row`] (one row: `fma(a2, b2, fma(a0, b0,
/// a1 * b1))`; more: `fma(a2, b2, fma(a1, b1, a0 * b0))`).
#[inline]
fn blas_gemm_entry(a: [f64; 3], b: [f64; 3], k: usize) -> f64 {
    blas_gemv_row(a, b, if k == 1 { 2 } else { 1 })
}

/// `_world_planes` for plane `p` of a shape of `k` planes: `offset -
/// normal @ A`, `normal @ R.T`, `offset + normal @ P`, as NumPy's BLAS
/// rounds them.
#[inline]
pub fn world_plane(p: &[f64; 4], frame: Option<&Frame>, k: usize) -> [f64; 4] {
    let (mut n, mut d) = ([p[0], p[1], p[2]], p[3]);
    if let Some(f) = frame {
        // s = A + R^T (w - P): (R n) . w <= d - n . A + (R n) . P
        d -= blas_gemv_row(n, f.a, k);
        if let Some(r) = &f.r {
            n = [
                blas_gemm_entry(n, [r[0], r[1], r[2]], k),
                blas_gemm_entry(n, [r[3], r[4], r[5]], k),
                blas_gemm_entry(n, [r[6], r[7], r[8]], k),
            ];
        }
        d += blas_gemv_row(n, f.p, k);
    }
    [n[0], n[1], n[2], d]
}

/// Whether the line from `a` to `b` goes through what these planes enclose.
fn crosses(planes: &[[f64; 4]], a: [f64; 3], b: [f64; 3]) -> bool {
    let (mut from, mut to) = (0.0f64, 1.0f64);
    for &[x, y, z, d] in planes {
        // How far inside this side its ends are.
        let [p, q] = [a, b].map(|v| d - (x * v[0] + y * v[1] + z * v[2]));
        if p <= 0.0 && q <= 0.0 {
            return false;
        }
        if p < 0.0 {
            from = from.max(p / (p - q));
        } else if q < 0.0 {
            to = to.min(p / (p - q));
        }
    }
    from < to
}

/// `_column(planes, x, z)` for one point.
pub fn column_of(planes: &[[f64; 4]], x: f64, z: f64) -> (f64, f64) {
    column_iter(planes.iter().copied(), x, z)
}

/// [`column_of`] over planes as they come.
fn column_iter(planes: impl Iterator<Item = [f64; 4]>, x: f64, z: f64) -> (f64, f64) {
    let mut top = f64::INFINITY;
    let mut bottom = f64::NEG_INFINITY;
    let mut miss = false;
    for p in planes {
        let across = p[3] - p[0] * x - p[2] * z;
        if p[1] > UPRIGHT {
            top = np_minimum(top, across / p[1]);
        } else if p[1] < -UPRIGHT {
            bottom = np_maximum(bottom, across / p[1]);
        } else if across < 0.0 {
            miss = true;
        }
    }
    if top < bottom || miss {
        (f64::NAN, f64::NAN)
    } else {
        (bottom, top)
    }
}

/// Unit-vector helper for tests and callers.
pub fn unit(v: [f64; 3]) -> [f64; 3] {
    let d = DVec3::from_array(v);
    let l = d.length();
    [v[0] / l, v[1] / l, v[2] / l]
}
