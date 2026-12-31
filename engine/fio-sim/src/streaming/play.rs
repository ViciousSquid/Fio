//! Streaming in Play: round whom, and what of the world has moved.
//!
//! The cells follow the players, and while a cutscene plays its camera too.
//! What moves is filed again where it is now: the movers, doors and bodies
//! whose pose took them into other cells, and what the journals say was
//! written: a brush moved or resized, a thing moved, or a light made to
//! reach further, while it was parked. A tick in which nothing is costs a
//! look at how long two lists are.

use fio_geometry::{placement, Solver};
use fio_json::Value;
use fio_world::journal::{Drained, MOVED, SHAPE, WHILE_PARKED};
use fio_world::spatial::{cell_distance_sq, cell_of_point, cell_range};
use fio_world::{Handle, ObjectRef, World};

use super::paging::Way;
use super::{Delta, Players, Refiled, Streaming};
use crate::brush_bodies::BrushPoses;
use crate::movers::MoverTable;
use crate::players::MAX_PLAYERS;
use crate::portals::MOST_FAR_SIDES;
use crate::session::PlaySession;
use crate::writes::WriteLog;

/// The bots of a match the world is live round, at most.
pub const MOST_BOTS: usize = 32;

/// The players and a cutscene's camera, and where each of them stands to the
/// far side of the portals about; and a match's bots.
pub(super) const MOST_PLACES: usize = (MAX_PLAYERS + 1) * (1 + MOST_FAR_SIDES) + MOST_BOTS;

impl Streaming {
    /// Follow what Play does to `world` from now on.
    pub(crate) fn follow(&mut self, world: &mut World) {
        let brushes = world.subscribe_brushes(MOVED | SHAPE);
        self.watch = Some((brushes, world.subscribe_things(WHILE_PARKED)));
    }

    pub(crate) fn detach(&mut self, world: &mut World) {
        if let Some((brushes, things)) = self.watch.take() {
            world.unsubscribe_brushes(brushes);
            world.unsubscribe_things(things);
        }
    }

    /// What has moved since the last look, filed where it is now, and parked
    /// or brought in with its cells. Costs what moved. Returns whether
    /// anything was switched.
    fn refile_moved(
        &mut self,
        world: &mut World,
        solver: &dyn Solver,
        log: &mut WriteLog,
        (movers, bodies): (&mut MoverTable, &BrushPoses),
        players: Players,
    ) -> bool {
        let Some((watched, things)) = self.watch else {
            return false;
        };
        // The movers by their own table: no record is read for one that has
        // moved, and only one that is in other cells goes further.
        let mut posed = std::mem::take(&mut self.posed);
        movers.take_moved(&mut posed);
        let cells = &self.cells;
        let mut brushes: Vec<Refiled> = Vec::new();
        for &h in &posed {
            let filed = cells.brush_handle(h.slot) == Some(h);
            if let Some(b) = movers.bounds_now(h).filter(|_| filed) {
                let range = cell_range(b[0], b[2], b[3], b[5], cells.cell_size);
                if range != cells.brush_range[h.slot as usize] {
                    brushes.push((h.slot, Some((h, range))));
                }
            }
        }
        self.posed = posed;
        let written: Vec<u32> = match world.drain_brushes(watched) {
            Drained::Rows(rows) => rows.iter().map(|r| r.0).collect(),
            Drained::Overflow => (0..world.brushes.len())
                .map(|r| world.brushes.handle(r).slot)
                .collect(),
        };
        for slot in written {
            let row = world.brushes.slot_row(slot);
            let h = row.map(|r| world.brushes.handle(r));
            let b = h.and_then(|h| match movers.bounds_now(h) {
                None => bounds_of_body(world, solver, bodies, h),
                b => b,
            });
            brushes.push(match (h, b) {
                (Some(h), Some(b)) => {
                    let range = cell_range(b[0], b[2], b[3], b[5], self.cells.cell_size);
                    (slot, Some((h, range)))
                }
                _ => self.written_brush(world, solver, slot),
            });
        }
        let switched = self.refile_brushes(world, log, brushes, players);
        let moved: Vec<Handle> = match world.drain_things(things) {
            Drained::Rows(rows) => rows
                .iter()
                .filter_map(|r| self.cells.thing_handle(r.0))
                .collect(),
            Drained::Overflow => self.cells.thing_handles.iter().flatten().copied().collect(),
        };
        self.refile_things(world, log, &moved, players) || switched
    }
}

impl Streaming {
    /// What is live, filed where it is now: a load moves any of it.
    fn refile_residents(&mut self, world: &mut World, log: &mut WriteLog, players: Players) {
        let mut moved: Delta = std::mem::take(&mut self.moved);
        self.cells.refile_moved_things(world, players, &mut moved);
        if moved.changed {
            self.apply(world, log, &moved);
            self.retier(world, players);
            self.place_refiled(world, &moved);
        }
        self.moved = moved;
    }
}

/// Where a brush made a physics body is now (`None`: it is none).
fn bounds_of_body(
    world: &World,
    solver: &dyn Solver,
    bodies: &BrushPoses,
    h: Handle,
) -> Option<[f64; 6]> {
    let pose = bodies.get(h)?;
    let rec = world.brushes.record(h)?;
    Some(placement::world_bounds(rec, solver, Some(&pose)))
}

/// Where who is at `at` stands to what the open portals near them show, into
/// `far`; how many.
pub(super) fn seen_through(
    portals: &crate::portals::Portals,
    cells: &super::Cells,
    at: [f64; 3],
    far: &mut [[f64; 3]; MOST_FAR_SIDES],
) -> usize {
    // (By the cell they are in: it takes a new one to change this.)
    let (cs, radius) = (cells.cell_size, cells.activation_radius);
    let cell = cell_of_point(at[0], at[2], cs);
    let near = |p: [f64; 3]| cell_distance_sq(cell.0, cell.1, p[0], p[2], cs) <= radius * radius;
    portals.far_sides(at, near, far)
}

impl PlaySession {
    /// Where the world is live round: each player, and the camera of the
    /// cutscene that plays. (Python has the players alone: a camera far from
    /// them films an empty place.) What is seen through an open portal is as
    /// far away as the portal is and on from its partner: it is live round
    /// where they stand to it, which is where they are once through. A
    /// match's bots play on with nobody near, so it is live round each of
    /// them too: all of it is the match's shared state, so of several
    /// machines every one parks and wakes the same in the same tick.
    pub(crate) fn streamed_places(&self, world: &World) -> ([[f64; 3]; MOST_PLACES], usize) {
        let (at, mut n) = self.players.positions();
        let mut places = [[0.0; 3]; MOST_PLACES];
        places[..n].copy_from_slice(&at[..n]);
        let camera = self.cutscene.camera_at();
        if let Some(camera) = camera.filter(|c| fio_world::reach::in_world(*c)) {
            places[n] = camera;
            n += 1;
        }
        let Some(streaming) = self.streaming.as_ref() else {
            return (places, n);
        };
        let cells = &streaming.cells;
        for i in 0..n {
            let mut far = [[0.0; 3]; MOST_FAR_SIDES];
            let found = seen_through(&self.portals, cells, places[i], &mut far);
            for p in &far[..found] {
                if fio_world::reach::in_world(*p) {
                    places[n] = *p;
                    n += 1;
                }
            }
        }
        for &bot in &streaming.bots {
            let at = world
                .things
                .row(bot)
                .map(|r| world.things.pos[r].to_array());
            if let Some(at) = at.filter(|at| fio_world::reach::in_world(*at)) {
                places[n] = at;
                n += 1;
            }
        }
        (places, n)
    }

    /// Who the bots of a match in a Big World are, once a tick: the monsters
    /// of a team that nothing but the streaming has switched off, dead ones
    /// too (they start again). With one player alone, only while a game's own
    /// code runs, and of those only the ones it has made careful with their
    /// fire, as Multiplayer does with each of its bots: what else has a team
    /// there, or on a map played by itself, is parked like anything. None in
    /// other Play.
    fn find_bots(&mut self, world: &World) {
        use fio_world::store::thing_flags::{DISABLED_ITSELF, HIDDEN_ITSELF};
        let Some(streaming) = self.streaming.as_mut() else {
            return;
        };
        streaming.bots.clear();
        let several = self.together.is_some();
        if !several && !self.game.as_ref().is_some_and(|g| g.running()) {
            return;
        }
        let t = &world.things;
        let is_bot = |h: &&Handle| {
            t.row(**h).is_some_and(|r| {
                // (A record on the disk keeps its team here:
                // `paging::MONSTER_KEEPS`.)
                t.flags[r] & (HIDDEN_ITSELF | DISABLED_ITSELF) == 0
                    && fio_ai::props::team(&t.props[r]).is_some()
                    && (several || fio_ai::props::truthy(&t.props[r], "careful_fire"))
            })
        };
        let all = self.monsters.handles().iter().filter(is_bot);
        streaming.bots.extend(all.take(MOST_BOTS));
    }

    /// How far the player at `place` can see: as far as the world round
    /// them, or round the cutscene's camera, is live. `None`: no streaming.
    pub fn view_limit(&self, place: usize) -> Option<f64> {
        let place = match self.cutscene.takes_view() {
            // (No player's: the map's own radius, fitted to no screen.)
            true => MAX_PLAYERS,
            false => place,
        };
        Some(self.streaming.as_ref()?.view_limit(place))
    }

    /// The streaming's own place in the tick: what the players' movement
    /// (and a cutscene's camera) switches on and off.
    pub(crate) fn stream(&mut self, world: &mut World) {
        let (at, n) = self.streamed_places(world);
        let Some(streaming) = self.streaming.as_mut() else {
            return;
        };
        let switched = streaming.tick(world, &mut self.write_log, &at[..n]);
        if let Some(paging) = streaming.paging.as_mut() {
            // Who is dead, or has fallen below all there is and is on the
            // way to where a fall ends, starts again: soon, but not yet.
            let (mut starts, mut n_starts) = ([[0.0; 3]; MAX_PLAYERS], 0);
            let floor = self.kill_height + crate::session::KILL_MARGIN;
            for p in self.players.iter() {
                if p.vitals.dead || f64::from(p.body.pos.y) < floor {
                    starts[n_starts] = p.start;
                    n_starts += 1;
                }
            }
            let portals = self.portals.ways();
            let ways = portals.map(|(a, b)| ([a[0], a[2], a[0], a[2]], [b[0], b[2]]));
            let (cells, portals) = (&streaming.cells, &self.portals);
            let through = |[x, z]: [f64; 2], places: &mut Vec<[f64; 2]>| {
                let mut far = [[0.0; 3]; MOST_FAR_SIDES];
                let found = seen_through(portals, cells, [x, 0.0, z], &mut far);
                places.extend(far[..found].iter().map(|p| [p[0], p[2]]));
            };
            paging.know(cells, &at[..n], &starts[..n_starts], ways, through);
        }
        self.streamed(world, switched);
        if !switched {
            // A few of what lies ahead.
            self.come_near(world, false);
        }
    }

    /// The ground each teleport trigger covers, and where its node stands.
    /// Read once, as disk streaming begins: a trigger or a node that is
    /// changed later leads somewhere that is waited for.
    pub(crate) fn teleport_ways(&self, world: &World) -> Vec<Way> {
        let b = &world.brushes;
        let way = |r: usize| {
            let rec = &b.records[r];
            let action = rec.get("trigger_action").and_then(Value::as_str);
            action.filter(|a| *a == "teleport")?;
            let node = rec.get("target_node").and_then(Value::as_str)?;
            let node = world.things.row(self.index.find_path_node(world, node)?)?;
            let (at, size, to) = (b.pos[r], b.size[r], world.things.pos[node]);
            let (hx, hz) = (size.x.abs() * 0.5, size.z.abs() * 0.5);
            let ground = [at.x - hx, at.z - hz, at.x + hx, at.z + hz];
            Some((ground, [to.x, to.z]))
        };
        (0..b.len()).filter_map(way).collect()
    }

    /// Before anything of the tick meets the world: what has moved is filed
    /// where it is. A player who was put somewhere else since the last tick
    /// (a script, the console), a cutscene's camera, and the players again
    /// when it is over, have what is round them live.
    pub(crate) fn stream_moved(&mut self, world: &mut World) {
        self.follow_sections(world);
        self.find_bots(world);
        let (at, n) = self.streamed_places(world);
        let at = &at[..n];
        let Some(streaming) = self.streaming.as_mut() else {
            return;
        };
        let state = &mut self.gameplay.state;
        let switched = streaming.refile_moved(
            world,
            &self.solver,
            &mut self.write_log,
            (&mut state.movers, &self.props.brush_poses),
            at,
        );
        let elsewhere = self.cutscene.takes_view() || streaming.cells.put_elsewhere(at);
        self.streamed(world, switched);
        if elsewhere {
            self.stream(world);
        }
    }

    /// After something that can put a player elsewhere (a portal, a game's
    /// own code): the place is live before anything meets it, and drawn.
    pub(crate) fn stream_put(&mut self, world: &mut World) {
        self.follow_sections(world);
        let (at, n) = self.streamed_places(world);
        let crossed = |s: &Streaming| s.cells.crossed(&at[..n]);
        if self.streaming.as_ref().is_some_and(crossed) {
            self.stream(world);
        }
    }

    /// The bodies that crossed a cell on the step just taken.
    pub(crate) fn stream_bodies(&mut self, world: &mut World, bodies: &[ObjectRef]) {
        let (at, n) = self.streamed_places(world);
        let at = &at[..n];
        let Some(streaming) = self.streaming.as_mut() else {
            return;
        };
        let (mut things, mut brushes) = (Vec::new(), Vec::new());
        for o in bodies {
            match *o {
                ObjectRef::Thing(h) => things.push(h),
                ObjectRef::Brush(h) => {
                    let b = bounds_of_body(world, &self.solver, &self.props.brush_poses, h);
                    brushes.extend(b.map(|b| {
                        let range = cell_range(b[0], b[2], b[3], b[5], streaming.cells.cell_size);
                        (h.slot, Some((h, range)))
                    }));
                }
            }
        }
        let log = &mut self.write_log;
        let mut switched = streaming.refile_brushes(world, log, brushes, at);
        switched |= streaming.refile_things(world, log, &things, at);
        self.streamed(world, switched);
    }

    /// A save has put the world back: what it moved is filed where it was
    /// put (the parked and the movers as their journals name them, and the
    /// residents), then the cells round the players are switched on.
    pub(crate) fn stream_restored(&mut self, world: &mut World) {
        self.fit_streaming();
        self.find_bots(world);
        let (at, n) = self.streamed_places(world);
        let Some(streaming) = self.streaming.as_mut() else {
            return;
        };
        let (log, at) = (&mut self.write_log, &at[..n]);
        let moved = (&mut self.gameplay.state.movers, &self.props.brush_poses);
        streaming.refile_moved(world, &self.solver, log, moved, at);
        streaming.refile_residents(world, log, at);
        streaming.tick(world, log, at);
        self.come_near(world, true);
        self.write_log.flush(world);
        self.streamed(world, false);
        self.grid
            .sync(world, &self.gameplay.state.movers, &self.solver);
    }

    /// What was switched on is made, where nothing has come near it before
    /// ([`crate::approach`]), and what was switched reaches the AI and the
    /// grid.
    fn streamed(&mut self, world: &mut World, switched: bool) {
        if switched {
            self.come_near(world, true);
            self.grid
                .sync_in_tick(world, &self.gameplay.state.movers, &self.solver);
        }
    }
}
