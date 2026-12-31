//! What a Big World leaves unmade when Play starts, made as the players come
//! near it.
//!
//! Play's start files every object in its cell (`crate::streaming`) and makes
//! what is live round the player. Two things are left for later, because
//! nothing far away needs them and making them reads models or places
//! triangles:
//!
//! * the collision of the scenery that needs its model's file
//!   (`crate::model_collision::Waiting`). A Prop with a `collision_size` is a
//!   box its record gives, and is in the grid from the start, as every brush
//!   is: sight, sound and blasts meet those however far they reach;
//! * the physics bodies (`PropPhysics::waiting`), parked with their things
//!   (`Soma`'s stash holds nothing of them until they are made).
//!
//! # What acts from afar
//!
//! Outputs, relays, timers, doors, lights and sounds are there from the first
//! tick: they are not left. A far Prop an output blows up or damages has its
//! body and the scenery round it made for that ([`PlaySession::make_asked`]);
//! one an output moves, hides or kills needs neither.
//!
//! What stands on a mover goes with it, however far away: as a mover leaves
//! the place it was authored at, the bodies over it are made there first
//! ([`PlaySession::make_aboard`]).
//!
//! # When
//!
//! A body is there before its cell is switched on, and the scenery of a cell
//! before a cell beside it is: a live object's surroundings are always
//! whole. What the players walk up to is made ahead of that, a few objects a
//! tick, nearest first ([`AHEAD`]), so a crossing finds its cells ready and
//! costs what it did; a player put somewhere else (a teleport) has the cells
//! there made at once.
//!
//! Which objects are made in a tick follows from where the players are and
//! have been, never from how long anything took. The model files of what
//! lies further still are read by a thread of its own meanwhile
//! (`crate::model_cache::warm`): a file not read when its object is due is
//! waited for, so what comes of it is the same.

use fio_world::fasthash::{FastMap, FastSet};
use fio_world::spatial::{cell_distance_sq, cell_of_point, cells_within, Cell, CELL_SIZE};
use fio_world::{Handle, World};

use crate::assets::Assets;
use crate::model_cache::Want;
use crate::model_collision::Waiting;
use crate::session::KILL_MARGIN;
use crate::streaming::{Cells, Players};
use crate::PlaySession;

/// How far past where a cell is switched on what is in it is made.
const AHEAD: f64 = 1024.0;

/// The scenery beside a body's cell is made before it: this much further.
const BESIDE: f64 = CELL_SIZE * std::f64::consts::SQRT_2;

/// How much further model files are read.
const READ_AHEAD: f64 = 1024.0;

/// What there is to make ahead is made in about this many ticks: less than a
/// running player takes to cross a cell.
const SPREAD: usize = 40;

/// Objects made a tick at the least, while there is anything to make.
const AT_LEAST: usize = 8;

/// How far beside a mover the origin of a body that stands on it (or on
/// another that does) may be.
const ABOARD: f64 = 128.0;

/// Something to make ahead of time: all of one cell's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Scenery(Cell),
    Bodies(Cell),
}

/// What waits, and what is made next.
#[derive(Default)]
pub(crate) struct Approach {
    scenery: FastMap<Cell, Vec<Waiting>>,
    bodies: FastMap<Cell, Vec<Handle>>,
    /// The bodies have been looked up (`PropPhysics::waiting`).
    listed: bool,
    /// The jobs ahead, the next one last.
    queue: Vec<Job>,
    /// Objects a tick, from the queue.
    pace: usize,
    /// Each player's cell and activation radius when the queue was made.
    seen: Vec<(Cell, f64)>,
    /// The cells whose models a thread has been sent to read.
    read: FastSet<Cell>,
}

/// Whether a cell beside `c`, or `c`, is switched on.
fn beside_active(cells: &Cells, c: Cell) -> bool {
    let near = |d: i64| [c.0.saturating_add(d), c.0, c.0.saturating_sub(d)];
    near(1).iter().any(|&x| {
        [c.1.saturating_sub(1), c.1, c.1.saturating_add(1)]
            .iter()
            .any(|&z| cells.active_cells().contains(&(x, z)))
    })
}

/// Whether the collision of a scenery thing at `pos` is made as Play starts.
pub(crate) fn scenery_near(cells: &Cells, h: Handle, pos: [f64; 3]) -> bool {
    cells.is_thing_active(h.slot)
        || beside_active(cells, cell_of_point(pos[0], pos[2], cells.cell_size))
}

/// The cells of `of` that are no further than `more` from being switched on
/// by one of `players`.
fn within<V>(of: &FastMap<Cell, V>, cells: &Cells, players: Players, more: f64) -> FastSet<Cell> {
    let mut near = FastSet::default();
    for (i, p) in players.iter().enumerate() {
        let r = cells.radii(i).0 + more;
        near.extend(cells_within(of, p[0], p[2], r, cells.cell_size));
    }
    near
}

/// `of` in the World's order.
fn in_order(world: &World, of: impl Iterator<Item = Handle>) -> Vec<Handle> {
    let mut rows: Vec<usize> = of.filter_map(|h| world.things.row(h)).collect();
    rows.sort_unstable();
    rows.into_iter().map(|r| world.things.handle(r)).collect()
}

impl Approach {
    pub(crate) fn new(waiting: Vec<Waiting>) -> Approach {
        let mut a = Approach::default();
        for w in waiting {
            let c = cell_of_point(w.pos[0], w.pos[2], CELL_SIZE);
            a.scenery.entry(c).or_default().push(w);
        }
        a
    }

    /// How many scenery models and bodies wait.
    pub(crate) fn waiting(&self) -> (usize, usize) {
        let bodies = self.bodies.values().map(Vec::len).sum();
        (self.scenery.values().map(Vec::len).sum(), bodies)
    }

    /// The scenery proxies of things that left the world wait no more.
    pub(crate) fn forget(&mut self, gone: impl Fn(usize) -> bool) {
        for list in self.scenery.values_mut() {
            list.retain(|w| !gone(w.index));
        }
    }

    /// The queue is made afresh by the next look.
    pub(crate) fn look_again(&mut self) {
        self.seen.clear();
    }

    /// What the cells within reach of `players` hold that is to be made now
    /// (scenery beside a cell that is on, bodies in one), and the queue of
    /// what comes next, nearest first. Only those cells are looked up.
    fn plan(
        &mut self,
        cells: &Cells,
        players: Players,
        scenery_too: bool,
    ) -> (Vec<Waiting>, Vec<Handle>) {
        let size = cells.cell_size;
        // How far the nearest of the players is from switching `c` on.
        let beyond = |c: Cell| {
            let of = |(i, p): (usize, &[f64; 3])| {
                cell_distance_sq(c.0, c.1, p[0], p[2], size).sqrt() - cells.radii(i).0
            };
            let d = players.iter().enumerate().map(of);
            (d.fold(f64::INFINITY, f64::min).max(0.0) * 16.0) as u64
        };
        let mut now = (Vec::new(), Vec::new());
        let mut ahead: Vec<(bool, u64, Cell)> = Vec::new();
        if scenery_too {
            for c in within(&self.scenery, cells, players, AHEAD + BESIDE) {
                if beside_active(cells, c) {
                    now.0.extend(self.scenery.remove(&c).unwrap_or_default());
                } else {
                    ahead.push((false, beyond(c), c));
                }
            }
        }
        for c in within(&self.bodies, cells, players, AHEAD) {
            if cells.active_cells().contains(&c) {
                now.1.extend(self.bodies.remove(&c).unwrap_or_default());
            } else {
                ahead.push((true, beyond(c), c));
            }
        }
        // Scenery first: the bodies are set down on it.
        now.0.sort_unstable_by_key(|w| w.index);
        ahead.sort_unstable();
        self.queue.clear();
        let jobs = ahead.iter().rev().map(|&(bodies, _, c)| match bodies {
            true => Job::Bodies(c),
            false => Job::Scenery(c),
        });
        self.queue.extend(jobs);
        let count = self.queue.iter().map(|j| self.size(*j)).sum::<usize>();
        self.pace = count.div_ceil(SPREAD).max(AT_LEAST);
        now
    }

    fn size(&self, j: Job) -> usize {
        match j {
            Job::Scenery(c) => self.scenery.get(&c).map_or(0, Vec::len),
            Job::Bodies(c) => self.bodies.get(&c).map_or(0, Vec::len),
        }
    }

    /// The first `most` of what `j` is to make, taken off what waits.
    fn take(&mut self, j: Job, most: usize) -> Made {
        fn some<T>(of: &mut FastMap<Cell, Vec<T>>, c: Cell, most: usize) -> Vec<T> {
            let Some(list) = of.get_mut(&c) else {
                return Vec::new();
            };
            let taken: Vec<T> = list.drain(..most.min(list.len())).collect();
            if list.is_empty() {
                of.remove(&c);
            }
            taken
        }
        match j {
            Job::Scenery(c) => Made::Scenery(some(&mut self.scenery, c, most)),
            Job::Bodies(c) => Made::Bodies(some(&mut self.bodies, c, most)),
        }
    }

    /// The models of what lies ahead in the cells no thread has been sent
    /// to read for yet.
    fn unread(&mut self, world: &World, cells: &Cells, players: Players) -> Vec<Want> {
        let further = AHEAD + BESIDE + READ_AHEAD;
        let mut near = within(&self.scenery, cells, players, further);
        near.extend(within(&self.bodies, cells, players, further));
        near.retain(|c| self.read.insert(*c));
        let t = &world.things;
        let mut wants = Vec::new();
        for c in near {
            let scenery = self.scenery.get(&c).into_iter().flatten();
            wants.extend(scenery.map(Waiting::want));
            let bodies = self.bodies.get(&c).into_iter().flatten();
            wants.extend(bodies.filter_map(|&h| {
                let r = t.row(h)?;
                Want::of(t.kinds[r], &t.props[r])
            }));
        }
        wants.sort_by(|a, b| {
            (&a.path, a.shape as u8, a.body).cmp(&(&b.path, b.shape as u8, b.body))
        });
        wants.dedup();
        wants
    }
}

enum Made {
    Scenery(Vec<Waiting>),
    Bodies(Vec<Handle>),
}

impl PlaySession {
    /// How many scenery models have no collision yet and how many physics
    /// models no body, in a Big World (none anywhere else).
    pub fn unmade(&self) -> (usize, usize) {
        let scenery = self.approach.as_ref().map_or(0, |a| a.waiting().0);
        (scenery, self.props.waiting().count())
    }

    /// A step of the approach, after the streaming has had its say
    /// (`switched`: cells came or went). A few compares once all is made or
    /// nobody has moved far.
    pub(crate) fn come_near(&mut self, world: &mut World, switched: bool) {
        let Some(mut a) = self.approach.take() else {
            return;
        };
        // F6 has the scenery off: it is made once it is wanted again.
        let scenery_too = !self.models_are_off();
        // The players, and the camera of the cutscene that plays.
        let (at, n) = self.streamed_places(world);
        let Some(streaming) = self.streaming.as_mut() else {
            return;
        };
        fio_prof::scope!("approach");
        let entered = streaming.take_entered();
        let cells = &streaming.cells;
        let players = &at[..n];
        // Once, after the bodies that are live were made: the others, each
        // in its cell.
        if !std::mem::replace(&mut a.listed, true) {
            for h in in_order(world, self.props.waiting().map(|w| w.0)) {
                let Some(p) = world.things.row(h).map(|r| world.things.pos[r]) else {
                    continue;
                };
                let c = cell_of_point(p.x, p.z, cells.cell_size);
                a.bodies.entry(c).or_default().push(h);
            }
        }
        let seen = |(i, p): (usize, &[f64; 3])| {
            (cell_of_point(p[0], p[2], cells.cell_size), cells.radii(i).0)
        };
        let moved = !players
            .iter()
            .enumerate()
            .map(seen)
            .eq(a.seen.iter().copied());
        if switched || moved {
            a.seen = players.iter().enumerate().map(seen).collect();
            let (scenery, mut bodies) = a.plan(cells, players, scenery_too);
            // (One put somewhere else since came in with that cell.)
            let come = entered.iter().filter_map(|&slot| cells.thing_handle(slot));
            bodies.extend(come.filter(|&h| self.props.is_waiting(h)));
            let mut bodies = in_order(world, bodies.into_iter());
            bodies.dedup();
            let unread = a.unread(world, cells, players);
            crate::model_cache::warm(self.root.clone(), unread);
            self.make(world, scenery, bodies);
        } else {
            let mut left = a.pace;
            while let Some(&j) = a.queue.last().filter(|_| left > 0) {
                let most = left;
                left = left.saturating_sub(a.size(j));
                match a.take(j, most) {
                    Made::Scenery(s) => self.make(world, s, Vec::new()),
                    Made::Bodies(b) => self.make(world, Vec::new(), b),
                }
                if a.size(j) == 0 {
                    a.queue.pop();
                }
            }
        }
        if !a.scenery.is_empty() || self.props.waits() {
            self.approach = Some(a);
        } else if let Some(streaming) = self.streaming.as_mut() {
            streaming.note_entered(false);
        }
    }

    /// Something asks a thing far away to blow up, take damage or be what it
    /// was: its body is made, and the scenery round it, so that it does what
    /// it would do with the player there.
    pub(crate) fn make_asked(&mut self, world: &mut World) {
        use crate::explosions::Asked;
        let Some(a) = self.approach.as_mut() else {
            return;
        };
        let (mut scenery, mut bodies) = (Vec::new(), Vec::new());
        for request in &self.gameplay.state.explosion_requests {
            let h = match request.what {
                Asked::ExplodeEffect(h)
                | Asked::ExplodeProp(h)
                | Asked::DamageProp(h, _)
                | Asked::CollectProp(h)
                | Asked::RespawnProp(h)
                | Asked::ResetProp(h) => h,
                _ => continue,
            };
            let Some(r) = world.things.row(h) else {
                continue;
            };
            let at = world.things.pos[r];
            for c in cells_within(&a.scenery, at.x, at.z, BESIDE, CELL_SIZE) {
                scenery.extend(a.scenery.remove(&c).unwrap_or_default());
            }
            bodies.push(h);
        }
        scenery.sort_unstable_by_key(|w| w.index);
        self.make(world, scenery, bodies);
    }

    /// The movers have moved, and the grid has them where they were. Of those
    /// that were where the map has them, what waits over them (or under: there are
    /// gravity volumes) is made now:
    /// it has stood there since Play began, and goes along. Only the cells
    /// under such a mover are looked up.
    pub(crate) fn make_aboard(&mut self, world: &mut World) {
        use fio_physics::MoverRuntime;
        if self.approach.is_none() || !self.props.waits() {
            return;
        }
        let (grid, movers) = (&self.grid, &self.gameplay.state.movers);
        if grid.mover_generation() == Some(movers.generation()) {
            return;
        }
        let since = grid.mover_generation().and_then(|g| movers.moved_since(g));
        let mut rows: Vec<u32> = match since {
            Some(moved) => moved.iter().filter_map(|h| grid.row_of(*h)).collect(),
            None => grid.mover_rows().collect(),
        };
        rows.retain(|&r| {
            grid.mover_home(r).is_some()
                && grid.mover_at(r).is_none()
                && movers.runtime(grid.handle(r)).is_some()
        });
        rows.sort_unstable();
        rows.dedup();
        let Some(a) = self.approach.as_ref() else {
            return;
        };
        let mut bodies = Vec::new();
        for r in rows {
            let b = grid.row_bounds(r);
            let half = [(b[3] - b[0]) * 0.5 + ABOARD, (b[5] - b[2]) * 0.5 + ABOARD];
            let (x, z) = ((b[0] + b[3]) * 0.5, (b[2] + b[5]) * 0.5);
            let far = (half[0] * half[0] + half[1] * half[1]).sqrt();
            for c in cells_within(&a.bodies, x, z, far, CELL_SIZE) {
                let waits = a.bodies.get(&c).into_iter().flatten().copied();
                bodies.extend(waits.filter(|&h| {
                    let over = |at: fio_math::DVec3| {
                        (at.x - x).abs() <= half[0] && (at.z - z).abs() <= half[1]
                    };
                    self.props.is_waiting(h)
                        && world
                            .things
                            .row(h)
                            .is_some_and(|r| over(world.things.pos[r]))
                }));
            }
        }
        let mut bodies = in_order(world, bodies.into_iter());
        bodies.dedup();
        self.make(world, Vec::new(), bodies);
    }

    /// Everything that waits, made now: where something reaches the whole
    /// map at once (a blast as Play starts), and to compare with a session
    /// that made it all to begin with.
    pub fn make_everything(&mut self, world: &mut World) {
        let Some(a) = self.approach.take() else {
            return;
        };
        let mut scenery: Vec<Waiting> = a.scenery.into_values().flatten().collect();
        scenery.sort_unstable_by_key(|w| w.index);
        let bodies = in_order(world, self.props.waiting().map(|w| w.0));
        self.make(world, scenery, bodies);
        if let Some(streaming) = self.streaming.as_mut() {
            streaming.note_entered(false);
        }
    }

    /// The bodies of `hs` that wait and have been put somewhere since Play
    /// started, made: a saved game's placements are for bodies. Those it has
    /// where they were before they were made are where making put them.
    pub(crate) fn make_moved_bodies(&mut self, world: &mut World, hs: &[Handle]) {
        for &h in hs {
            if let Some((to, turn)) = self.props.lifted(world, h) {
                self.write_log.set_thing_pos(world, h, to, false);
                if let Some(turn) = turn {
                    self.write_log.set_thing_turn(world, h, turn);
                }
            }
        }
        let moved: Vec<Handle> = hs
            .iter()
            .copied()
            .filter(|&h| self.props.waits_elsewhere(world, &self.write_log, h))
            .collect();
        self.make(world, Vec::new(), moved);
    }

    fn make(&mut self, world: &mut World, scenery: Vec<Waiting>, bodies: Vec<Handle>) {
        if scenery.is_empty() && bodies.is_empty() {
            return;
        }
        let mut assets = Assets::new(&self.root);
        if !scenery.is_empty() {
            fio_prof::scope!("scenery made");
            let (bounds, models) = (&mut self.props.bounds, &mut self.props.collision);
            let size = self.meshes.cell_size;
            let built =
                crate::model_collision::build(&mut assets, bounds, models, size, &scenery, true);
            let low = built.boxes.iter().map(|(c, ..)| c.bounds[1]);
            let low = low.chain(built.meshes.iter().map(|m| m.bounds.0[1]));
            let low = low.fold(f64::INFINITY, f64::min) - KILL_MARGIN;
            if low < self.kill_height {
                self.kill_height = low;
                for p in self.players.iter_mut() {
                    p.body.kill_height = p.body.kill_height.min(low);
                }
            }
            let shapes = built.meshes.iter().map(|m| (m.source, m.shape.clone()));
            let shapes = shapes.collect();
            let boxes = built.boxes.into_iter().map(|b| b.0).collect();
            self.grid.add_scenery(boxes, shapes);
            self.meshes.extend(built.meshes);
        }
        self.props
            .make_bodies(world, &self.grid, &mut self.write_log, &mut assets, &bodies);
    }
}
