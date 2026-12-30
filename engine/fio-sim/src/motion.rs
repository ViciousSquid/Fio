//! Where moving things are drawn between ticks.
//!
//! The camera is drawn between the last two ticks by the unspent part of a
//! tick ([`PlaySession::render_eye_of`]). What it looks at is drawn at the
//! same moment, from the table here: a row for each thing and brush that
//! moved in its last step, with the pose it was drawn at when the step was
//! taken, the pose the step gave it, and the ticks it has to get there. The
//! simulation neither reads nor waits for any of it.
//!
//! | what | its step | drawn over | behind the camera's moment |
//! |---|---|---|---|
//! | mover, door, lift, path; light, decal, portal or group they carry; cutscene actor | every tick | that tick | nothing |
//! | projectile | every tick | that tick | nothing |
//! | monster | at the start of its 2 ticks (4, 12: `fio_ai::pace`) | all of them | nothing |
//! | physics Prop or brush | at the end of its 2 ticks | the next 2 | one tick |
//! | what a player holds | its own | its own | nothing: it goes with the drawn eye |
//!
//! A body's step is known only once its two ticks are over, so it is a tick
//! late; and a monster on a lift knows of the lift's place only every other
//! tick. Neither may slide on what it stands on, so what stands on a moving
//! brush is drawn from where that brush is *drawn* ([`By::Ride`]; of a body the
//! step says which that is, [`Motion::ridden`]), and what a
//! player holds from that player's drawn eye ([`By::Held`]): only its own
//! movement on the lift, or in the hands, is blended.
//!
//! A step begins where the thing was drawn, not where the last one ended. So
//! nothing jumps when a step comes early (a monster that comes near and
//! steps more often), or when something gets on a lift or is picked up. What
//! is *put* somewhere (a teleport, a portal, a respawn, a park or a return,
//! further than [`PUT_THERE`] a tick) is drawn there at once.
//!
//! Written at the end of every tick ([`Motion::after_tick`],
//! [`Motion::after_monsters`]) from the lists the tick leaves: what the
//! mover table tells ([`MoverRuntime::moved_since`]), Soma's `stepped`, the things journal. What did not move is
//! not looked at. Worked out once a frame ([`PlaySession::place_things`]);
//! the entity table, the lights, the effects, the decals, the portals and
//! the moving brushes read that. A frame that falls just on a tick (a
//! `--frames` run, one tick a frame) has no part of a tick to blend by:
//! everything is drawn as the tick left it, as it always was.

use std::sync::atomic::{AtomicU64, Ordering};

use fio_geometry::placement::Runtime;
use fio_math::det;
use fio_physics::grid::scenery_index;
use fio_physics::rigid::{self, qmul, Quat, UNTURNED};
use fio_physics::{MoverRuntime, SpatialGrid};
use fio_prof::tally;
use fio_world::change_log::ChangeLog;
use fio_world::fasthash::FastMap;
use fio_world::journal::{Cursor, Drained, MOVED, VISIBILITY};
use fio_world::spatial::{TIER_DORMANT, TIER_NEAR};
use fio_world::{Handle, Kind, ObjectRef, World};

use crate::brush_bodies::BrushPoses;
use crate::movers::MoverTable;
use crate::players::MAX_PLAYERS;
use crate::session::{eye_of, Eye, PlaySession, PUT_THERE, TICK_DT};

type V3 = [f64; 3];

/// Ticks to a Soma step and to a near monster's.
const STEP: u32 = 2;
/// How near a mover's top a foot is on it, besides what the mover moved.
const ON_IT: f64 = 4.0;
const NONE: u32 = u32::MAX;

fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mix(a: V3, b: V3, t: f64) -> V3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
fn turned(q: Quat, v: V3) -> V3 {
    if q == UNTURNED {
        return v;
    }
    rigid::qmat(q).map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}
fn back(q: Quat) -> Quat {
    [q[0], -q[1], -q[2], -q[3]]
}
fn about(axis: V3, radians: f64) -> Quat {
    let n = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    if radians == 0.0 || n < 1e-9 {
        return UNTURNED;
    }
    let s = det::sin(radians * 0.5) / n;
    [
        det::cos(radians * 0.5),
        axis[0] * s,
        axis[1] * s,
        axis[2] * s,
    ]
}
/// From one turn to another by the shorter way, as `Soma::render_poses`.
fn between(a: Quat, b: Quat, t: f64) -> Quat {
    if a == b {
        return b;
    }
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    let b = if dot < 0.0 { b.map(|x| -x) } else { b };
    let q: Quat = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    q.map(|x| x / l)
}
/// From one angle (degrees) to another by the shorter way.
fn degrees_between(a: f64, b: f64, t: f64) -> f64 {
    let mut d = (b - a) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    b - d * (1.0 - t)
}
fn far(a: V3, b: V3, ticks: u32) -> bool {
    let most = PUT_THERE * f64::from(ticks);
    // (Not a number is far too.)
    !(0..3).all(|k| (a[k] - b[k]).abs() < most)
}

/// A place and a turn. A body's is its centre, any other thing's its origin.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    at: V3,
    q: Quat,
}

impl Pose {
    fn at(at: V3) -> Pose {
        Pose { at, q: UNTURNED }
    }
    fn of(rt: &Runtime) -> Pose {
        Pose {
            at: rt.centre,
            q: about(rt.axis, rt.angle.to_radians()),
        }
    }
    fn to(self, b: Pose, t: f64) -> Pose {
        Pose {
            at: mix(self.at, b.at, t),
            q: between(self.q, b.q, t),
        }
    }
    /// `p`, which stood so to `from`, standing so to this.
    fn carry(self, from: Pose, p: Pose) -> Pose {
        if self == from {
            return p;
        }
        let q = qmul(self.q, back(from.q));
        Pose {
            at: add(self.at, turned(q, sub(p.at, from.at))),
            q: qmul(q, p.q),
        }
    }
}

fn runtime_between(a: &Runtime, b: &Runtime, t: f64) -> Runtime {
    let centre = mix(a.centre, b.centre, t);
    let (axis, angle) = if a.axis == b.axis || a.angle == 0.0 {
        (b.axis, degrees_between(a.angle, b.angle, t))
    } else if b.angle == 0.0 {
        (a.axis, degrees_between(a.angle, b.angle, t))
    } else {
        let q = between(Pose::of(a).q, Pose::of(b).q, t);
        let t = fio_physics::soma::Soma::transform(centre, q);
        ([t[3], t[4], t[5]], t[6])
    };
    Runtime {
        centre,
        axis,
        angle,
    }
}

/// What a row's two poses are measured by.
#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    World,
    /// The moving brush it stands on or is fixed to, and where that was then:
    /// the poses are in the world as it was with the brush there.
    Ride(Handle, Pose),
    /// The eye of the player at this place, whose hands it is in.
    Held(usize),
    /// A Prop: the fire on a burning barrel.
    Follow(Handle),
}

impl By {
    fn same(&self, b: &By) -> bool {
        match (self, b) {
            (By::Held(a), By::Held(b)) => a == b,
            (By::Follow(a), By::Follow(b)) => a == b,
            _ => false,
        }
    }
}

/// Something on its way from where it was drawn to where its last step put it.
#[derive(Clone, Copy, Debug)]
struct Row {
    who: ObjectRef,
    from: Pose,
    to: Pose,
    by: By,
    /// What it was last found to ride, and in which step of the bodies.
    rode: Option<(Handle, u64)>,
    /// A body's centre from its origin, in its own frame.
    offset: V3,
    /// Its turn is its body's; otherwise `q` is only what turns it on from
    /// how its record has it.
    body: bool,
    since: u64,
    ticks: u32,
}

impl Row {
    fn part(&self, tick: u64, u: f64) -> f64 {
        (((tick - self.since) as f64 + u) / f64::from(self.ticks)).min(1.0)
    }
}

/// A brush the mover table moved this tick.
#[derive(Clone, Copy, Debug)]
struct Moving {
    brush: Handle,
    from: Runtime,
    to: Runtime,
    /// Its half extents unturned, and how far from its centre a thing that
    /// stands on it may be.
    half: V3,
    reach: f64,
    /// A model's collision: nothing is drawn of it.
    model: bool,
}

/// How many of [`Motion::generation`]'s lowest bits say how far the
/// simulation has gone on since the last [`Motion::place`].
const AHEAD: u32 = 8;
/// The first version of each session's log: none is a place in another's.
static SESSIONS: AtomicU64 = AtomicU64::new(1);

/// What is known of the thing in a slot.
#[derive(Clone, Copy, Debug)]
struct Slot {
    gen: u32,
    /// Its row in [`Motion::rows`], or [`NONE`].
    row: u32,
    /// Where it was at the last look.
    at: V3,
    /// The tick it was last put somewhere.
    put: u64,
}

const EMPTY: Slot = Slot {
    gen: NONE,
    row: NONE,
    at: [0.0; 3],
    put: 0,
};

/// Where a thing is drawn this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    /// Its origin, and how far that is from where the tick has it.
    pub at: V3,
    pub shift: V3,
    /// A body's turn; of anything else, the turn on from its record's.
    pub q: Quat,
    pub body: bool,
}

impl Drawn {
    /// A direction its record gives, turned as it is drawn. (Not a body's,
    /// whose turn is its own.)
    pub fn turned(&self, v: V3) -> V3 {
        match self.body {
            true => v,
            false => turned(self.q, v),
        }
    }
}

/// The table: see the module.
#[derive(Clone, Debug, Default)]
pub struct Motion {
    /// Ticks taken in. (The session's own count stands still in no tick, but
    /// is a saved game's.)
    tick: u64,
    cursor: Option<Cursor>,
    /// By thing slot.
    slots: Vec<Slot>,
    rows: Vec<Row>,
    brush_rows: FastMap<Handle, u32>,
    movers: Vec<Moving>,
    /// The mover table's generation at the last look.
    told: Option<u64>,
    mover_rows: FastMap<Handle, u32>,
    /// Each brush the mover table has ever moved, where it is.
    known: FastMap<Handle, Runtime>,
    /// Around all of `movers`, for what may stand on one.
    around: Option<(V3, V3)>,
    /// The tick turned the Rotate animations, whose clock was then at this.
    turned: bool,
    turned_at: Option<f64>,
    /// The tick moved the projectiles.
    pub(crate) flew: bool,
    /// Put somewhere in this tick.
    cuts: Vec<ObjectRef>,
    /// The players' eyes at the last tick, and as drawn when it was taken:
    /// where they were a tick before, by whatever has moved them since (a
    /// lift too: `PlayerSlot::prev_eye_pos` leaves that out).
    eyes: [Option<Eye>; MAX_PLAYERS],
    began: [Option<Eye>; MAX_PLAYERS],
    /// What of this tick's movement the drawn eye has still to make in the
    /// next: half of what Soma's step moved the player by, whose bodies are
    /// drawn over two ticks.
    owed: [V3; MAX_PLAYERS],
    /// How far Soma's bodies carried or shoved each this tick.
    pub(crate) shoved: [V3; MAX_PLAYERS],
    /// How far what each stands on turned them this tick (radians).
    pub(crate) spun: [f64; MAX_PLAYERS],
    /// Went through a portal, or was put back in the game.
    pub(crate) through: [bool; MAX_PLAYERS],
    /// What each holds.
    held: [Option<ObjectRef>; MAX_PLAYERS],
    steps: u64,
    // -- this frame --
    /// The part of a tick everything is drawn at; `None`: as the tick left it.
    part: Option<f64>,
    drawn: Vec<Drawn>,
    /// The brushes drawn away from where the tick left them, and where; and
    /// scratch for the same.
    between: FastMap<Handle, Runtime>,
    last: FastMap<Handle, Runtime>,
    /// The brushes drawn elsewhere than the frame before: what
    /// [`DrawnRuntime`] tells its readers of.
    elsewhere: ChangeLog<Handle>,
    /// The generations of the mover table and of the physics brushes' poses
    /// that is up to.
    placed: (u64, u64),
}

impl Motion {
    /// Draw everything where it is: a saved game was put over the world.
    pub(crate) fn reset(&mut self) {
        self.drop_rows();
        self.movers.clear();
        self.mover_rows.clear();
        self.turned = false;
        self.slots.clear();
        self.cuts.clear();
        self.eyes = [None; MAX_PLAYERS];
        self.owed = [[0.0; 3]; MAX_PLAYERS];
        self.part = None;
        self.between.clear();
        self.elsewhere.all();
    }

    pub(crate) fn detach(&mut self, world: &mut World) {
        if let Some(c) = self.cursor.take() {
            world.unsubscribe_things(c);
        }
        self.reset();
    }

    fn drop_rows(&mut self) {
        self.rows.clear();
        self.drawn.clear();
        self.brush_rows.clear();
        self.slots.iter_mut().for_each(|s| s.row = NONE);
    }

    /// `who` went from one place to another without passing between.
    pub(crate) fn cut(&mut self, who: ObjectRef) {
        self.cuts.push(who);
    }

    /// Something put thing `h` somewhere in the tick being made. What a
    /// game's code puts a little further on every tick is moving.
    pub(crate) fn placed(&mut self, h: Handle) {
        self.placed_at(h, self.tick + 1);
    }

    fn placed_at(&mut self, h: Handle, tick: u64) {
        let Some(s) = self.slots.get_mut(h.slot as usize) else {
            return;
        };
        let before = std::mem::replace(&mut s.put, tick);
        if before + 1 < tick {
            self.cuts.push(ObjectRef::Thing(h));
        }
    }

    // -- a tick ----------------------------------------------------------------

    /// At the end of the logic tick, before the monsters step.
    pub(crate) fn after_tick(&mut self, s: &mut PlaySession, world: &mut World) {
        fio_prof::scope!("motion");
        tally::stage("drawn between ticks");
        self.tick += 1;
        let tick = self.tick;
        for (place, p) in s.players.iter().enumerate() {
            let now = eye_of(&p.body);
            let mut began = now;
            // (Another place, another player: the last has left.)
            let put = std::mem::take(&mut self.through[place]) || p.teleported;
            let shoved = std::mem::take(&mut self.shoved[place]).map(|d| d * 0.5);
            let shoved = if put || far(shoved, [0.0; 3], 1) {
                [0.0; 3]
            } else {
                shoved
            };
            let owed = std::mem::replace(&mut self.owed[place], shoved);
            if let Some(was) = self.eyes[place].filter(|_| !put) {
                for (at, was) in began.pos.iter_mut().zip(sub(was.pos, owed)) {
                    if (*at - was).abs() < PUT_THERE {
                        *at = was;
                    }
                }
                began.angle -= self.spun[place];
            }
            (self.eyes[place], self.began[place]) = (Some(now), Some(began));
            self.held[place] = p.hands.held;
        }
        for place in s.players.len()..MAX_PLAYERS {
            (self.held[place], self.eyes[place]) = (None, None);
        }
        self.movers_moved(&s.gameplay.state.movers, &s.grid);
        for i in 0..s.gameplay.state.bodies_moved.len() {
            self.placed_at(s.gameplay.state.bodies_moved[i], tick);
        }
        // What had its last tick is where it is now.
        tally::rows(self.rows.len());
        for i in (0..self.rows.len()).rev() {
            let r = &self.rows[i];
            let (over, held) = (
                r.since + u64::from(r.ticks) < tick,
                self.held.contains(&Some(r.who)),
            );
            let gone = match r.by {
                // (In no hands any more, or in those of one who has left.)
                By::Held(place) => over && !held || self.eyes[place].is_none(),
                _ => over,
            };
            if gone {
                self.remove(i);
            }
        }
        self.cut_all();
        if self.steps != s.props.soma.physics_steps {
            self.steps = s.props.soma.physics_steps;
            self.bodies_stepped(s, world);
        }
        self.things_moved(s, world, false);
        // What is in a player's hands goes with their eye, moved or not.
        for place in 0..MAX_PLAYERS {
            let Some(who) = self.held[place] else {
                continue;
            };
            let row = self.row_of(who).map(|i| self.rows[i]);
            if row.is_none_or(|r| r.since != tick && r.by != By::Held(place)) {
                let row = match who {
                    ObjectRef::Thing(h) => world.things.row(h),
                    ObjectRef::Brush(_) => None,
                };
                if let Some((to, offset, body)) = pose_now(s, world, who, row) {
                    self.step(s, world, (who, row), to, to, offset, body, 1);
                }
            }
        }
        let turned_at = s.gameplay.state.rotations.pickup_clock;
        self.turned = self.turned_at.replace(turned_at) != Some(turned_at);
    }

    /// After the monsters' step.
    pub(crate) fn after_monsters(&mut self, s: &PlaySession, world: &mut World) {
        if self.cursor.is_none() {
            return;
        }
        fio_prof::scope!("motion");
        tally::stage("drawn between ticks");
        self.cut_all();
        self.things_moved(s, world, true);
    }

    fn movers_moved(&mut self, table: &MoverTable, grid: &SpatialGrid) {
        self.movers.clear();
        self.mover_rows.clear();
        self.around = None;
        let told = self.told.replace(table.generation());
        let moved = told.and_then(|told| table.moved_since(told));
        // (Play's first tick, or more than the list tells: whichever moved.)
        let moved = moved.unwrap_or_else(|| table.brushes().collect());
        tally::rows(moved.len());
        for brush in moved {
            // (A carried or turning model's collision is told of too. It is
            // not drawn, but bodies ride it.)
            let model = scenery_index(brush).is_some();
            let rest = table.rest_of(brush);
            if !model && rest.is_none() {
                continue;
            }
            let home = |centre| Runtime {
                centre,
                axis: [0.0, 1.0, 0.0],
                angle: 0.0,
            };
            let made = || match rest {
                Some(rest) => Some(home(rest[0])),
                None => grid.mover_home(grid.row_of(brush)?),
            };
            let now = MoverRuntime::runtime(table, brush);
            let to = now.or_else(|| rest.map(|rest| home(rest[1]))).or_else(made);
            let Some(to) = to else { continue };
            // (Never moved before: it stood where it was made.)
            let from = self.known.insert(brush, to);
            let from = from.or_else(made).unwrap_or(to);
            // (Told of twice, once a tick is as good.)
            if from == to {
                continue;
            }
            let next = self.movers.len() as u32;
            let i = *self.mover_rows.entry(brush).or_insert(next);
            if i != next {
                self.movers[i as usize].to = to;
                continue;
            }
            // (Just started, or put over by a saved game: not on its way.)
            let put = self.slots.is_empty();
            let from = if put || far(from.centre, to.centre, 1) {
                to
            } else {
                from
            };
            let half = rest.map_or([0.0; 3], |rest| rest[2]);
            let reach = half.iter().map(|h| h * h).sum::<f64>().sqrt() + 2.0 * ON_IT;
            self.movers.push(Moving {
                brush,
                from,
                to,
                half,
                reach,
                model,
            });
            if model {
                continue;
            }
            let (lo, hi) = self.around.unwrap_or(([f64::MAX; 3], [f64::MIN; 3]));
            self.around = Some((
                std::array::from_fn(|k| lo[k].min(to.centre[k] - reach)),
                std::array::from_fn(|k| hi[k].max(to.centre[k] + reach)),
            ));
        }
    }

    /// The bodies Soma's step moved.
    fn bodies_stepped(&mut self, s: &PlaySession, world: &World) {
        let (props, soma) = (&s.props, &s.props.soma);
        tally::rows(soma.stepped.len());
        for &i in &soma.stepped {
            if i >= soma.len() || soma.kinematic[i] {
                continue;
            }
            let who = match props.brushes[i] {
                Some(h) => ObjectRef::Brush(h),
                None => ObjectRef::Thing(props.things[i]),
            };
            if self.cuts.contains(&who) {
                continue;
            }
            let to = body_pose(s, i);
            let was = match (soma.prev_position.get(i), soma.prev_orientation.get(i)) {
                (Some(&at), Some(&q)) if soma.prev_valid => Pose { at, q },
                _ => to,
            };
            // (One that stood still in it may yet be on its way there; what
            // it goes with has gone on.)
            let by = self.row_of(who).map(|i| self.rows[i].by);
            if was != to || by.is_some_and(|by| by != By::World) {
                self.step(
                    s,
                    world,
                    (who, None),
                    to,
                    was,
                    soma.offset[i],
                    Some(i),
                    STEP,
                );
            }
        }
    }

    /// The things the journal says moved.
    fn things_moved(&mut self, s: &PlaySession, world: &mut World, monsters: bool) {
        let rows = match self.cursor {
            Some(c) if !self.slots.is_empty() => match world.drain_things(c) {
                Drained::Rows(rows) => Some(rows),
                Drained::Overflow => None,
            },
            _ => None,
        };
        let Some(rows) = rows else {
            // The first tick, a saved game, or too much to follow.
            match self.cursor {
                Some(c) => drop(world.drain_things(c)),
                None => self.cursor = Some(world.subscribe_things(MOVED | VISIBILITY)),
            }
            self.drop_rows();
            self.cuts.clear();
            tally::rows(world.things.len());
            for r in 0..world.things.len() {
                self.see(world.things.handle(r), world.things.pos[r].to_array());
            }
            // (Never empty: that says it is to be filled.)
            if self.slots.is_empty() {
                self.slots.push(EMPTY);
            }
            return;
        };
        tally::rows(rows.len());
        for (slot, flags) in rows {
            let Some(r) = world.things.slot_row(slot) else {
                // Gone, its row with it.
                if let Some(k) = self.slots.get_mut(slot as usize) {
                    let row = std::mem::replace(k, EMPTY).row;
                    if row != NONE {
                        self.remove(row as usize);
                    }
                }
                continue;
            };
            let (h, at) = (world.things.handle(r), world.things.pos[r].to_array());
            let who = ObjectRef::Thing(h);
            let old = self.slots.get(slot as usize).copied().unwrap_or(EMPTY);
            self.see(h, at);
            if old.gen != h.gen || flags & VISIBILITY != 0 || self.cuts.contains(&who) {
                // New, shown or hidden, or put there.
                if let Some(i) = self.row_of(who) {
                    self.remove(i);
                }
                continue;
            }
            if old.at == at {
                continue;
            }
            let row = self.row_of(who).map(|i| self.rows[i]);
            if row.is_some_and(|r| r.body && r.since == self.tick) {
                continue; // Soma's step
            }
            let ticks = match world.things.kinds[r] {
                Kind::Monster if monsters => {
                    let tier = world.things.tier_of(r).clamp(TIER_NEAR, TIER_DORMANT - 1);
                    STEP * fio_ai::pace::EVERY[usize::from(tier)] as u32
                }
                // The barrel's own step.
                Kind::Effect => STEP,
                _ => 1,
            };
            let Some((to, offset, body)) = pose_now(s, world, who, Some(r)) else {
                continue;
            };
            let was = Pose {
                at: add(to.at, sub(old.at, at)),
                q: to.q,
            };
            self.step(s, world, (who, Some(r)), to, was, offset, body, ticks);
        }
        self.cuts.clear();
    }

    /// `who` (and its row in the World, if it is a thing without a body), drawn
    /// at `was` if it has no row here, has stepped to `to` and is to be there
    /// in `ticks`.
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        s: &PlaySession,
        world: &World,
        (who, thing): (ObjectRef, Option<usize>),
        to: Pose,
        was: Pose,
        offset: V3,
        body: Option<usize>,
        ticks: u32,
    ) {
        let tick = self.tick;
        let at = self.row_of(who);
        let old = at.map(|i| self.rows[i]);
        let mut by = self.measure(s, world, (who, thing), &to, body);
        if by == By::World {
            // Still on what it stood on at the start of this tick.
            if let Some(Row {
                by: b @ By::Ride(..),
                since,
                ..
            }) = old
            {
                if since == tick {
                    by = b;
                }
            }
        }
        let mut from = match old {
            // A step already taken this tick goes on from where that began.
            Some(r) if r.by.same(&by) => match r.since == tick {
                true => r.from,
                false => r.from.to(r.to, r.part(tick, 0.0)),
            },
            _ => {
                let seen = old.map_or(was, |r| match r.since == tick {
                    true => self.in_world(&r, r.from, None),
                    false => self.in_world(&r, r.from.to(r.to, r.part(tick, 0.0)), None),
                });
                self.measured(&by, seen, None)
            }
        };
        let to = match by {
            // (Where the brush is now is what it is measured by.)
            By::Ride(..) | By::World => to,
            _ => self.measured(&by, to, Some(1.0)),
        };
        if far(from.at, to.at, ticks) {
            from = to;
        }
        if body.is_none() {
            from.q = to.q;
        }
        let row = Row {
            who,
            from,
            to,
            by,
            rode: body.and_then(|b| self.ridden(s, who, b)),
            offset,
            body: body.is_some(),
            since: tick,
            ticks,
        };
        match at {
            Some(i) => self.rows[i] = row,
            None => {
                let i = self.rows.len() as u32;
                self.rows.push(row);
                match who {
                    ObjectRef::Brush(h) => drop(self.brush_rows.insert(h, i)),
                    ObjectRef::Thing(h) => {
                        if self
                            .slots
                            .get(h.slot as usize)
                            .is_none_or(|s| s.gen != h.gen)
                        {
                            let at = world.things.row(h).map(|r| world.things.pos[r]);
                            self.see(h, at.map_or(to.at, |p| p.to_array()));
                        }
                        self.slots[h.slot as usize].row = i;
                    }
                }
            }
        }
    }

    /// What `who` at `to` goes with.
    fn measure(
        &self,
        s: &PlaySession,
        world: &World,
        (who, row): (ObjectRef, Option<usize>),
        to: &Pose,
        body: Option<usize>,
    ) -> By {
        if let Some(place) = self.held.iter().position(|h| *h == Some(who)) {
            return By::Held(place);
        }
        let row = match who {
            ObjectRef::Thing(_) if body.is_none() => row,
            _ => None,
        };
        if let (ObjectRef::Thing(h), Some(r)) = (who, row) {
            let kind = world.things.kinds[r];
            // (What it is fixed to stays the same: found at its first step.)
            if let (Kind::Decal | Kind::Portal, Some(row)) = (kind, self.row_of(who)) {
                if let By::Ride(brush, _) = self.rows[row].by {
                    return self.ride(brush);
                }
            }
            let fixed = match kind {
                Kind::Effect => {
                    let fires = &s.explosions.burning;
                    let on = fires.iter().find(|b| b.fire == Some(h));
                    return on.map_or(By::World, |b| By::Follow(b.prop));
                }
                Kind::Decal => s.gameplay.state.parenting.decal_mover(h),
                Kind::Portal => s.portals.mover_of(h),
                Kind::Monster => None,
                _ => return By::World,
            };
            if let Some(brush) = fixed {
                return self.ride(brush);
            }
        }
        if let Some(body) = body {
            return self
                .ridden(s, who, body)
                .map_or(By::World, |(on, _)| self.ride(on));
        }
        // (Nothing moves, or not near here: nearly always.)
        let Some((lo, hi)) = self.around else {
            return By::World;
        };
        if [0, 2].iter().any(|&k| to.at[k] < lo[k] || to.at[k] > hi[k]) {
            return By::World;
        }
        // A monster: by its feet.
        let Some(row) = row else {
            return By::World;
        };
        let tall = world.things.props[row].get("sprite_height");
        let tall = tall.and_then(fio_json::Value::as_f64).unwrap_or(128.0);
        let foot = [to.at[0], to.at[1] - tall * 0.5, to.at[2]];
        tally::rows(self.movers.len());
        let on = self.movers.iter().filter(|m| !m.model).find(|m| {
            let (half, c) = (m.half, m.to.centre);
            if (foot[0] - c[0]).abs() > m.reach || (foot[2] - c[2]).abs() > m.reach {
                return false;
            }
            let now = Pose::of(&m.to);
            let p = turned(back(now.q), sub(foot, now.at));
            let slack = ON_IT + 2.0 * (m.to.centre[1] - m.from.centre[1]).abs();
            p[0].abs() <= half[0] && p[2].abs() <= half[2] && (p[1] - half[1]).abs() <= slack
        });
        on.map_or(By::World, |m| self.ride(m.brush))
    }

    /// What the body `who` in row `body` rides, and the step of the bodies
    /// that said so. The step says which went with a mover
    /// ([`crate::props::PropPhysics::rides`]). One that is awake may hop a
    /// little on it, or on what lies under it, and is not named then: it
    /// goes with what it rests on, or with what it went with a step ago.
    fn ridden(&self, s: &PlaySession, who: ObjectRef, body: usize) -> Option<(Handle, u64)> {
        let (props, step) = (&s.props, s.props.soma.physics_steps);
        tally::lookup();
        if let Some(on) = props.rides(who) {
            return Some((on, step));
        }
        let under = props
            .soma
            .resting_on(body)
            .filter(|&u| u < props.soma.len());
        if let Some(on) = under.and_then(|u| props.rides(props.who(u))) {
            return Some((on, step));
        }
        let was = self.row_of(who)?;
        self.rows[was].rode.filter(|r| r.1 + 1 >= step)
    }

    fn ride(&self, brush: Handle) -> By {
        match self.mover_at(brush, 1.0) {
            Some(now) => By::Ride(brush, now),
            None => By::World,
        }
    }

    /// Where a brush of the mover table is drawn with `u` of a tick unspent.
    fn mover_at(&self, brush: Handle, u: f64) -> Option<Pose> {
        if let Some(&i) = self.mover_rows.get(&brush) {
            let m = &self.movers[i as usize];
            return Some(Pose::of(&runtime_between(&m.from, &m.to, u)));
        }
        self.known.get(&brush).map(Pose::of)
    }

    /// `p`, in the world as it is drawn as this tick is taken (`now`: as the
    /// tick left it), as `by` measures it.
    fn measured(&self, by: &By, p: Pose, now: Option<f64>) -> Pose {
        match *by {
            By::World => p,
            By::Ride(brush, then) => {
                let drawn = self.mover_at(brush, now.unwrap_or(0.0));
                drawn.map_or(p, |d| then.carry(d, p))
            }
            By::Held(place) => {
                let eyes = if now.is_some() {
                    &self.eyes
                } else {
                    &self.began
                };
                eyes[place].map_or(p, |e| View::of(&e).seen(p))
            }
            By::Follow(h) => {
                let shift = match now {
                    Some(_) => [0.0; 3],
                    None => self.shift_at(h, 0.0),
                };
                let at = self.slots.get(h.slot as usize).map_or([0.0; 3], |s| s.at);
                Pose {
                    at: sub(p.at, add(at, shift)),
                    q: p.q,
                }
            }
        }
    }

    /// Where a pose measured by `r.by` is drawn: `frame` (the eyes drawn, and
    /// the part of the tick), or as this tick is taken.
    fn in_world(
        &self,
        r: &Row,
        p: Pose,
        frame: Option<(&[Option<Eye>; MAX_PLAYERS], f64)>,
    ) -> Pose {
        let u = frame.map_or(0.0, |f| f.1);
        match r.by {
            By::World => p,
            By::Ride(brush, then) => self.mover_at(brush, u).map_or(p, |d| d.carry(then, p)),
            By::Held(place) => {
                let eyes = frame.map_or(&self.began, |f| f.0);
                eyes[place].map_or(p, |e| View::of(&e).out(p))
            }
            By::Follow(h) => {
                let at = self.slots.get(h.slot as usize).map_or([0.0; 3], |s| s.at);
                Pose {
                    at: add(p.at, add(at, self.shift_at(h, u))),
                    q: p.q,
                }
            }
        }
    }

    /// How far from where it is thing `h` is drawn, `u` into the tick. (Only
    /// for what a fire is on, which no hands hold.)
    fn shift_at(&self, h: Handle, u: f64) -> V3 {
        let Some(r) = self.row_of(ObjectRef::Thing(h)).map(|i| self.rows[i]) else {
            return [0.0; 3];
        };
        if !matches!(r.by, By::World | By::Ride(..)) {
            return [0.0; 3];
        }
        let p = self.in_world(
            &r,
            r.from.to(r.to, r.part(self.tick, u)),
            Some((&self.eyes, u)),
        );
        sub(
            sub(p.at, turned(p.q, r.offset)),
            self.slots[h.slot as usize].at,
        )
    }

    fn see(&mut self, h: Handle, at: V3) {
        let i = h.slot as usize;
        if self.slots.len() <= i {
            self.slots.resize(i + 1, EMPTY);
        }
        let s = &mut self.slots[i];
        if s.gen != h.gen {
            let row = std::mem::replace(
                s,
                Slot {
                    gen: h.gen,
                    at,
                    ..EMPTY
                },
            )
            .row;
            if row != NONE {
                self.remove(row as usize);
            }
            return;
        }
        s.at = at;
    }

    fn row_of(&self, who: ObjectRef) -> Option<usize> {
        let row = match who {
            ObjectRef::Brush(h) => *self.brush_rows.get(&h)?,
            ObjectRef::Thing(h) => {
                self.slots
                    .get(h.slot as usize)
                    .filter(|s| s.gen == h.gen)?
                    .row
            }
        };
        (row != NONE).then_some(row as usize)
    }

    fn remove(&mut self, i: usize) {
        self.point_at(self.rows[i].who, NONE);
        self.rows.swap_remove(i);
        if let Some(r) = self.rows.get(i) {
            self.point_at(r.who, i as u32);
        }
    }

    fn point_at(&mut self, who: ObjectRef, row: u32) {
        match who {
            ObjectRef::Brush(h) if row == NONE => drop(self.brush_rows.remove(&h)),
            ObjectRef::Brush(h) => drop(self.brush_rows.insert(h, row)),
            ObjectRef::Thing(h) => {
                if let Some(s) = self
                    .slots
                    .get_mut(h.slot as usize)
                    .filter(|s| s.gen == h.gen)
                {
                    s.row = row;
                }
            }
        }
    }

    fn cut_all(&mut self) {
        for k in 0..self.cuts.len() {
            if let Some(i) = self.row_of(self.cuts[k]) {
                self.remove(i);
            }
        }
    }

    // -- a frame ---------------------------------------------------------------

    /// `eyes`: the players' as drawn this frame.
    fn place(
        &mut self,
        world: &World,
        eyes: &[Option<Eye>; MAX_PLAYERS],
        (movers, bodies): (&MoverTable, &BrushPoses),
    ) {
        std::mem::swap(&mut self.between, &mut self.last);
        self.between.clear();
        self.place_rows(world, eyes);
        if self.elsewhere.version() >> 36 == 0 {
            let session = SESSIONS.fetch_add(1, Ordering::Relaxed);
            self.elsewhere.count_from(session << 36);
        }
        // What the ticks since moved and is drawn where they left it; what is
        // drawn elsewhere between them than it was; and what has come to rest.
        let was = std::mem::replace(&mut self.placed, (movers.generation(), bodies.generation()));
        let ticks = [
            movers.moved_since(was.0),
            bodies.moved_since(was.1).map(<[_]>::to_vec),
        ];
        for moved in ticks {
            match moved {
                None => self.elsewhere.all(),
                Some(moved) => {
                    for h in moved {
                        if !self.between.contains_key(&h) && scenery_index(h).is_none() {
                            self.elsewhere.note(h);
                        }
                    }
                }
            }
        }
        for (h, at) in &self.between {
            if self.last.remove(h) != Some(*at) {
                self.elsewhere.note(*h);
            }
        }
        self.last.drain().for_each(|(h, _)| self.elsewhere.note(h));
        self.elsewhere.trim(0);
    }

    fn place_rows(&mut self, world: &World, eyes: &[Option<Eye>; MAX_PLAYERS]) {
        self.drawn.clear();
        let Some(u) = self.part else { return };
        for m in self.movers.iter().filter(|m| !m.model) {
            let at = runtime_between(&m.from, &m.to, u);
            self.between.insert(m.brush, at);
        }
        for i in 0..self.rows.len() {
            let r = self.rows[i];
            let mut p = self.in_world(&r, r.from.to(r.to, r.part(self.tick, u)), Some((eyes, u)));
            let mut shift = [0.0; 3];
            if let ObjectRef::Thing(h) = r.who {
                if r.body {
                    p.at = sub(p.at, turned(p.q, r.offset));
                }
                let now = world.things.row(h).map(|r| world.things.pos[r].to_array());
                // Put somewhere since the tick (the console): there at once.
                match now.filter(|at| *at == self.slots[h.slot as usize].at) {
                    Some(at) => shift = sub(p.at, at),
                    None => p.at = now.unwrap_or(p.at),
                }
            }
            if let ObjectRef::Brush(h) = r.who {
                let [x, y, z, a, b, c, angle] = fio_physics::soma::Soma::transform(p.at, p.q);
                let (centre, axis) = ([x, y, z], [a, b, c]);
                let at = Runtime {
                    centre,
                    axis,
                    angle,
                };
                self.between.insert(h, at);
            }
            self.drawn.push(Drawn {
                at: p.at,
                shift,
                q: p.q,
                body: r.body,
            });
        }
    }

    /// Whether this frame falls between ticks, and is drawn so.
    pub fn on(&self) -> bool {
        self.part.is_some()
    }

    /// Between ticks, where the eye of the player at `place` is drawn from,
    /// how far short of where it is it is drawn at the tick's end, and how far
    /// they have been turned in it by what they stand on.
    pub(crate) fn eye_was(&self, place: usize) -> Option<(V3, V3, f64)> {
        self.part?;
        let began = self.began.get(place)?.as_ref()?;
        Some((began.pos, self.owed[place], self.spun[place]))
    }

    /// Where the mover `h` is drawn between ticks.
    pub(crate) fn mover_drawn(&self, h: Handle) -> Option<V3> {
        self.part?;
        Some(self.between.get(&h)?.centre)
    }

    /// The things drawn on their way this frame.
    pub fn things(&self) -> impl Iterator<Item = (Handle, &Drawn)> + '_ {
        let rows = self.rows.iter().zip(&self.drawn);
        rows.filter_map(|(r, d)| match r.who {
            ObjectRef::Thing(h) => Some((h, d)),
            ObjectRef::Brush(_) => None,
        })
    }

    /// Where `h` is drawn this frame, if it is on its way.
    pub fn thing(&self, h: Handle) -> Option<&Drawn> {
        self.drawn.get(self.row_of(ObjectRef::Thing(h))?)
    }

    /// How many rows there are now: things and brushes on their way.
    pub fn len(&self) -> usize {
        self.rows.len() + self.movers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// A Rotate animation's angle, `now` at the last tick and `was` before it.
    pub(crate) fn spin(&self, was: f64, now: f64) -> f64 {
        match self.part {
            Some(u) if self.turned && was != now => degrees_between(was, now, u),
            _ => now,
        }
    }

    fn brush(&self, h: Handle, now: Runtime) -> Runtime {
        // (A mover something put elsewhere since is there.)
        let row = self.mover_rows.get(&h).map(|&i| &self.movers[i as usize]);
        if row.is_some_and(|m| m.to != now) {
            return now;
        }
        self.between.get(&h).copied().unwrap_or(now)
    }
}

/// A body's pose at the last tick.
fn body_pose(s: &PlaySession, row: usize) -> Pose {
    let rows = &s.props.soma.rows;
    Pose {
        at: rows.position[row],
        q: rows.orientation[row],
    }
}

/// Where `who` is at the last tick, its centre from its origin, and the body
/// it is there as.
fn pose_now(
    s: &PlaySession,
    world: &World,
    who: ObjectRef,
    thing: Option<usize>,
) -> Option<(Pose, V3, Option<usize>)> {
    let row = match who {
        ObjectRef::Brush(h) => Some(s.props.row_of_brush(h)?),
        ObjectRef::Thing(h) if world.things.kinds[thing?] == Kind::PropPhysics => {
            s.props.row_of(h).filter(|&i| !s.props.soma.kinematic[i])
        }
        ObjectRef::Thing(_) => None,
    };
    match (row, who) {
        (Some(i), _) => Some((body_pose(s, i), s.props.soma.offset[i], row)),
        (None, ObjectRef::Thing(_)) => {
            let at = world.things.pos[thing?].to_array();
            Some((Pose::at(at), [0.0; 3], None))
        }
        (None, ObjectRef::Brush(_)) => None,
    }
}

/// A player's view as axes, and their heading as a turn.
struct View {
    at: V3,
    axes: [V3; 3],
    yaw: Quat,
}

impl View {
    fn of(e: &Eye) -> View {
        let f = e.dir();
        let u = match e.basis {
            Some([_, up]) => up,
            None => {
                let (s, c) = (det::sin(e.angle), det::cos(e.angle));
                let p = det::sin(e.pitch);
                [-s * p, det::cos(e.pitch), -c * p]
            }
        };
        let r = [
            f[1] * u[2] - f[2] * u[1],
            f[2] * u[0] - f[0] * u[2],
            f[0] * u[1] - f[1] * u[0],
        ];
        View {
            at: e.pos,
            axes: [r, u, f],
            yaw: about([0.0, 1.0, 0.0], e.angle),
        }
    }

    /// `p` as seen from here.
    fn seen(&self, p: Pose) -> Pose {
        let d = sub(p.at, self.at);
        Pose {
            at: self.axes.map(|a| a[0] * d[0] + a[1] * d[1] + a[2] * d[2]),
            q: qmul(back(self.yaw), p.q),
        }
    }

    /// And back.
    fn out(&self, p: Pose) -> Pose {
        let [r, u, f] = self.axes;
        Pose {
            at: std::array::from_fn(|k| {
                self.at[k] + r[k] * p.at[0] + u[k] * p.at[1] + f[k] * p.at[2]
            }),
            q: qmul(self.yaw, p.q),
        }
    }
}

/// Where Play's dynamic brushes are drawn this frame: [`crate::brush_bodies::
/// PlayRuntime`], with those on their way between their two poses.
pub struct DrawnRuntime<'a> {
    movers: &'a MoverTable,
    bodies: &'a BrushPoses,
    motion: &'a Motion,
}

impl DrawnRuntime<'_> {
    /// How many changes the simulation has made since the last
    /// [`PlaySession::place_things`].
    fn ahead(&self) -> u64 {
        let (movers, bodies) = self.motion.placed;
        let more = self.movers.generation().wrapping_sub(movers);
        more.wrapping_add(self.bodies.generation().wrapping_sub(bodies))
    }
}

impl MoverRuntime for DrawnRuntime<'_> {
    fn runtime(&self, brush: Handle) -> Option<Runtime> {
        let now = self
            .movers
            .runtime(brush)
            .or_else(|| self.bodies.get(brush));
        match now {
            Some(now) => Some(self.motion.brush(brush, now)),
            // Home again, but not drawn there yet.
            None => {
                let i = *self.motion.mover_rows.get(&brush)? as usize;
                let to = self.motion.movers[i].to;
                self.motion.on().then(|| self.motion.brush(brush, to))
            }
        }
    }
    fn generation(&self) -> u64 {
        // The log's version, and whether the simulation has gone on since.
        let ahead = self.ahead();
        let ahead = if ahead == 0 { 0 } else { ahead % 255 + 1 };
        self.motion.elsewhere.version() << AHEAD | ahead
    }
    /// Those drawn elsewhere since.
    fn moved_since(&self, generation: u64) -> Option<Vec<Handle>> {
        if self.ahead() != 0 {
            return None;
        }
        let moved = self.motion.elsewhere.since(generation >> AHEAD)?;
        Some(moved.to_vec())
    }
}

impl PlaySession {
    /// The part of a tick this frame is drawn at; `None` when it falls just
    /// on one. (After a stall the rest of the time was dropped: the camera is
    /// back at the start of the last tick, and so is the rest.)
    fn drawn_part(&self) -> Option<f64> {
        (self.accumulator != 0.0 || self.ran_out()).then(|| self.tick_part())
    }

    /// Work out where everything that moves is drawn this frame: once, before
    /// the cameras are placed ([`PlaySession::place_camera`]). A session
    /// nobody asks is drawn as the last tick left it.
    pub fn place_things(&mut self, world: &World) {
        self.motion.part = self.drawn_part().filter(|_| self.motion.cursor.is_some());
        let mut eyes = [None; MAX_PLAYERS];
        if !self.motion.rows.is_empty() {
            // (What has just been let go of is still on its way from there.)
            for (place, eye) in eyes.iter_mut().enumerate().take(self.players.len()) {
                *eye = Some(self.render_eye_of(place));
            }
        }
        let sim = (&self.gameplay.state.movers, &self.props.brush_poses);
        self.motion.place(world, &eyes, sim);
    }

    /// Where Play's dynamic brushes are drawn this frame.
    pub fn drawn_runtime(&self) -> DrawnRuntime<'_> {
        DrawnRuntime {
            movers: &self.gameplay.state.movers,
            bodies: &self.props.brush_poses,
            motion: &self.motion,
        }
    }

    /// Where the `i`th projectile is drawn this frame. It flies straight, so
    /// where it was a tick ago need not be kept.
    pub fn drawn_shot(&self, i: usize) -> [f32; 3] {
        let store = &self.monsters.combat.projectiles;
        let (at, v) = (store.pos[i], store.vel[i].map(f64::from));
        let Some(u) = self.motion.part.filter(|_| self.motion.flew) else {
            return at;
        };
        if self.gunfire.came_through(i) {
            return at; // not back through the portal it came out of
        }
        let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        // Nor behind the muzzle.
        let mut left = TICK_DT * (1.0 - u);
        if speed * left > f64::from(store.distance[i]) {
            left = f64::from(store.distance[i]) / speed;
        }
        std::array::from_fn(|k| (f64::from(at[k]) - v[k] * left) as f32)
    }

    /// The clock the weapon pickups turn by, as this frame sees it.
    pub fn drawn_pickup_clock(&self) -> f64 {
        let clock = self.gameplay.state.rotations.pickup_clock;
        let part = self.motion.part.filter(|_| self.motion.turned);
        part.map_or(clock, |u| clock + TICK_DT * (u - 1.0))
    }
}
