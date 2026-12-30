//! Soma, the physics world: the bodies' rows, their registration, their
//! placement at Play start and the hand-back of poses to their entities.
//!
//! Python reference: `engine/physics/soma.py::Soma` -- `_shape_of`,
//! `register_body`, `_pack`, `rebuild`, `_floor_tops`,
//! `_settle_sunk_bodies`, `_sync` / `_placed_small`, `prepare`,
//! `_wake_floating_near_bodies` (under the world's gravity).
//!
//! # Layout
//!
//! One struct-of-arrays row per body (`Vec` columns, `f64` as NumPy's
//! `float64`), indexed by registration order exactly as Python's packed
//! rows are. The world is never copied: floors are asked of the
//! [`SpatialGrid`]. Scratch buffers for the batched floor query live on the
//! struct, so placement allocates nothing after the first call, and a
//! sleeping body costs nothing.
//!
//! The step itself is `soma::fixed` and `soma::after`; gravity volumes
//! are `soma::gravity`, the simulation tiers' stowing `soma::stow`. Mesh
//! bodies are [`Soma::meshed`], met as their models through
//! [`Soma::stand_meshes`].

use self::beneath::Ask;
use crate::grid::SpatialGrid;
use crate::rigid::{self, Quat, BOX, CYLINDER, SPHERE};
use crate::rules;
use fio_geometry::kinds::PASS_PROPS;

/// `SYNC_MOVE`, `SYNC_TURN`.
pub const SYNC_MOVE: f64 = 1e-3;
pub const SYNC_TURN: f64 = 1e-4;
/// `engine.spatial.TIER_NEAR`.
pub const TIER_NEAR: i8 = 0;

/// What a body is registered from: `Soma._shape_of`'s inputs and the
/// material `register_body` reads from the entity's properties, resolved
/// once by the caller (no property lookups after this).
#[derive(Clone, Debug, PartialEq)]
pub struct BodyDesc {
    /// The entity's origin (`entity.pos`).
    pub origin: [f64; 3],
    /// `properties['rotation']` in degrees (`None`: unturned, as when
    /// Python's conversion raises or is not finite).
    pub rotation: Option<[f64; 3]>,
    /// `_body_local`: the model's own box, scaled, unturned: its centre from
    /// the origin and its half size.
    pub local_centre: [f64; 3],
    pub local_half: [f64; 3],
    pub rolls: bool,
    pub topples: bool,
    /// `_round(props)`: a barrel model, or none.
    pub round: bool,
    pub mass: f64,
    pub bounciness: f64,
    pub falls: bool,
    pub coarse: bool,
    pub angular_damping: f64,
    /// `drop_angular_velocity`, degrees a second.
    pub drop_spin: [f64; 3],
    pub friction: f64,
    pub linear_damping: f64,
    pub solid: bool,
    pub physics_enabled: bool,
    /// `disabled or hidden`, read when the row is packed.
    pub inactive: bool,
    pub tier: i8,
    /// Collision Shape Mesh (or Simplified) with triangles: the placed
    /// triangles prepared (`body._mesh`,
    /// `mesh_columns.prepare(mesh_columns.proxy_triangles(brush))`).
    pub mesh: Option<std::sync::Arc<crate::mesh_columns::MeshColumns>>,
    /// `body._geometry` (`_body_geometry`): a clipped brush made
    /// `prop_physics` with Collision Shape Mesh, its shape in its own
    /// frame: the player meets its faces, turned with it.
    pub faces: Option<std::sync::Arc<fio_geometry::convex::ConvexGeometry>>,
}

/// One pose handed back to an entity by [`Soma::sync`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyncWrite {
    pub row: usize,
    /// `entity.pos`, when it moved.
    pub pos: Option<[f64; 3]>,
    /// `properties['rotation']`, when it turned.
    pub turn: Option<[f64; 3]>,
}

/// The physics world of one play session.
#[derive(Debug, Default)]
pub struct Soma {
    // -- rigid's rows (`_rows`): what `rigid::step` reads and writes --
    pub rows: rigid::bodies::Bodies,
    // -- Soma's own --
    pub drop_spin: Vec<[f64; 3]>,
    pub offset: Vec<[f64; 3]>,
    pub origin: Vec<[f64; 3]>,
    pub mass: Vec<f64>,
    pub friction: Vec<f64>,
    pub damping: Vec<f64>,
    pub solid: Vec<bool>,
    pub physics_enabled: Vec<bool>,
    pub topples: Vec<bool>,
    pub kinematic: Vec<bool>,
    pub inactive: Vec<bool>,
    pub tier: Vec<i8>,
    pub support: Vec<i64>,
    pub quiet: Vec<bool>,
    /// `body._mesh` / `_mesh_frame` per row: what a Mesh body is met as
    /// while it stands as placed (`_standing_meshes`). Never a drum's or a
    /// ball's (owner rule: they meet bodies as their cylinder / ball).
    pub meshed: Vec<Option<std::sync::Arc<rigid::bodies::MeshModel>>>,
    /// `body._brush is not None`: a brush made `prop_physics`
    /// (`brush_body.py`), drawn where its body is ([`Soma::mark_brush`]).
    pub brush: Vec<bool>,
    // -- holding (`hold` / `let_go` / `_steer_held`) --
    /// `_held`: carried as a body in the hands.
    pub held: Vec<bool>,
    /// `_hold_up`: the own gravity's up it was stood along when taken
    /// (`None`: turned about the world's vertical).
    hold_up: Vec<Option<[f64; 3]>>,
    /// `_hold_turn`: its turn when taken (stood up, if it had toppled).
    hold_turn: Vec<Quat>,
    /// `_hold_q`, `_hold_at`: the turn and centre the hands want.
    hold_q: Vec<Quat>,
    hold_at: Vec<[f64; 3]>,
    /// `_hold_was`: `hold_at` at the last steer (NaN: not steered yet).
    hold_was: Vec<[f64; 3]>,
    /// `_blame`: the player's doing (held, thrown, let go).
    pub blame: Vec<bool>,
    /// Which player that is, by id, where `blame` is set (Rust only).
    pub blamer: Vec<u32>,
    /// The player whose doing it is from now on, by id.
    pub acting: u32,
    /// `time_scale` (the console's).
    pub time_scale: f64,
    synced_pos: Vec<[f64; 3]>,
    synced_turn: Vec<[f64; 3]>,
    /// The world's gravity (`-SV_GRAVITY`).
    pub gravity: f64,
    accumulator: f64,
    /// `interpolation_alpha`.
    pub interpolation_alpha: f64,
    /// Fixed steps taken since the world was built.
    pub physics_steps: u64,
    wake_floating_pending: bool,
    // Scratch for the batched floor query (reused; no per-call allocation).
    sx: Vec<f64>,
    sz: Vec<f64>,
    sy: Vec<f64>,
    found: Vec<usize>,
    // Scratch for the floating probe.
    points: Vec<[f64; 3]>,
    owner: Vec<usize>,
    local: Vec<[f64; 3]>,
    floor_held: Vec<bool>,
    contacts: rigid::world::WorldContacts,
    // -- the player (soma::player) --
    /// `body.proxy`: what the player's collision meets of each body (`None`:
    /// never handed to it).
    pub proxy: Vec<Option<player::Proxy>>,
    /// `body._geometry` per row ([`BodyDesc::faces`]).
    pub faces: Vec<Option<std::sync::Arc<fio_geometry::convex::ConvexGeometry>>>,
    /// `_paxes`: the player's up axis.
    pub player_axes: player::PlayerAxes,
    /// `player_crushed`: a heavy body crushed the player; the logic applies
    /// the damage and clears it.
    pub player_crushed: bool,
    /// The row of the body that did.
    pub player_crusher: usize,
    /// `_crush_check`.
    crush_check: bool,
    /// `brush_placement.note_runtime_change()` calls: a proxy's runtime
    /// transform changed.
    pub proxy_epoch: u64,
    /// `_publish`'s brush part: each brush row published, with its pose as
    /// a runtime transform then (`brush['_aabb_runtime']`), in order;
    /// drained by the glue ([`Soma::take_brush_poses`]).
    pub brush_poses: Vec<(usize, player::Transform)>,
    player_scratch: player::PlayerScratch,
    /// The proxies' serials and the colliders made of them
    /// (`Soma::body_colliders`).
    proxy_cache: player::ProxyCache,
    // -- after the step and gravity (soma::after, soma::gravity) --
    /// `_gravity_known`: asked since the volumes were last read.
    pub gravity_known: Vec<bool>,
    /// `_gravity_grace`: how long a volume it left still pulls.
    pub gravity_grace: Vec<f64>,
    /// `_gravity_lo`, `_gravity_hi`: the box its answer holds in.
    pub gravity_lo: Vec<[f64; 3]>,
    pub gravity_hi: Vec<[f64; 3]>,
    /// `_grounded`: standing on something after the last step.
    pub grounded: Vec<bool>,
    /// `_was_tipped`: lying over after the last step (`toppled` events).
    pub was_tipped: Vec<bool>,
    /// `_recover_rows` as a mask; `recover_all` is its `None` (every row).
    pub recover: Vec<bool>,
    pub recover_all: bool,
    /// `body.rest_callback is not None` (the engine's one slot, OnRest).
    pub rest_callback: Vec<bool>,
    /// `body.rest_listeners` / `body.impact_listeners` of every body, as
    /// `(row, listener)` in the order they were added.
    pub rest_listeners: Vec<(u32, u32)>,
    pub impact_listeners: Vec<(u32, u32)>,
    /// `events_wanted`, `_events` (drained by `drain_events`) and the
    /// listener calls `_after_step` makes, in order (`drain_notices`).
    pub events_wanted: bool,
    pub events: Vec<after::Event>,
    pub notices: Vec<after::Notice>,
    /// What the step's substeps before the last met (Rust only: Python hears
    /// the last's alone, and so misses many hard knocks).
    pub(crate) knocks: rigid::bodies::Contacts,
    /// `_prev_position` / `_prev_orientation` (`prev_valid` false: None)
    /// and `_stepped`, for `render_poses`.
    pub prev_position: Vec<[f64; 3]>,
    pub prev_orientation: Vec<Quat>,
    pub prev_valid: bool,
    pub stepped: Vec<usize>,
    /// The rows the last `recover` moved (for the glue's `_publish`).
    pub recovered: Vec<usize>,
    /// `_gravity_live()` is not None (as last asked), its token
    /// (`GravityVolumes::reads`) and `_volume_downs` (volume -> its pull).
    pub gravity_on: bool,
    pub gravity_token: Option<u64>,
    pub volume_downs: Vec<(fio_world::Handle, [f64; 3])>,
    /// `_own_g`: every row's gravity this step (`own_g_on` false: None).
    pub own_g: Vec<[f64; 3]>,
    pub own_g_on: bool,
    after_scratch: after::Scratch,
    gravity_scratch: gravity::Scratch,
    // -- api, queries, monsters, stow (soma::api, soma::query, soma::monsters, soma::stow) --
    // Every per-row column of Soma (and of `rows`) is listed, by exhaustive
    // destructuring, in `soma::stow` (`retain_rows`, `push_row`): a column
    // added anywhere must be added there too, or removal and parking would
    // not carry it (the compiler says so).
    /// `_pending_settle`: shown again or back from a park; lifted onto its
    /// floor at the next step.
    pub pending_settle: Vec<bool>,
    /// In `_audit_reported`: reported by `audit_flags` already.
    pub audited: Vec<bool>,
    /// `_settle_due`: some row waits for `pending_settle`.
    pub settle_due: bool,
    /// `friction_scale`, `damping_scale`, `sleep_enabled` (the console's).
    pub controls: api::Controls,
    /// Steps since `_audit_flags` last looked (`AUDIT_FLAGS_EVERY -
    /// _audit_in`).
    pub audit_after: u32,
    /// `_boxes`: every row's world box, kept until `forget_boxes` (Python's
    /// `_boxes = None`). Whatever moves or turns rows where Python then
    /// sets `_boxes = None` must call `forget_boxes`.
    boxes_lo: Vec<[f64; 3]>,
    boxes_hi: Vec<[f64; 3]>,
    boxes_fresh: bool,
    /// Rows whose `origin` was written since [`Soma::take_moved`] (some
    /// more than once); `moved_all`: rows came, went or were renumbered too.
    moved: Vec<usize>,
    moved_all: bool,
    /// `_stowed`: parked bodies' rows, out of the arrays (`_stow`).
    stash: Option<Box<Soma>>,
    /// Parked bodies the caller has yet to make (a Big World's far ones):
    /// they keep the world from being an empty one, whose clock stands.
    pub unmade: usize,
    /// The last repack (removal or park): old row -> new row, or -1.
    row_map: Vec<i64>,
    // Scratch (reused; no per-call allocation once grown).
    rot: Vec<rigid::Mat3>,
    picked: Vec<usize>,
    beneath: beneath::Beneath,
    keep: Vec<bool>,
    // -- the fixed step (soma::fixed) --
    /// `last_contact_pairs`: the contacts the last step solved.
    pub last_contact_pairs: usize,
    fixed_scratch: fixed::FixedScratch,
    // -- what moves under bodies (soma::aboard) --
    /// The bodies by where they are, from when something first moved.
    cells: cells::BodyCells,
    /// The rows that went with a mover in the last step, ascending, each
    /// with the mover's row in the grid: what is to be drawn going with it.
    pub went_with: Vec<(u32, u32)>,
    aboard_scratch: aboard::Scratch,
}

pub mod aboard;
pub mod after;
pub mod api;
pub mod beneath;
pub mod cells;
pub mod control;
pub mod debug_rows;
pub mod fixed;
pub mod gravity;
pub mod monsters;
pub mod player;
pub mod query;
pub mod stow;
pub mod told;

/// Whether any row's flag is set: the whole column, with no way out at the
/// first found, so that it is read many flags at a time (5,000 of them in
/// some 0.1 us: less than keeping a list of the set ones would cost).
#[inline]
pub(crate) fn any_set(flags: &[bool]) -> bool {
    flags.iter().fold(false, |any, &f| any | f)
}

impl Soma {
    /// `FIXED_DT`, `MAX_CATCHUP_STEPS`.
    pub const FIXED_DT: f64 = 1.0 / 30.0;
    pub const MAX_CATCHUP_STEPS: u32 = 2;
    /// `HOLD_TIME`, `HOLD_SPEED`, `HOLD_ACCEL`, `HOLD_TURN_TIME`,
    /// `HOLD_SPIN`, `DROP_SPEED`: how a held body follows the hands.
    pub const HOLD_TIME: f64 = 0.1;
    pub const HOLD_SPEED: f64 = 1000.0;
    pub const HOLD_ACCEL: f64 = 12000.0;
    pub const HOLD_TURN_TIME: f64 = 0.1;
    pub const HOLD_SPIN: f64 = 16.0;
    pub const DROP_SPEED: f64 = 150.0;

    pub fn new() -> Soma {
        Soma {
            gravity: -rules::SV_GRAVITY,
            time_scale: 1.0,
            ..Default::default()
        }
    }

    /// The one writer of `origin`, for a row that has one.
    pub(crate) fn set_origin(&mut self, row: usize, origin: [f64; 3]) {
        self.origin[row] = origin;
        self.cells.moved(row);
        if self.moved.len() < self.len() {
            self.moved.push(row);
        } else {
            self.moved_all = true;
        }
    }

    /// The rows whose origin was written since the last call, each once, in
    /// row order, into `out`; `false`: rows came, went or were renumbered,
    /// so any may be new.
    pub fn take_moved(&mut self, out: &mut Vec<usize>) -> bool {
        out.clear();
        std::mem::swap(out, &mut self.moved);
        if std::mem::take(&mut self.moved_all) {
            out.clear();
            return false;
        }
        out.sort_unstable();
        out.dedup();
        true
    }

    /// Bodies registered.
    pub fn len(&self) -> usize {
        self.rows.position.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.position.is_empty()
    }

    /// `_shape_of`: `(kind, half)` of a body's own shape.
    pub fn shape_of(d: &BodyDesc) -> (u8, [f64; 3]) {
        let h = d.local_half;
        let half = [
            h[0].abs().max(0.5),
            h[1].abs().max(0.5),
            h[2].abs().max(0.5),
        ];
        if d.rolls {
            (SPHERE, [half[0].max(half[1]).max(half[2]); 3])
        } else if d.topples && d.round {
            let radius = 0.5 * (half[0] + half[2]);
            (CYLINDER, [radius, half[1], radius])
        } else {
            (BOX, half)
        }
    }

    /// `register_body` + `_pack` for a new row: returns its index.
    pub fn register(&mut self, d: &BodyDesc) -> usize {
        let (kind, half) = Self::shape_of(d);
        let q = d
            .rotation
            .map(rigid::quat_from_rotation)
            .filter(|q| q.iter().all(|v| v.is_finite()))
            .unwrap_or(rigid::UNTURNED);
        let mass = d.mass.max(rules::MIN_MASS);
        let moments = rigid::inertia(kind, half, mass);
        let turned = rigid::mat_vec(&rigid::qmat(q), d.local_centre);
        let centre = [
            d.origin[0] + turned[0],
            d.origin[1] + turned[1],
            d.origin[2] + turned[2],
        ];
        let spin = d.drop_spin.map(|v| {
            let r = v.to_radians();
            if r.is_finite() {
                r
            } else {
                0.0
            }
        });
        self.rows.position.push(centre);
        self.rows.orientation.push(q);
        self.rows.velocity.push([0.0; 3]);
        self.rows.spin.push(spin);
        self.rows.still.push(0.0);
        self.rows.awake.push(false);
        self.rows.kind.push(kind);
        self.rows.half.push(half);
        self.rows.inv_mass.push(1.0 / mass);
        self.rows
            .inv_moments
            .push([1.0 / moments[0], 1.0 / moments[1], 1.0 / moments[2]]);
        self.rows.restitution.push(if d.bounciness != 0.0 {
            rules::restitution(d.bounciness, mass)
        } else {
            0.0
        });
        self.rows.falls.push(d.falls);
        self.rows.coarse.push(d.coarse);
        self.rows
            .spin_damping
            .push(rigid::ANGULAR_DAMPING.max(d.angular_damping));
        // Set from Soma's own columns at each fixed step (`_fixed_step`);
        // `_allocate`'s defaults until then.
        self.rows.friction.push(0.0);
        self.rows.damping.push(0.0);
        self.rows.moves.push(false);
        self.rows.solid.push(false);
        self.rows.fixed.push(false);
        self.rows.gravity.push([f64::NAN; 3]);
        self.drop_spin.push(spin);
        self.offset.push(d.local_centre);
        self.origin.push(d.origin);
        self.mass.push(mass);
        self.friction.push(d.friction.min(1.0).max(0.0));
        self.damping.push(d.linear_damping.max(0.0));
        self.solid.push(d.solid);
        self.physics_enabled.push(d.physics_enabled);
        self.topples.push(d.topples);
        self.kinematic.push(false);
        self.inactive.push(d.inactive);
        self.tier.push(d.tier);
        self.support.push(-1);
        self.quiet.push(false);
        // Owner rule (Rust Fio): a drum meets other bodies as its cylinder
        // and a ball as its ball, never as its model's mesh.
        self.meshed.push(match &d.mesh {
            Some(mesh) if kind != CYLINDER && kind != SPHERE => {
                Some(std::sync::Arc::new(rigid::bodies::MeshModel {
                    mesh: mesh.clone(),
                    centre,
                    placed: rigid::qmat(q),
                }))
            }
            _ => None,
        });
        self.brush.push(false);
        self.held.push(false);
        self.hold_up.push(None);
        self.hold_turn.push(rigid::UNTURNED);
        self.hold_q.push(rigid::UNTURNED);
        self.hold_at.push([f64::NAN; 3]);
        self.hold_was.push([f64::NAN; 3]);
        self.blame.push(false);
        self.blamer.push(0);
        self.synced_pos.push([f64::NAN; 3]);
        self.synced_turn.push([f64::NAN; 3]);
        // -- the player (soma::player) --
        self.proxy.push(None);
        self.faces.push(d.faces.clone());
        // -- after the step and gravity (soma::after, soma::gravity) --
        self.gravity_known.push(false);
        self.gravity_grace.push(0.0);
        self.gravity_lo.push([0.0; 3]);
        self.gravity_hi.push([0.0; 3]);
        self.recover.push(false);
        self.rest_callback.push(false);
        // -- api, queries, monsters, stow (soma::api ...) --
        // `_pack` for a fresh row: `_was_tipped` read, the boxes and the
        // settle flag taken anew.
        self.grounded.push(false);
        self.pending_settle.push(false);
        self.audited.push(false);
        let tipped = self.tipped(self.rows.position.len() - 1);
        self.was_tipped.push(tipped);
        self.boxes_fresh = false;
        self.moved_all = true;
        self.settle_due = self.pending_settle.iter().any(|&p| p);
        self.wake_floating_pending = true;
        self.rows.position.len() - 1
    }

    /// `rows.meshes = self._standing_meshes() if self._any_mesh else None`:
    /// the Mesh bodies' models handed to the rows (only when a row's model
    /// changed: registered, removed, parked) and which stand as placed now.
    pub fn stand_meshes(&mut self) {
        if !self.meshed.iter().any(Option::is_some) {
            self.rows.meshes = None;
            return;
        }
        let mb = self.rows.meshes.get_or_insert_with(Default::default);
        let same = mb.model.len() == self.meshed.len()
            && mb
                .model
                .iter()
                .zip(&self.meshed)
                .all(|(a, b)| match (a, b) {
                    (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                });
        if !same {
            mb.model.clone_from(&self.meshed);
        }
        mb.stand(&self.rows.kind, &self.rows.orientation);
    }

    /// `body._brush = brush`: row `row` stands for a brush made
    /// `prop_physics` (`brush_body.BrushBody`); [`Soma::publish`] hands its
    /// pose over ([`Soma::brush_poses`]).
    pub fn mark_brush(&mut self, row: usize) {
        self.brush[row] = true;
    }

    /// `rebuild`'s last part: `_publish(self._brushes)`, every brush row
    /// drawn where its body is from the start.
    pub fn publish_brushes(&mut self) {
        let rows: Vec<usize> = (0..self.len()).filter(|&i| self.brush[i]).collect();
        if !rows.is_empty() {
            self.publish(&rows);
        }
    }

    /// The brush rows published since the last call, with their poses
    /// (appended to `out`, which is not cleared).
    pub fn take_brush_poses(&mut self, out: &mut Vec<(usize, player::Transform)>) {
        out.append(&mut self.brush_poses);
    }

    /// `_refresh_flags` for one row whose entity's `hidden` / `disabled`
    /// changed (the caller hears of it through the thing journal).
    pub fn set_inactive(&mut self, row: usize, inactive: bool) {
        self.inactive[row] = inactive;
    }

    /// `_reach_down` along the world's up.
    fn reach_down(&self, row: usize) -> f64 {
        rigid::extent(
            self.rows.kind[row],
            self.rows.half[row],
            &rigid::qmat(self.rows.orientation[row]),
            [0.0, 1.0, 0.0],
        )
    }

    /// `_settle_sunk_bodies()`: lift each body placed sunk into a floor onto
    /// its surface, and hand the lifted poses back (`_sync`). `writes` is
    /// appended to.
    pub fn settle_sunk_bodies(&mut self, grid: &SpatialGrid, writes: &mut Vec<SyncWrite>) {
        self.found.clear();
        self.sx.clear();
        self.sz.clear();
        self.sy.clear();
        for i in 0..self.len() {
            if self.physics_enabled[i] && self.solid[i] && !self.inactive[i] {
                self.found.push(i);
                self.sx.push(self.rows.position[i][0]);
                self.sz.push(self.rows.position[i][2]);
                self.sy.push(self.rows.position[i][1]);
            }
        }
        // (Through every floor it is sunk in: see `settle_among`.)
        let mut all = Vec::new();
        for _ in 0..api::LAYERS {
            if self.found.is_empty() {
                break;
            }
            // `_floor_tops`: the highest floor top at or below each centre.
            let mut tops = grid.raycast_down_batch(&self.sx, &self.sz, &self.sy, PASS_PROPS);
            if let Some(heights) = grid.terrain_heights(&self.sx, &self.sz) {
                for k in 0..tops.len() {
                    let t = if tops[k].is_finite() {
                        tops[k]
                    } else {
                        f64::NEG_INFINITY
                    };
                    let h = heights[k];
                    tops[k] = if h.is_finite() && h <= self.sy[k] {
                        t.max(h)
                    } else {
                        t
                    };
                }
            }
            let mut lifted = 0;
            for k in 0..self.found.len() {
                let i = self.found[k];
                let floor = if tops[k].is_nan() {
                    f64::NEG_INFINITY
                } else {
                    tops[k]
                };
                let bottom = self.sy[k] - self.reach_down(i);
                if floor > bottom && floor <= self.sy[k] {
                    self.rows.position[i][1] += floor - bottom;
                    all.push(i);
                    self.found[lifted] = i;
                    lifted += 1;
                }
            }
            self.found.truncate(lifted);
            for (c, l) in [(0, &mut self.sx), (1, &mut self.sy), (2, &mut self.sz)] {
                l.clear();
                l.extend(self.found.iter().map(|&i| self.rows.position[i][c]));
            }
        }
        all.sort_unstable();
        all.dedup();
        if all.is_empty() {
            return;
        }
        self.found = all;
        let rows = std::mem::take(&mut self.found);
        self.sync(&rows, |_| (true, true), writes);
        self.found = rows;
    }

    /// `_sync(rows_)`: where physics has the bodies, as entity writes. A row
    /// is written only when it has moved (`SYNC_MOVE`) or turned
    /// (`SYNC_TURN`) measurably since its last write, or when `intact(row)`
    /// says the entity's `(pos, rotation)` are no longer what was last
    /// written here (something else wrote them).
    pub fn sync(
        &mut self,
        rows: &[usize],
        mut intact: impl FnMut(usize) -> (bool, bool),
        writes: &mut Vec<SyncWrite>,
    ) {
        for &i in rows {
            // `_placed_small`.
            let [w, x, y, z] = self.rows.orientation[i];
            let [px, py, pz] = self.rows.position[i];
            let [ox, oy, oz] = self.offset[i];
            let r = rigid::qmat([w, x, y, z]);
            let origin = [
                px - (r[0][0] * ox + r[0][1] * oy + r[0][2] * oz),
                py - (r[1][0] * ox + r[1][1] * oy + r[1][2] * oz),
                pz - (r[2][0] * ox + r[2][1] * oy + r[2][2] * oz),
            ];
            let turned = rigid::rotation_from_quat([w, x, y, z]);
            self.set_origin(i, origin);
            // NaN (never written) compares as moved.
            let far = |a: &[f64; 3], b: &[f64; 3], limit: f64| {
                let d = (a[0] - b[0])
                    .abs()
                    .max((a[1] - b[1]).abs())
                    .max((a[2] - b[2]).abs());
                let nan = (0..3).any(|k| (a[k] - b[k]).is_nan());
                nan || !(d <= limit)
            };
            let mut moved = far(&origin, &self.synced_pos[i], SYNC_MOVE);
            let mut turning = far(&turned, &self.synced_turn[i], SYNC_TURN);
            if !(moved && turning) {
                let (pos_mine, turn_mine) = intact(i);
                moved |= !pos_mine;
                turning |= !turn_mine;
            }
            if moved {
                self.synced_pos[i] = origin;
            }
            if turning {
                self.synced_turn[i] = turned;
            }
            if moved || turning {
                writes.push(SyncWrite {
                    row: i,
                    pos: moved.then_some(origin),
                    turn: turning.then_some(turned),
                });
            }
        }
    }

    /// Each body's box in the world as it stands (`_world_boxes` for one row).
    pub fn world_box(&self, i: usize) -> ([f64; 3], [f64; 3]) {
        self.box_at(i, self.rows.position[i], self.rows.orientation[i])
    }

    /// [`world_box`](Self::world_box) with its centre at `p`, turned `q`.
    pub(crate) fn box_at(&self, i: usize, p: [f64; 3], q: Quat) -> ([f64; 3], [f64; 3]) {
        let r = rigid::qmat(q);
        let h = self.rows.half[i];
        let half = match self.rows.kind[i] {
            BOX => [
                r[0][0].abs() * h[0] + r[0][1].abs() * h[1] + r[0][2].abs() * h[2],
                r[1][0].abs() * h[0] + r[1][1].abs() * h[1] + r[1][2].abs() * h[2],
                r[2][0].abs() * h[0] + r[2][1].abs() * h[1] + r[2][2].abs() * h[2],
            ],
            CYLINDER => {
                let axis = [r[0][1], r[1][1], r[2][1]];
                axis.map(|a| a.abs() * h[1] + (1.0 - a * a).max(0.0).sqrt() * h[0])
            }
            _ => [h[0]; 3],
        };
        (
            [p[0] - half[0], p[1] - half[1], p[2] - half[2]],
            [p[0] + half[0], p[1] + half[1], p[2] + half[2]],
        )
    }

    /// `prepare()`: the first step's one-off work at Play entry: wake the
    /// near bodies placed in the air.
    ///
    /// `_recover` (parting bodies placed inside each other) is the step's.
    pub fn prepare(&mut self, grid: &SpatialGrid) {
        if self.is_empty() {
            return;
        }
        if self.wake_floating_pending {
            self.wake_floating_pending = false;
            self.wake_floating_near_bodies(grid);
        }
    }

    /// `_wake_floating_near_bodies()`: wake every near body with nothing
    /// under it -- neither the world within two units of its contact points
    /// nor another body's box. Under the world's gravity: Play goes by
    /// [`Soma::prepare_play`], which knows each body's own.
    fn wake_floating_near_bodies(&mut self, grid: &SpatialGrid) {
        let n = self.len();
        self.found.clear();
        self.found.extend((0..n).filter(|&i| {
            self.physics_enabled[i]
                && self.solid[i]
                && !self.kinematic[i]
                && !self.rows.awake[i]
                && !self.inactive[i]
                && self.tier[i] == TIER_NEAR
        }));
        if self.found.is_empty() {
            return;
        }
        self.points.clear();
        self.owner.clear();
        self.local.clear();
        for &i in &self.found {
            let rotation = rigid::qmat(self.rows.orientation[i]);
            self.local.clear();
            rigid::world::points(
                self.rows.kind[i],
                self.rows.half[i],
                &rotation,
                [0.0, 1.0, 0.0],
                &mut self.local,
            );
            let p = self.rows.position[i];
            for l in &self.local {
                let w = rigid::mat_vec(&rotation, *l);
                self.points
                    .push([p[0] + w[0], p[1] + w[1] - 2.0, p[2] + w[2]]);
                self.owner.push(i);
            }
        }
        rigid::world::world_contacts(grid, &self.points, &self.points, None, &mut self.contacts);
        self.floor_held.clear();
        self.floor_held.resize(n, false);
        for (k, &i) in self.owner.iter().enumerate() {
            if self.contacts.depth[k] > 0.0 && self.contacts.normal[k][1] > 0.3 {
                self.floor_held[i] = true;
            }
        }
        // Standing on another body is held up too.
        let (lo, hi): (Vec<_>, Vec<_>) = (0..n).map(|o| self.world_box(o)).unzip();
        let mut beneath = std::mem::take(&mut self.beneath);
        beneath.asks.clear();
        let asks = self.found.iter().filter(|&&i| !self.floor_held[i]);
        beneath.asks.extend(asks.map(|&row| Ask {
            row,
            axis: 1,
            up: true,
        }));
        // (By these boxes, not those kept for the queries.)
        let kept = (
            std::mem::replace(&mut self.boxes_lo, lo),
            std::mem::replace(&mut self.boxes_hi, hi),
        );
        self.rest_or_wake(&mut beneath);
        (self.boxes_lo, self.boxes_hi) = kept;
        self.beneath = beneath;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn desc(origin: [f64; 3], half: [f64; 3]) -> BodyDesc {
        BodyDesc {
            origin,
            rotation: Some([0.0; 3]),
            local_centre: [0.0; 3],
            local_half: half,
            rolls: false,
            topples: false,
            round: false,
            mass: 20.0,
            bounciness: 0.0,
            falls: true,
            coarse: false,
            angular_damping: 0.0,
            drop_spin: [0.0; 3],
            friction: 0.55,
            linear_damping: 0.08,
            solid: true,
            physics_enabled: true,
            inactive: false,
            tier: TIER_NEAR,
            mesh: None,
            faces: None,
        }
    }

    /// The loops a tick goes over every body with, and what a list would
    /// cost instead: a scan of a flag, against keeping the set ones in a
    /// sorted list where one is set and one cleared a tick; and the search
    /// for what is near the player, against one over boxes sorted by x.
    /// `cargo test --release -p fio-physics --lib -- --ignored --nocapture
    /// loops_over`.
    #[test]
    #[ignore]
    fn loops_over_every_body_timed() {
        use std::hint::black_box;
        let time = |f: &mut dyn FnMut()| {
            let mut v: Vec<f64> = (0..41)
                .map(|_| {
                    let t = std::time::Instant::now();
                    (0..200).for_each(|_| f());
                    t.elapsed().as_secs_f64() * 1e9 / 200.0
                })
                .collect();
            v.sort_by(f64::total_cmp);
            v[20]
        };
        println!("bodies | scan  scan, first out  list kept (20 set) | near player  by sorted x | boxes again");
        for n in [100usize, 1000, 5000] {
            let mut s = Soma::new();
            let side = (n as f64).sqrt().ceil() as usize;
            for k in 0..n {
                let at = [(k % side) as f64 * 32.0, 8.0, (k / side) as f64 * 32.0];
                s.register(&desc(at, [8.0; 3]));
            }
            let flags = s.rows.awake.clone();
            let scan = time(&mut || {
                black_box(any_set(black_box(&flags)));
            });
            let out = time(&mut || {
                black_box(black_box(&flags).iter().any(|&f| f));
            });
            let mut list: Vec<usize> = (0..20).map(|k| k * n / 20).collect();
            let mut at = 1;
            let kept = time(&mut || {
                at = (at * 7 + 3) % n;
                if let Err(k) = list.binary_search(&at) {
                    list.insert(k, at);
                    let gone = list[(k + 7) % list.len()];
                    let k = list.binary_search(&gone).unwrap_or(0);
                    list.remove(k);
                }
                black_box(&list);
            });
            let mid = side as f64 * 16.0;
            let (lo, hi) = (
                [mid - 80.0, 0.0, mid - 80.0],
                [mid + 80.0, 60.0, mid + 80.0],
            );
            let mut found = Vec::new();
            s.rows_in_box(lo, hi, &mut found);
            let near = time(&mut || s.rows_in_box(lo, hi, &mut found));
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by(|&a, &b| s.boxes_lo[a][0].total_cmp(&s.boxes_lo[b][0]));
            let start: Vec<f64> = order.iter().map(|&r| s.boxes_lo[r][0]).collect();
            let mut got = Vec::new();
            let sorted = time(&mut || {
                got.clear();
                let from = start.partition_point(|&x| x < lo[0] - 16.0);
                let to = start.partition_point(|&x| x <= hi[0]);
                got.extend(order[from..to].iter().copied().filter(|&r| {
                    (0..3).all(|k| s.boxes_lo[r][k] <= hi[k] && s.boxes_hi[r][k] >= lo[k])
                }));
                got.sort_unstable();
            });
            assert_eq!(got, found);
            let boxes = time(&mut || {
                s.forget_boxes();
                s.world_boxes();
            });
            println!("{n:>6} | {scan:>5.0} {out:>12.0} {kept:>16.0} ns | {near:>8.0} {sorted:>8.0} ns | {boxes:>8.0} ns");
        }
    }

    /// tests/physics/test_prop_body_shape.py: a ball is a sphere of its
    /// largest half size, a toppling barrel a cylinder of its mean radius,
    /// anything else (a toppling chair too) its box; no half under 0.5.
    #[test]
    fn shapes_follow_the_props() {
        let mut d = desc([0.0; 3], [3.0, 5.0, 4.0]);
        assert_eq!(Soma::shape_of(&d), (BOX, [3.0, 5.0, 4.0]));
        d.topples = true;
        assert_eq!(Soma::shape_of(&d), (BOX, [3.0, 5.0, 4.0]));
        d.round = true;
        assert_eq!(Soma::shape_of(&d), (CYLINDER, [3.5, 5.0, 3.5]));
        d.rolls = true;
        assert_eq!(Soma::shape_of(&d), (SPHERE, [5.0; 3]));
        assert_eq!(
            Soma::shape_of(&desc([0.0; 3], [0.1, -2.0, 0.0])),
            (BOX, [0.5, 2.0, 0.5])
        );
    }

    /// `_sync` writes a row once, then only when it moves past SYNC_MOVE or
    /// something else wrote its entity.
    #[test]
    fn sync_writes_only_measurable_moves() {
        let mut s = Soma::new();
        let i = s.register(&desc([1.0, 2.0, 3.0], [4.0; 3]));
        let mut w = Vec::new();
        s.sync(&[i], |_| (true, true), &mut w);
        assert_eq!(
            w,
            [SyncWrite {
                row: 0,
                pos: Some([1.0, 2.0, 3.0]),
                turn: Some([-0.0, 0.0, 0.0])
            }]
        );
        w.clear();
        s.rows.position[i][1] += 1e-4;
        s.sync(&[i], |_| (true, true), &mut w);
        assert!(w.is_empty());
        s.sync(&[i], |_| (false, true), &mut w);
        assert_eq!(w.len(), 1);
        assert!(w[0].pos.is_some() && w[0].turn.is_none());
        w.clear();
        s.rows.position[i][1] += 1.0;
        s.sync(&[i], |_| (true, true), &mut w);
        assert_eq!(w[0].pos, Some([1.0, 3.0001, 3.0]));
    }

    /// The fixed clock: 60 Hz ticks give one 30 Hz step every other tick,
    /// and a stall is bounded (tests/physics/test_soma_solver.py, the clock).
    #[test]
    fn fixed_step_clock() {
        let mut s = Soma::new();
        let mut steps = 0;
        for _ in 0..60 {
            steps += s.fixed_steps_due(1.0 / 60.0);
        }
        assert_eq!(steps, 30);
        assert_eq!(s.fixed_steps_due(10.0), 2);
        assert!(s.interpolation_alpha < 1.0);
    }
}
