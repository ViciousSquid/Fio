//! Monsters and physics bodies: they meet by momentum, as the player does.
//!
//! Python reference: `engine/monster_physics.py::MonsterPhysics`, run by
//! the logic thread right after Soma steps (`logic_thread._tick_play_mode`:
//! `physics_world.step`, the player's crush, then `meet.after_step` under
//! the monster lock, only when the map has monsters).
//!
//! * A body that runs into a monster hurts it by its momentum
//!   ([`rules::impact_damage`]), once, as it comes into contact.
//! * A heavy body closing faster than [`CRUSH_SPEED`] on a monster with a
//!   wall, floor or ceiling (or another heavy body) behind it crushes it
//!   ([`rules::CRUSH_DAMAGE`]).
//! * Otherwise they push each other: a light body and a monster share
//!   momentum (the monster knocked back, the body slowed), a monster
//!   walking into a light body pushes it ([`rules::push_speed`]), a heavy
//!   body shoves the monster out of its way.
//!
//! Every hurt goes through the monster damage path
//! ([`MonsterAi::apply_monster_damage`]); the player is to blame if they
//! carried, threw, dropped or pushed the body (Soma's `blame`).
//!
//! Cost: nothing without monsters (the session does not call the pass) or
//! without bodies. Otherwise each pass (one per Soma step) takes the moving
//! bodies and the monsters that walked since the last pass and tests their
//! boxes; only overlapping pairs are met one by one. The scratch lists are
//! kept, so a pass allocates nothing once warm.
//!
//! The bodies' poses this pass changes are handed back through
//! [`PropPhysics::meet_monster_deferred`] / [`PropPhysics::pushed_by_monster_deferred`]
//! and written by the caller after the pass ([`PropPhysics::flush_writes`]):
//! the pass runs inside the monster AI's context, which holds the write log.
//!
//! A monster under a gravity volume's pull (`fio_ai::gravity`: the table's
//! `g` rows, `active` / `axis`) meets bodies along its own up: its box is
//! tall along it, "from above or below" is along it, and a walker is
//! shoved (`_shove_along`), slid (`_knock`, `_slide`) and pushes bodies
//! within its own floor plane. A monster under no volume is +y up, and a
//! map with no volume pays nothing for any of this.
//!
//! Not ported (nothing in Rust Fio drives them yet): registered actors
//! (`register_actors`: plugin bots).

mod lift;

use fio_ai::ai::{KNOCKBACK_DRAG, KNOCKBACK_MAX_STEPS, KNOCKBACK_MIN_SPEED};
use fio_ai::blow::Blow;
use fio_ai::constants::MONSTER_WALL_MARGIN;
use fio_ai::gravity::{AXIS, SPRITE_UPS};
use fio_ai::{Cx, MonsterAi};
use fio_geometry::kinds::PASS_MONSTERS;
use fio_json::Value;
use fio_math::det;
use fio_math::Vec3;
use fio_physics::rules::{impact_damage, push_speed, CRUSH_DAMAGE};
use fio_physics::soma::player::CRUSH_SPEED;
use fio_physics::soma::query::{ddot, norm_ddot};
use fio_physics::soma::Soma;
use fio_physics::SpatialGrid;
use fio_world::fasthash::FastMap;
use fio_world::Handle;

use crate::props::PropPhysics;

/// `HALF_WIDTH`: a monster's box across, as half widths: the wall margin
/// it keeps from walls.
pub const HALF_WIDTH: f64 = MONSTER_WALL_MARGIN;
/// `WALK_MIN`: a monster that moved less than this since the last pass did
/// not walk into anything.
pub const WALK_MIN: f64 = 0.5;
/// `WALK_MAX_SPEED`: the fastest a monster is taken to walk (units a
/// second); a teleport is not a walk.
pub const WALK_MAX_SPEED: f64 = 2000.0;
/// `PIN_INSET`: how far into its box a pinned monster is tested for what
/// is behind it.
pub const PIN_INSET: f64 = 8.0;

/// The monsters that walked are filed in cells this wide.
const WALKER_CELL: f64 = 256.0;

/// Where physics bodies and monsters meet (`MonsterPhysics`).
#[derive(Debug, Default)]
pub struct MonsterPhysics {
    /// `_steps`: Soma's step count at the last pass.
    steps: Option<u64>,
    /// The time since the last pass (`elapsed`).
    elapsed: f64,
    /// The list of monsters the last pass was about ([`fio_ai::roll`]);
    /// `None` when there is no last pass to count from.
    known: Option<u64>,
    /// `_seen`: by row, where each was then.
    seen: Vec<[f64; 3]>,
    /// `_touching`: (body row, monster) pairs in contact at the last pass,
    /// sorted.
    touching: Vec<(usize, Handle)>,
    /// Passes that did any work (`passes`).
    pub passes: u64,
    /// Pairs looked at one by one, in all (`pairs_met`).
    pub pairs_met: u64,
    /// `_slides`: the shoves of monsters stood sideways (along x or z) in a
    /// gravity volume, slid in their own floor plane (insertion order).
    slides: Vec<(Handle, [f64; 3])>,
    /// This pass has no monsters or no bodies: only the slides go on.
    idle: bool,
    // Scratch, kept between passes.
    /// By row, how far it came since the last pass: nowhere, but for `moved`.
    step: Vec<[f64; 3]>,
    moved: Vec<u32>,
    /// The rows that walked, and those over each cell.
    walked: Vec<usize>,
    walkers: FastMap<(i64, i64), Vec<usize>>,
    rows: Vec<usize>,
    pairs: Vec<(usize, usize)>,
    now_touching: Vec<(usize, Handle)>,
    met: Vec<([f64; 3], f64)>,
    /// What monsters take out of their way (Rust only).
    lifts: lift::Lifts,
    leant: bool,
}

impl MonsterPhysics {
    pub fn new() -> Self {
        Self::default()
    }

    /// `forget()`: drop what a finished session left.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// The head of `after_step(soma)`, which needs no monster
    /// AI: once a Soma step, and forgetting the contacts when there are no
    /// monsters or no bodies. True when the pass has work to do (call
    /// [`MonsterPhysics::pass`] then).
    pub fn begin(&mut self, soma: &Soma, any_monsters: bool) -> bool {
        let steps = soma.physics_steps;
        if Some(steps) == self.steps {
            return false;
        }
        let last = self.steps.replace(steps);
        self.elapsed = Soma::FIXED_DT * last.map_or(1, |l| steps.saturating_sub(l).max(1)) as f64;
        self.idle = !any_monsters || !soma.has_bodies();
        if self.idle {
            self.known = None;
            self.touching.clear();
            // Sideways-shoved monsters still slide on.
            return !self.slides.is_empty();
        }
        true
    }

    /// The rest of `after_step(soma)`, after
    /// [`MonsterPhysics::begin`] said there is work.
    pub fn pass(&mut self, ai: &mut MonsterAi, cx: &mut Cx<'_>, physics: &mut PropPhysics) {
        let elapsed = self.elapsed;
        if self.lifts.busy() || ai.has_blocks() || self.leant {
            self.lifts.pass(ai, cx, physics, elapsed);
            self.leant = false;
        }
        if !self.slides.is_empty() {
            self.slide(ai, cx, elapsed);
        }
        if self.idle {
            return;
        }
        ai.place_moved(cx.world);
        let n = ai.table.count;
        for row in self.moved.drain(..) {
            if let Some(step) = self.step.get_mut(row as usize) {
                *step = [0.0; 3];
            }
        }
        // How far each monster walked since the last pass: none did, by
        // Python's count, when a monster came or went. One parked or back
        // since is no such thing: the others' walking goes on.
        ai.table.take_moved(&mut self.moved);
        if self.known == Some(ai.table.generation) {
            for &row in &self.moved {
                let row = row as usize;
                let (p, b) = (ai.table.pos[row], self.seen[row]);
                if !(ai.table.take_back(row) || ai.table.is_parked(row)) {
                    self.step[row] = std::array::from_fn(|a| p[a] - b[a]);
                }
                self.seen[row] = p;
            }
        } else {
            self.known = Some(ai.table.generation);
            self.moved.clear();
            self.step.clear();
            self.step.resize(n, [0.0; 3]);
            self.seen.clear();
            self.seen.extend_from_slice(&ai.table.pos[..n]);
            for row in 0..n {
                ai.table.take_back(row);
            }
        }
        let t = &ai.table;
        // Some rows stand along a volume's up: each one's up (0, the
        // world's, for the rest), and its box, tall along that.
        let framed = ai.gravity.rows_active();
        let axis = |row: usize| match framed && t.g[row].active {
            true => t.g[row].axis as usize,
            false => 0,
        };
        let extent = |row: usize| {
            let mut e = [HALF_WIDTH; 3];
            e[AXIS[axis(row)].0] = t.sprite_height[row] * 0.5;
            e
        };
        let meets = |lo: [f64; 3], hi: [f64; 3], row: usize| {
            let (p, e) = (t.pos[row], extent(row));
            let mlo = [p[0] - e[0], p[1] - e[1], p[2] - e[2]];
            let mhi = [p[0] + e[0], p[1] + e[1], p[2] + e[2]];
            overlaps(lo, hi, mlo, mhi)
        };
        self.walked.clear();
        let reach = WALK_MAX_SPEED * elapsed;
        for &row in &self.moved {
            let row = row as usize;
            let s = self.step[row];
            let by = if framed {
                // `norm(step - (step . up) * up)`, in its floor plane.
                let up = SPRITE_UPS[axis(row)];
                let along = (s[0] * up[0] + s[1] * up[1]) + s[2] * up[2];
                let d: [f64; 3] = std::array::from_fn(|a| s[a] - along * up[a]);
                ((d[0] * d[0] + d[1] * d[1]) + d[2] * d[2]).sqrt()
            } else {
                det::hypot(s[0], s[2])
            };
            // (One far away takes a long step now and then.)
            if t.is_live(row) && by > WALK_MIN && by < reach * ai.strides(row) {
                self.walked.push(row);
            }
        }
        let soma = &mut physics.soma;
        let mut moving = std::mem::take(&mut self.rows);
        soma.moving_rows(&mut moving);
        if moving.is_empty() && self.walked.is_empty() {
            self.touching.clear();
            self.rows = moving;
            return;
        }
        self.passes += 1;
        // `_overlapping` of the moving bodies against the live monsters,
        // then of every solid body against the monsters that walked.
        self.pairs.clear();
        let wide = HALF_WIDTH.max(ai.half_tallest()) + 1.0;
        for &body in &moving {
            let (lo, hi) = soma.row_box(body);
            let (from, to) = ([lo[0] - wide, lo[2] - wide], [hi[0] + wide, hi[2] + wide]);
            ai.standing_in(from, to, |row| {
                if t.is_live(row) && meets(lo, hi, row) {
                    self.pairs.push((body, row));
                }
            });
        }
        if !self.walked.is_empty() {
            // Those that walked, by the cells their boxes are over: each body
            // asks the cells it is over.
            let cells = |lo: [f64; 2], hi: [f64; 2]| {
                let [x0, z0, x1, z1] =
                    [lo[0], lo[1], hi[0], hi[1]].map(|v| (v / WALKER_CELL).floor() as i64);
                (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| (x, z)))
            };
            self.walkers.clear();
            for &row in &self.walked {
                let (p, e) = (t.pos[row], extent(row));
                for cell in cells([p[0] - e[0], p[2] - e[2]], [p[0] + e[0], p[2] + e[2]]) {
                    self.walkers.entry(cell).or_default().push(row);
                }
            }
            soma.solid_rows(&mut moving);
            for &body in &moving {
                let (lo, hi) = soma.row_box(body);
                for cell in cells([lo[0], lo[2]], [hi[0], hi[2]]) {
                    for &row in self.walkers.get(&cell).into_iter().flatten() {
                        if meets(lo, hi, row) {
                            self.pairs.push((body, row));
                        }
                    }
                }
            }
        }
        self.rows = moving;
        self.pairs.sort_unstable();
        self.pairs.dedup();
        let mut touching = std::mem::take(&mut self.now_touching);
        touching.clear();
        if !self.pairs.is_empty() {
            self.pairs_met += self.pairs.len() as u64;
            let pairs = std::mem::take(&mut self.pairs);
            for &(body, row) in &pairs {
                let monster = ai.table.monsters[row];
                if dead(cx, monster) {
                    continue;
                }
                let s = self.step[row];
                let time = elapsed * ai.strides(row);
                let mvel = [s[0] / time, s[1] / time, s[2] / time];
                let (mass, flying, g) = (ai.table.mass[row], ai.table.flying[row], ai.table.g[row]);
                // (As the pass began.)
                let axis = framed && g.active;
                let mut extent = [HALF_WIDTH; 3];
                let k = if axis { AXIS[g.axis as usize].0 } else { 1 };
                extent[k] = ai.table.sprite_height[row] * 0.5;
                let up = axis.then(|| SPRITE_UPS[g.axis as usize]);
                if self.meet(
                    ai, cx, physics, body, row, monster, extent, mvel, up, mass, flying,
                ) {
                    touching.push((body, monster));
                }
            }
            self.pairs = pairs;
        }
        // Pairs come in ascending (body, row) order, but rows and handles
        // do not sort alike: kept sorted for the lookups.
        touching.sort_unstable();
        self.now_touching = std::mem::replace(&mut self.touching, touching);
    }

    /// `_meet(soma, body, row, monster, extent, mvel)`: the body and the
    /// monster in table row `row`; true if they are in contact.
    #[allow(clippy::too_many_arguments)]
    fn meet(
        &mut self,
        ai: &mut MonsterAi,
        cx: &mut Cx<'_>,
        physics: &mut PropPhysics,
        body: usize,
        row: usize,
        monster: Handle,
        extent: [f64; 3],
        mvel: [f64; 3],
        up: Option<[f64; 3]>,
        mmass: f64,
        flying: bool,
    ) -> bool {
        if self.lifts.busy() && self.lifts.has(monster, physics.entity(body)) {
            return false; // in its own hands
        }
        let centre = match cx.world.things.row(monster) {
            Some(r) => cx.world.things.pos[r].to_array(),
            None => return false,
        };
        let grid: &SpatialGrid = cx.grid;
        physics
            .soma
            .meet_box(&[body], centre, extent, &mut self.met);
        let (n, depth) = self.met[0];
        if !(depth > 0.0) {
            return false;
        }
        let state = physics.soma.row_state(body);
        let (vel, mass, heavy, blame) = (state.velocity, state.mass, state.heavy, state.blame);
        let rel = [vel[0] - mvel[0], vel[1] - mvel[1], vel[2] - mvel[2]];
        let closing = ddot(&rel, &n);
        let first = self.touching.binary_search(&(body, monster)).is_err();
        let source = if blame {
            None
        } else {
            Some(physics.soma.row_centre(body))
        };
        let by = physics.by(body);
        let at = physics.soma.row_centre(body);
        if first && closing > 0.0 {
            // Deviation (owner, 2026-12-27): by how fast the body itself comes,
            // so nobody is hurt by running into one that stands there.
            let damage = impact_damage(mass, closing.min(ddot(&vel, &n)));
            let blow = Blow::new("impact", by).from(at);
            if damage > 0 && hurt(ai, cx, monster, damage, blame, source, blow) {
                return true;
            }
        }
        let speed = ddot(&vel, &n);
        let mvel_n = ddot(&mvel, &n);
        if mvel_n < 0.0 && n[1].abs() < 0.7 && up.is_none() && !flying {
            self.leant = true;
            self.lifts.leans(ai, cx, physics, body, monster);
        }
        if heavy
            && speed > CRUSH_SPEED
            && pinned(&mut physics.soma, grid, body, centre, extent, n, depth)
        {
            hurt(
                ai,
                cx,
                monster,
                CRUSH_DAMAGE,
                blame,
                source,
                Blow::new("crush", by).from(at),
            );
            return true;
        }
        if heavy {
            if speed > 0.0 || mvel_n < 0.0 {
                // It shoves the monster out of its way -- held off it
                // instead where the monster has nowhere to go.
                if !shove(ai, cx, monster, row, n, depth, flying, up) {
                    physics.meet_monster_deferred(cx.world, grid, body, n, 0.0, depth);
                }
            }
            return true;
        }
        let is_pinned = pinned(&mut physics.soma, grid, body, centre, extent, n, depth);
        if closing > 0.0 {
            // Momentum shared: the two go on together at the speed it gives.
            let mut shared = if is_pinned {
                0.0
            } else {
                closing * mass / (mass + mmass)
            };
            if shared > 0.0 {
                let rise = match up {
                    None => n[1],
                    Some(u) => ddot(&n, &u),
                };
                if rise.abs() > 0.7 {
                    // From above or below (along its up): a flyer gives way
                    // (a shove is across the floor); a walker stands on its
                    // floor.
                    if !(flying && shove(ai, cx, monster, row, n, depth, true, up)) {
                        shared = 0.0;
                    }
                } else {
                    match up {
                        // Stood along y: its floor plane is x/z.
                        Some(u) if u[1] == 0.0 => {
                            let flat: [f64; 3] = std::array::from_fn(|a| n[a] - rise * u[a]);
                            self.knock(ai, monster, row, flat, shared);
                        }
                        _ => ai.knock_back(monster, n[0], n[2], shared),
                    }
                }
            }
            physics.meet_monster_deferred(cx.world, grid, body, n, mvel_n + shared, depth);
        } else {
            // The monster walked into it: pushed by momentum, out of its way.
            let away = -mvel_n;
            let mut flat = match up {
                None => [-n[0], 0.0, -n[2]],
                Some(u) => {
                    // In its floor plane.
                    let along = ddot(&n, &u);
                    std::array::from_fn(|a| along * u[a] - n[a])
                }
            };
            let length = norm_ddot(&flat);
            if length > 1e-6 && away > 0.0 {
                flat = flat.map(|v| v / length);
                physics.pushed_by_monster_deferred(
                    cx.world,
                    grid,
                    body,
                    flat,
                    push_speed(away, mass, mmass),
                    depth,
                );
            } else {
                physics.meet_monster_deferred(cx.world, grid, body, n, 0.0, depth);
            }
        }
        true
    }
}

impl MonsterPhysics {
    /// `_knock(monster, row, flat, speed)`: shove the row's monster, stood
    /// sideways by a gravity volume, at `speed` along `flat` (in its floor
    /// plane): slid by [`MonsterPhysics::slide`], or drifting in zero-g.
    fn knock(
        &mut self,
        ai: &mut MonsterAi,
        monster: Handle,
        row: usize,
        flat: [f64; 3],
        speed: f64,
    ) {
        let length = norm_ddot(&flat);
        if length < 1e-6 || speed <= 0.0 {
            return;
        }
        let k = speed / length;
        let v = flat.map(|c| c * k);
        if !ai.g_may_walk(row) {
            // Drifts on (`MonsterGravity.fall`).
            let g = &mut ai.table.g[row];
            for a in 0..3 {
                g.vel[a] += v[a];
            }
            return;
        }
        match self.slides.iter_mut().find(|e| e.0 == monster) {
            Some(e) => {
                for a in 0..3 {
                    e.1[a] += v[a];
                }
            }
            None => self.slides.push((monster, v)),
        }
    }

    /// `_slide(elapsed)`: slide every sideways-stood shoved monster on by
    /// `elapsed`'s share of its shove, in its floor plane, stopping at what
    /// it meets, as `MonsterAI._apply_knockback` slides the rest.
    fn slide(&mut self, ai: &mut MonsterAi, cx: &mut Cx<'_>, elapsed: f64) {
        let decay = det::exp(-KNOCKBACK_DRAG * elapsed);
        let mut slides = std::mem::take(&mut self.slides);
        slides.retain_mut(|entry| {
            let (monster, mut v) = *entry;
            let Some(r) = cx.world.things.row(monster) else {
                return false;
            };
            let p = &cx.world.things.props[r];
            let flag = |k: &str| p.get(k).is_some_and(Value::truthy);
            let t = &ai.table;
            let row = match t.row_of.get(&monster) {
                Some(&row) if row < t.count && t.monsters[row] == monster && t.g[row].active => row,
                _ => return false,
            };
            if flag("dead") || cx.world.things.hidden(r) || !v.iter().all(|c| c.is_finite()) {
                return false;
            }
            // In steps no longer than the wall margin, as the knockback.
            let reach = norm_ddot(&v) * elapsed;
            let steps = 1.max(KNOCKBACK_MAX_STEPS.min((reach / MONSTER_WALL_MARGIN).ceil() as i64));
            let scale = if reach > 0.0 {
                1.0f64.min(MONSTER_WALL_MARGIN * steps as f64 / reach)
            } else {
                1.0
            };
            let f = elapsed * scale / steps as f64;
            let mut step = Vec3::new((v[0] * f) as f32, (v[1] * f) as f32, (v[2] * f) as f32);
            let at = cx.world.things.pos[r].to_array();
            let mut pos = Vec3::new(at[0] as f32, at[1] as f32, at[2] as f32);
            let start = pos;
            for _ in 0..steps {
                let Some(moved) = ai.gravity_try_step(cx.grid, row, pos, step) else {
                    v = v.map(|c| c * 0.0);
                    break;
                };
                if moved.x == pos.x {
                    v[0] = 0.0;
                    step.x = 0.0;
                }
                if moved.y == pos.y {
                    v[1] = 0.0;
                    step.y = 0.0;
                }
                if moved.z == pos.z {
                    v[2] = 0.0;
                    step.z = 0.0;
                }
                pos = moved;
            }
            if pos != start {
                if ai.table.flying[row] {
                    pos = ai.gravity_floor_clamp(cx.grid, row, pos);
                }
                let out = [pos.x as f64, pos.y as f64, pos.z as f64];
                cx.world
                    .set_thing_pos(monster, fio_math::DVec3::new(out[0], out[1], out[2]));
                ai.table.put(row, out);
            }
            v = v.map(|c| c * decay);
            entry.1 = v;
            ddot(&v, &v) >= KNOCKBACK_MIN_SPEED * KNOCKBACK_MIN_SPEED
        });
        self.slides = slides;
    }
}

/// `_overlapping`'s test of one body box against one monster box.
#[inline]
fn overlaps(blo: [f64; 3], bhi: [f64; 3], mlo: [f64; 3], mhi: [f64; 3]) -> bool {
    (0..3).all(|k| blo[k] <= mhi[k] && bhi[k] >= mlo[k])
}

fn dead(cx: &Cx<'_>, monster: Handle) -> bool {
    cx.world
        .things
        .row(monster)
        .and_then(|r| cx.world.things.props[r].get("dead"))
        .is_some_and(Value::truthy)
}

/// `_pinned(soma, body, centre, extent, n, depth)`: whether the monster at
/// `centre` has nothing to give along `n`: a wall, floor or ceiling, or
/// another heavy body, `depth` further on.
fn pinned(
    soma: &mut Soma,
    grid: &SpatialGrid,
    body: usize,
    centre: [f64; 3],
    extent: [f64; 3],
    n: [f64; 3],
    depth: f64,
) -> bool {
    let shift = n.map(|v| v * (depth + 1.0));
    let mut inset = [PIN_INSET; 3];
    // `np.argmax(np.abs(n))`: the first largest.
    let mut k = 0;
    for a in 1..3 {
        if n[a].abs() > n[k].abs() {
            k = a;
        }
    }
    inset[k] = 0.0;
    let lo: [f64; 3] = std::array::from_fn(|a| centre[a] - extent[a] + inset[a] + shift[a]);
    let hi: [f64; 3] = std::array::from_fn(|a| centre[a] + extent[a] - inset[a] + shift[a]);
    Soma::box_in_world(grid, lo, hi, Some(PASS_MONSTERS)) || soma.heavy_in_box(lo, hi, Some(body))
}

/// `_shove(monster, row, n, depth, flying)`: put the monster out of a heavy
/// body along `n` by `depth`: across the floor for a walker, any way for a
/// flyer. False if a wall (or, going down, the floor) is in the way.
#[allow(clippy::too_many_arguments)]
fn shove(
    ai: &mut MonsterAi,
    cx: &mut Cx<'_>,
    monster: Handle,
    row: usize,
    n: [f64; 3],
    depth: f64,
    flying: bool,
    up: Option<[f64; 3]>,
) -> bool {
    if let Some(up) = up {
        return shove_along(ai, cx, monster, row, n, depth, flying, up);
    }
    let Some(r) = cx.world.things.row(monster) else {
        return false;
    };
    let [x, y, z] = cx.world.things.pos[r].to_array();
    let (dx, mut dy, dz) = (
        n[0] * (depth + 1.0),
        n[1] * (depth + 1.0),
        n[2] * (depth + 1.0),
    );
    if !flying {
        if det::hypot(dx, dz) < 1e-6 {
            return false;
        }
        dy = 0.0;
    }
    let (mut nx, mut ny, mut nz) = (x + dx, y + dy, z + dz);
    if ai.overlaps_wall(cx, nx, ny, nz) || ai.slope_stops(cx, monster, [x, y, z], [nx, ny, nz]) {
        return false;
    }
    if flying {
        let at = ai.floor_clamp(cx, monster, Vec3::new(nx as f32, ny as f32, nz as f32));
        if dy < 0.0 && at.y as f64 > ny + 0.5 {
            return false; // the floor is in the way
        }
        nx = at.x as f64;
        ny = at.y as f64;
        nz = at.z as f64;
    }
    cx.world
        .set_thing_pos(monster, fio_math::DVec3::new(nx, ny, nz));
    ai.table.put(row, [nx, ny, nz]);
    true
}

/// `_shove_along(monster, row, n, depth, flying, up)`: [`shove`] for a row
/// stood along `up` by a gravity volume: within its floor plane for a
/// walker, its body and floor along `up`.
#[allow(clippy::too_many_arguments)]
fn shove_along(
    ai: &mut MonsterAi,
    cx: &mut Cx<'_>,
    monster: Handle,
    row: usize,
    n: [f64; 3],
    depth: f64,
    flying: bool,
    up: [f64; 3],
) -> bool {
    let Some(r) = cx.world.things.row(monster) else {
        return false;
    };
    let pos = cx.world.things.pos[r].to_array();
    let mut d = n.map(|c| c * (depth + 1.0));
    if !flying {
        let along = ddot(&d, &up);
        d = std::array::from_fn(|a| d[a] - along * up[a]);
        if norm_ddot(&d) < 1e-6 {
            return false;
        }
    }
    let mut new: [f64; 3] = std::array::from_fn(|a| pos[a] + d[a]);
    if ai.gravity_blocked(cx.grid, row, new) {
        return false;
    }
    if flying {
        let at = ai.gravity_floor_clamp64(cx.grid, row, new);
        if ddot(&d, &up) < 0.0 && ddot(&at, &up) > ddot(&new, &up) + 0.5 {
            return false; // its floor is in the way
        }
        new = at;
    }
    cx.world
        .set_thing_pos(monster, fio_math::DVec3::new(new[0], new[1], new[2]));
    ai.table.put(row, new);
    true
}

/// `_hurt(monster, damage, blame, source)`: `damage` to the monster from a
/// body; true if it died of it.
fn hurt(
    ai: &mut MonsterAi,
    cx: &mut Cx<'_>,
    monster: Handle,
    damage: i64,
    blame: bool,
    source: Option<[f64; 3]>,
    blow: Blow,
) -> bool {
    let source = if blame {
        Some(cx.player.pos64())
    } else {
        source
    };
    if !ai.apply_monster_damage(cx, monster, damage, None, source, blow) {
        return false;
    }
    let Some(r) = cx.world.things.row(monster) else {
        return false;
    };
    if cx.world.things.props[r]
        .get("dead")
        .is_some_and(Value::truthy)
    {
        return true;
    }
    if blame {
        // The player's doing, as a blast the player set off: it turns on
        // the player.
        cx.world.remove_thing_property(monster, "_aggro_target");
        cx.world
            .set_thing_property(monster, "awake", Value::Bool(true));
    }
    false
}
