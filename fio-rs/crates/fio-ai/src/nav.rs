//! A monster's way round, in a map with a navigation file (Rust only).
//!
//! Its orders (a patrol's next stop, `walk_to`, `target_name`, whoever it
//! chases, what it heard) say where it goes; this only says how. While the
//! straight way there is clear for the body of its mesh it goes straight;
//! else it takes the mesh's route: from node to node, through doors, into
//! portals, and on movers, which it waits for, rides and gets off. With no
//! route it does what a monster of a map without navigation does.
//!
//! [`MonsterAi::nav`] is `None` in such a map, and nothing here runs.
//!
//! Everything is worked out in the monsters' order, on one thread, and only
//! [`LOOKS`] monsters look for their way in one tick. The routes are shared,
//! and worked out again only when a door, mover, portal or link changes.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use fio_math::Vec3;
use fio_nav::body::{self, Block, Live, Walls};
use fio_nav::ride::{beside, reach, Line};
use fio_nav::route::{Gate, Graph, Shared, Ways};
use fio_nav::scene::{body_of, portal_link, portals_of, Portal};
use fio_nav::{distance, LinkKind, Mesh, Navigation, StuckSpot, Users, MONSTER_KEY, NO_MESH, P3};
use fio_world::fasthash::FastMap;
use fio_world::{Handle, ObjectRef, World};

use crate::ai::{glen, pos32, pos64, props, set_pos, set_pos_v, Cx, MonsterAi};
use crate::constants::{monster_opens_doors, MONSTER_MOVE_SPEED};
use crate::debug::name_of;
use crate::facing::face_direction;
use crate::host::DOOR_OPEN;
use crate::portals::mouth_clear;
use crate::props::{get_str, monster_type, truthy};
use crate::terrain::half_height;

/// How many monsters may look for their way in one tick.
const LOOKS: u32 = 8;
/// A monster looks again after so many ticks (half a second).
const LOOK_EVERY: u64 = 15;
/// Where it goes has moved this far: it looks again, but not at once.
const GOAL_MOVED: f64 = 48.0;
const LOOK_SOON: u64 = 6;
/// It is at a node this near it.
const ARRIVE: f64 = 24.0;
/// How many of the nearest nodes are tried to get onto a mesh, and how many
/// of them have to be in sight for it to be enough.
const TRIED: usize = 16;
const ENOUGH: usize = 5;
/// With none in sight, one this near will do.
const NEAR: f64 = 256.0;
/// It is stuck when it has not got this far in so many seconds.
const STUCK_REACH: f64 = 24.0;
const STUCK_SECONDS: f64 = 3.0;
/// Two places nearer than this are one [`StuckSpot`].
const ONE_SPOT: f64 = 64.0;
/// A door that would not open or a mover that did not come is left alone for
/// so many ticks.
const CLOSED_TICKS: u64 = 600;
/// A mover is at its stop this near it.
const AT_STOP: f64 = 24.0;
const NONE: u32 = u32::MAX;
/// No [`Nav::versions`]: the gates have changed since.
const STALE: u64 = u64::MAX;

/// What a wire does to a node or link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    On,
    Off,
    Toggle,
}

impl Switch {
    /// The input's name, in any case.
    pub fn of_input(input: &str) -> Option<Switch> {
        ["enable", "disable", "toggle"].iter().position(|n| input.eq_ignore_ascii_case(n)).map(|i| [Switch::On, Switch::Off, Switch::Toggle][i])
    }
}

/// What a link's door, mover or portal says now.
#[derive(Clone, Debug, PartialEq)]
enum Now {
    Open,
    Shut,
    /// For those who open doors; for the others it is there when it is open.
    Door { opens: bool, open: bool, key: String },
}

/// The trips of a mover's link: from where to where the mover goes, and what
/// it costs, along the link and back.
type Trips = [Option<(P3, P3, f64)>; 2];

#[derive(Debug)]
struct Ready {
    graph: Graph,
    shared: Shared,
    /// The nodes a place is got to from, by its square: how far, and which.
    ends: FastMap<(i64, i64, i64), Arc<Vec<(f64, u32)>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Beside the mover's stop.
    Wait,
    Board,
    Ride,
    GetOff,
    /// Walking into the portal.
    Portal,
}

const PHASES: [(Phase, &str); 5] = [(Phase::Wait, "wait"), (Phase::Board, "board"), (Phase::Ride, "ride"), (Phase::GetOff, "off"), (Phase::Portal, "portal")];

/// On a link that takes more than walking.
#[derive(Clone, Debug, PartialEq)]
struct Leg {
    link: u32,
    from: u32,
    to: u32,
    phase: Phase,
    waited: f64,
    /// Where the mover was when it was last carried along.
    was: P3,
}

#[derive(Clone, Debug, PartialEq)]
enum Going {
    /// No way was found: as without navigation.
    AsEver,
    Straight,
    /// To the node `to` ([`NONE`]: from there straight to the goal), by the
    /// link `by` ([`NONE`]: none), on the way to the node `last`.
    Route { to: u32, by: u32, last: u32, leg: Option<Leg> },
}

/// One monster's way.
#[derive(Clone, Debug, PartialEq)]
struct Follow {
    /// Where it goes (feet), and the order's own place that is for.
    goal: P3,
    asked: P3,
    /// Where that was at its last look.
    seen: P3,
    mesh: usize,
    going: Going,
    /// The tick of its next look, and of its last.
    look: u64,
    looked: u64,
    /// The gates it looked at.
    version: u64,
    /// Where it last got on, and for how long it has not.
    anchor: P3,
    held: f64,
    counted: bool,
}

/// How a tick by navigation went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Went {
    Straight,
    /// On its route, which may lead away from where it goes.
    Round,
    /// It stands, for a door or a mover.
    Waiting,
    Held,
}

/// The navigation of a map in Play.
#[derive(Debug, Default)]
pub struct Nav {
    /// As the map has it, with what wires switched.
    pub doc: Arc<Navigation>,
    /// Per mesh: its body without its nodes, walking and flying.
    bodies: Vec<[Mesh; 2]>,
    /// Per mesh and link.
    now: Vec<Vec<Now>>,
    /// (`None`: not read yet, for its mover has not been in the world.)
    trips: Vec<Vec<Option<Trips>>>,
    portals: Vec<Portal>,
    /// The portal table `portals` was read at.
    sight: Option<u64>,
    /// Counts up as the gates change: for monsters that open doors, and for
    /// the others.
    versions: [u64; 2],
    ready: BTreeMap<(usize, bool), Ready>,
    follows: FastMap<Handle, Follow>,
    /// Those on a mover, in the order they got on.
    riders: Vec<Handle>,
    /// Links left alone until a tick.
    closed: Vec<(usize, u32, u64)>,
    tick: u64,
    looks: u32,
    /// Put back from a save, and the gates not looked at since.
    put_back: bool,
    missing: Vec<String>,
    /// Where monsters got stuck.
    pub stuck: Vec<StuckSpot>,
    /// Lines for the console, until somebody takes them.
    pub told: Vec<String>,
    /// How many routes were worked out.
    pub worked_out: u64,
}

fn feet_of(cx: &Cx, monster: Handle, at: Vec3) -> P3 {
    [at.x as f64, at.y as f64 - half_height(cx, monster), at.z as f64]
}

fn flat(a: P3, b: P3) -> f64 {
    fio_physics::num::py_hypot(a[0] - b[0], a[2] - b[2])
}

fn brush(world: &World, id: &str) -> Option<Handle> {
    match world.lookup_id(id)? {
        ObjectRef::Brush(h) => Some(h),
        ObjectRef::Thing(_) => None,
    }
}

impl Nav {
    /// `None`: there is nothing to go by.
    pub fn new(doc: Arc<Navigation>) -> Option<Box<Nav>> {
        if doc.is_empty() {
            return None;
        }
        let body = |m: &Mesh, used_by| Mesh { nodes: Vec::new(), links: Vec::new(), used_by, ..m.clone() };
        Some(Box::new(Nav {
            bodies: doc.meshes.iter().map(|m| [body(m, Users::Human), body(m, Users::Flying)]).collect(),
            // (Unknown until they are looked at: doors open, the rest shut.)
            now: doc.meshes.iter().map(|m| m.links.iter().map(|l| if matches!(l.kind, LinkKind::Mover) { Now::Shut } else { Now::Open }).collect()).collect(),
            trips: doc.meshes.iter().map(|m| vec![None; m.links.len()]).collect(),
            doc,
            ..Default::default()
        }))
    }

    /// Turn nodes and links on or off by their UUIDs (a node by its name
    /// too), one after another: once over the meshes, however many there are.
    pub fn switch(&mut self, asked: &[(String, Switch)]) {
        /// What was asked of one name: the last that says which, and the
        /// places of the toggles.
        #[derive(Default)]
        struct Asks(Option<(usize, bool)>, Vec<usize>);
        let mut by_name: HashMap<&str, Asks> = HashMap::new();
        for (i, (id, how)) in asked.iter().enumerate() {
            let a = by_name.entry(id).or_default();
            match how {
                Switch::Toggle => a.1.push(i),
                _ => a.0 = Some((i, *how == Switch::On)),
            }
        }
        let mut found = false;
        let mut set = |on: &mut bool, asks: [Option<&Asks>; 2]| {
            let asks = || asks.iter().flatten();
            let last = asks().filter_map(|a| a.0).max();
            let toggles: usize = asks().map(|a| a.1.len() - a.1.partition_point(|&i| last.is_some_and(|l| i < l.0))).sum();
            *on = last.map_or(*on, |l| l.1) ^ (toggles % 2 == 1);
            found |= asks().next().is_some();
        };
        let doc = Arc::make_mut(&mut self.doc);
        for mesh in &mut doc.meshes {
            for n in &mut mesh.nodes {
                let named = Some(&n.name).filter(|m| !m.is_empty() && **m != n.id);
                set(&mut n.on, [by_name.get(n.id.as_str()), named.and_then(|m| by_name.get(m.as_str()))]);
            }
            for l in &mut mesh.links {
                set(&mut l.on, [by_name.get(l.id.as_str()), None]);
            }
        }
        if found {
            self.changed([true, true]);
        }
    }

    fn changed(&mut self, which: [bool; 2]) {
        for (i, opens) in [(0, true), (1, false)] {
            if which[i] {
                self.versions[i] += 1;
                self.ready.retain(|k, _| k.1 != opens);
            }
        }
    }

    /// Look at what the links go through.
    fn look_at_gates(&mut self, cx: &Cx, sight: u64) {
        let doc = self.doc.clone();
        let mut changed = [false; 2];
        if self.sight != Some(sight) {
            self.sight = Some(sight);
            let mut all = portals_of(cx.world);
            // One that is put away for now is as it last was.
            all.extend(self.portals.iter().filter(|p| !all.iter().any(|q| q.id == p.id)).cloned().collect::<Vec<_>>());
            let same = |a: &Portal, b: &Portal| a.id == b.id && a.on == b.on && a.to == b.to && a.width == b.width && a.height == b.height;
            if all.len() != self.portals.len() || !all.iter().zip(&self.portals).all(|(a, b)| same(a, b)) {
                changed = [true; 2];
            }
            self.portals = all;
        }
        let mut lines = HashMap::new();
        for (m, mesh) in doc.meshes.iter().enumerate() {
            for (i, link) in mesh.links.iter().enumerate() {
                let now = match link.kind {
                    LinkKind::Door => {
                        let Some(h) = brush(cx.world, &link.object) else { continue };
                        match cx.host.door(cx.world, h) {
                            None => Now::Open,
                            Some(d) => Now::Door { opens: d.code == DOOR_OPEN || !d.locked, open: d.code == DOOR_OPEN, key: d.key_name },
                        }
                    }
                    LinkKind::Mover => {
                        let Some(h) = brush(cx.world, &link.object) else { continue };
                        self.trips[m][i].get_or_insert_with(|| Self::read_trips(cx, mesh, link, h, &mut lines));
                        if cx.host.mover(cx.world, h).is_some_and(|v| v.running) { Now::Open } else { Now::Shut }
                    }
                    _ => continue,
                };
                let was = &mut self.now[m][i];
                if *was == now {
                    continue;
                }
                match (&*was, &now) {
                    (Now::Door { opens: a, key: j, .. }, Now::Door { opens: b, key: k, .. }) if a == b && j == k => changed[1] = true,
                    _ => changed = [true; 2],
                }
                *was = now;
            }
        }
        let tick = self.tick;
        let had = self.closed.len();
        self.closed.retain(|c| c.2 > tick);
        if self.closed.len() != had {
            changed = [true; 2];
        }
        self.changed(changed);
    }

    /// The trips of a mover's link, by the line it was made to go (`lines`:
    /// those read already).
    fn read_trips(cx: &Cx, mesh: &Mesh, link: &fio_nav::Link, mover: Handle, lines: &mut HashMap<Handle, Line>) -> Trips {
        let (Some(view), Some(rec), Some((a, b))) = (cx.host.mover(cx.world, mover), cx.world.brushes.record(mover), mesh.ends(link)) else { return [None, None] };
        let line = lines.entry(mover).or_insert_with(|| Line::of(cx.world, rec, view.original));
        let near = |p: P3| move |stop: P3| beside(view.half, stop, p, reach(mesh.wide), mesh.step_up);
        [line.between(near(a), near(b)), line.between(near(b), near(a))]
    }

    fn ready(&mut self, mesh: usize, opens: bool) -> &mut Ready {
        let (doc, now, trips, portals, closed) = (&self.doc, &self.now, &self.trips, &self.portals, &self.closed);
        self.ready.entry((mesh, opens)).or_insert_with(|| {
            let m = &doc.meshes[mesh];
            // The key a door asks for now, not the one the link was marked with.
            let mut with_keys = Mesh { links: m.links.clone(), nodes: m.nodes.clone(), ..m.clone() };
            for (l, now) in with_keys.links.iter_mut().zip(&now[mesh]) {
                if let Now::Door { key, .. } = now {
                    l.needs.clone_from(key);
                }
            }
            let gate = |i: usize| {
                if closed.iter().any(|c| c.0 == mesh && c.1 as usize == i) {
                    return Gate::Shut;
                }
                match &now[mesh][i] {
                    Now::Shut => Gate::Shut,
                    Now::Door { opens: o, open, .. } => if if opens { *o } else { *open } { Gate::Open } else { Gate::Shut },
                    Now::Open if m.links[i].kind == LinkKind::Mover => {
                        let cost = |t: &Option<(P3, P3, f64)>| t.map_or(f64::INFINITY, |t| t.2);
                        let [there, back] = &trips[mesh][i].unwrap_or_default();
                        Gate::Ride { there: cost(there), back: cost(back) }
                    }
                    Now::Open => Gate::Open,
                }
            };
            Ready { graph: Graph::new(&with_keys, portals, &gate), shared: Shared::default(), ends: FastMap::default() }
        })
    }

    fn count_stuck(&mut self, mesh: usize, at: P3) {
        let id = &self.doc.meshes[mesh].id;
        match self.stuck.iter_mut().find(|s| s.mesh == *id && distance(s.pos, at) <= ONE_SPOT) {
            Some(s) => s.times += 1,
            None => self.stuck.push(StuckSpot { mesh: id.clone(), pos: at, times: 1 }),
        }
    }

    /// Leave a link alone for a while.
    fn close(&mut self, mesh: usize, link: u32) {
        self.closed.push((mesh, link, self.tick + CLOSED_TICKS));
        self.changed([true, true]);
    }

}

/// The nodes that are got to straight from `at` (or the other way round, for
/// `back`), nearest first; else the nearest one, if it is near.
fn nodes_near(live: &Live, cx: &Cx, graph: &Graph, body: &Mesh, who: Who, at: P3, back: bool) -> Vec<(f64, u32)> {
    let mut all: Vec<(f64, u32)> = (0..graph.places.len()).filter(|&i| graph.node_on[i]).map(|i| (distance(graph.places[i], at), i as u32)).collect();
    let nearer = |a: &(f64, u32), b: &(f64, u32)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
    if all.len() > TRIED {
        all.select_nth_unstable_by(TRIED, nearer);
        all.truncate(TRIED);
    }
    all.sort_unstable_by(nearer);
    let clear = |i: u32| {
        let p = graph.places[i as usize];
        let (a, b) = if back { (p, at) } else { (at, p) };
        let way = body::way(live, body, a, b, false);
        way.clear && who.passes(cx, &way.doors)
    };
    let mut seen: Vec<(f64, u32)> = Vec::new();
    for &n in &all {
        if clear(n.1) {
            seen.push(n);
            if seen.len() >= ENOUGH {
                break;
            }
        }
    }
    if seen.is_empty() {
        seen.extend(all.first().filter(|n| n.0 <= NEAR));
    }
    seen
}

/// Whom doors let by.
#[derive(Clone, Copy)]
struct Who {
    monster: Handle,
    opens: bool,
}

impl Who {
    fn passes(self, cx: &Cx, doors: &[String]) -> bool {
        doors.iter().all(|id| {
            let Some(view) = brush(cx.world, id).and_then(|h| cx.host.door(cx.world, h)) else { return true };
            let key = || !view.needs_key || crate::inventory::has_key(cx.world, self.monster, &view.key_name);
            view.code == DOOR_OPEN || (self.opens && !view.locked && key())
        })
    }
}

/// A step's body among what there is now.
struct Room<'a> {
    live: Live<'a>,
    body: &'a Mesh,
    /// The mover it steps onto or rides.
    on: Option<Handle>,
    /// How far under its middle its feet are.
    half: f64,
}

impl Room<'_> {
    fn free(&self, ai: &MonsterAi, cx: &Cx, middle: Vec3, wide: f64) -> bool {
        let (x, y, z) = (middle.x as f64, middle.y as f64, middle.z as f64);
        if !ai.portal_sight.is_empty() {
            if let Ok(clear) = mouth_clear(&ai.portal_sight, cx.grid, [x, y, z], wide * 0.5) {
                return clear;
            }
        }
        let (tall, step) = (self.body.tall, if self.body.flies() { 0.0 } else { self.body.step_up });
        let feet = [x, y - self.half, z];
        // It squeezes through any door.
        let around = wide * 0.5 + 8.0;
        let mut wide = wide;
        let is_door = |b: &Block| b.is_door;
        let (lo, hi) = ([x - around, feet[1] + step, z - around], [x + around, feet[1] + tall, z + around]);
        if cx.grid.has_doors() {
            self.live.each(lo, hi, &mut |b| {
                // (By the doorway: it may stand open.)
                if is_door(b) {
                    if let Some(d) = cx.host.door(cx.world, self.live.handle(b)) {
                        wide = wide.min(2.0 * d.half[0].max(d.half[2]));
                    }
                }
                false
            });
        }
        let (lo, hi) = body::box_of(feet, wide, tall, step);
        !self.live.each(lo, hi, &mut |b| {
            if !b.meets(lo, hi) {
                return false;
            }
            if is_door(b) {
                return cx.host.door(cx.world, self.live.handle(b)).is_none_or(|d| d.code != DOOR_OPEN);
            }
            !(b.is_mover && self.on == Some(self.live.handle(b)))
        })
    }
}

impl MonsterAi {
    /// Give the monsters a navigation, or take it from them.
    pub fn set_navigation(&mut self, doc: Option<Arc<Navigation>>) {
        self.nav = doc.and_then(Nav::new);
    }

    /// Whether a monster goes by a mesh.
    pub(crate) fn nav_has(&mut self, world: &World, monster: Handle) -> bool {
        if self.nav.is_none() {
            return false;
        }
        let p = props(world, monster);
        self.nav_mesh(world, monster, monster_type(p) == "flying").is_some()
    }

    fn nav_mesh(&mut self, world: &World, monster: Handle, flying: bool) -> Option<usize> {
        let nav = self.nav.as_mut()?;
        let p = props(world, monster);
        let row = get_str(p, MONSTER_KEY).trim();
        let id = match nav.doc.mesh_of(row, flying, body_of(p)) {
            Some(m) => &m.id,
            None => {
                if !row.is_empty() && row != NO_MESH && !nav.missing.iter().any(|m| m == row) {
                    nav.missing.push(row.to_string());
                    nav.told.push(format!("Navigation: {} is to go by a mesh that is not there; it goes without", name_of(world, monster)));
                }
                return None;
            }
        };
        let at = nav.doc.meshes.iter().position(|m| m.id == *id)?;
        (!nav.doc.meshes[at].nodes.is_empty()).then_some(at)
    }

    /// Before the monsters' tick: what the links go through, and those on
    /// movers are carried along.
    pub(crate) fn nav_tick(&mut self, cx: &mut Cx) {
        let Some(mut nav) = self.nav.take() else { return };
        nav.tick += 1;
        nav.looks = LOOKS;
        // (The generation of a table that was never made is 0.)
        nav.look_at_gates(cx, self.portal_sight.generation);
        if std::mem::take(&mut nav.put_back) {
            // They were seen before the save: nobody looks again for them.
            for (h, f) in nav.follows.iter_mut().filter(|(_, f)| f.version != STALE) {
                f.version = nav.versions[usize::from(!monster_opens_doors(props(cx.world, *h)))];
            }
        }
        if nav.tick % 600 == 0 {
            nav.follows.retain(|h, _| cx.world.things.row(*h).is_some());
        }
        for rider in std::mem::take(&mut nav.riders) {
            if self.nav_carry(cx, &mut nav, rider) {
                nav.riders.push(rider);
            }
        }
        self.nav = Some(nav);
    }

    /// Move a rider with its mover; false when it is on it no more.
    fn nav_carry(&mut self, cx: &mut Cx, nav: &mut Nav, rider: Handle) -> bool {
        let gone = cx.world.things.row(rider).is_none() || truthy(props(cx.world, rider), "dead");
        let mesh = nav.follows.get(&rider).map_or(0, |f| f.mesh);
        let Some(Going::Route { leg: Some(leg), .. }) = nav.follows.get_mut(&rider).filter(|_| !gone).map(|f| &mut f.going) else { return false };
        if !matches!(leg.phase, Phase::Ride | Phase::GetOff) {
            return false;
        }
        let object = &nav.doc.meshes[mesh].links[leg.link as usize].object;
        let Some(v) = brush(cx.world, object).and_then(|h| cx.host.mover(cx.world, h)) else { return false };
        let half = half_height(cx, rider);
        let at = pos64(cx.world, rider);
        // On its deck as that was.
        let on = (at[0] - leg.was[0]).abs() <= v.half[0] && (at[2] - leg.was[2]).abs() <= v.half[2] && (at[1] - half - leg.was[1] - v.half[1]).abs() <= 40.0;
        let was = std::mem::replace(&mut leg.was, v.pos);
        if on && v.pos != was {
            set_pos(cx.world, rider, [at[0] + v.pos[0] - was[0], v.pos[1] + v.half[1] + half, at[2] + v.pos[2] - was[2]]);
            if let Some(st) = self.states.get_mut(&rider) {
                st.vel_y = 0.0;
            }
        }
        true
    }

    /// It went through a portal pair.
    pub(crate) fn nav_through(&mut self, monster: Handle) {
        let Some(nav) = self.nav.as_mut() else { return };
        let tick = nav.tick;
        let Some(f) = nav.follows.get_mut(&monster) else { return };
        match &mut f.going {
            Going::Route { to, leg, .. } if leg.as_ref().is_some_and(|l| l.phase == Phase::Portal) => {
                *to = leg.take().map_or(NONE, |l| l.to);
            }
            // Not where it was going by.
            _ => f.going = Going::AsEver,
        }
        f.look = tick;
    }

    /// One tick of the way of `monster`, its middle at `here`, to `goal`, at
    /// `speed` units a second. `None`: there is no navigation for it, or no
    /// way: it goes as it would without.
    pub(crate) fn nav_walk(&mut self, cx: &mut Cx, monster: Handle, flying: bool, here: Vec3, goal: Vec3, speed: f64, delta: f64) -> Option<Went> {
        self.nav.as_ref()?;
        if self.gravity.current.is_some() {
            return None; // another way up: the mesh is not for it
        }
        let mesh = self.nav_mesh(cx.world, monster, flying)?;
        let mut nav = self.nav.take()?;
        let mut follow = nav.follows.remove(&monster).filter(|f| f.mesh == mesh);
        let went = self.nav_go(cx, &mut nav, &mut follow, monster, flying, mesh, here, goal, speed, delta);
        if let Some(f) = follow {
            nav.follows.insert(monster, f);
        }
        self.nav = Some(nav);
        went
    }

    #[allow(clippy::too_many_arguments)]
    fn nav_go(&mut self, cx: &mut Cx, nav: &mut Nav, follow: &mut Option<Follow>, monster: Handle, flying: bool, mesh: usize, here: Vec3, goal: Vec3, speed: f64, delta: f64) -> Option<Went> {
        let feet = feet_of(cx, monster, here);
        let half = here.y as f64 - feet[1];
        let asked = [goal.x as f64, goal.y as f64, goal.z as f64];
        let who = Who { monster, opens: monster_opens_doors(props(cx.world, monster)) };
        let version = nav.versions[usize::from(!who.opens)];
        let tick = nav.tick;
        let f = follow.get_or_insert_with(|| Follow { goal: asked, asked: [f64::NAN; 3], seen: asked, mesh, going: Going::AsEver, look: tick, looked: 0, version, anchor: feet, held: 0.0, counted: false });
        if f.asked != asked {
            // Its feet there: on the floor under it, for one that walks.
            let live = Live { grid: cx.grid, world: cx.world };
            let under = if flying { None } else { body::floor(&live, asked, 1.0).filter(|y| asked[1] - y <= body::DEEPEST_DROP) };
            f.asked = asked;
            f.goal = [asked[0], under.unwrap_or(asked[1] - half), asked[2]];
            if distance(f.goal, f.seen) > GOAL_MOVED {
                f.look = f.look.min(f.looked + LOOK_SOON);
            }
        }
        // ---- which way ----
        let busy = matches!(&f.going, Going::Route { leg: Some(l), .. } if l.phase != Phase::Wait);
        let stale = f.version != version;
        if !busy && (stale || f.look <= tick) && nav.looks > 0 {
            nav.looks -= 1;
            f.version = version;
            f.looked = tick;
            f.seen = f.goal;
            // (Longer when there are more than can look in that time.)
            f.look = tick + LOOK_EVERY.max(nav.follows.len() as u64 / u64::from(LOOKS) + 1);
            self.nav_look(cx, nav, f, who, feet, stale);
        }
        let went = match f.going {
            Going::AsEver => None,
            Going::Straight => Some(self.nav_step(cx, nav, f.mesh, monster, flying, here, goal, None, speed, delta)),
            Going::Route { .. } => self.nav_route(cx, nav, f, who, flying, here, goal, speed, delta),
        };
        // ---- does it get on? ----
        let now = feet_of(cx, monster, pos32(cx.world, monster));
        if went == Some(Went::Waiting) || distance(now, f.anchor) > STUCK_REACH {
            if went != Some(Went::Waiting) {
                f.counted = false;
            }
            f.anchor = now;
            f.held = 0.0;
        } else {
            f.held += delta;
        }
        if f.held >= STUCK_SECONDS.max(2.0 * STUCK_REACH / speed.max(1.0)) {
            f.held = 0.0;
            f.look = tick;
            if !std::mem::replace(&mut f.counted, true) {
                nav.count_stuck(f.mesh, now);
            }
            if let Going::Route { by, leg: None, .. } = f.going {
                // A door on its way that would not open.
                if by != NONE && nav.doc.meshes[f.mesh].links[by as usize].kind == LinkKind::Door {
                    nav.close(f.mesh, by);
                }
                f.going = Going::AsEver;
            }
        }
        went
    }

    /// Straight there, or by which nodes.
    fn nav_look(&mut self, cx: &Cx, nav: &mut Nav, f: &mut Follow, who: Who, feet: P3, stale: bool) {
        let flying = usize::from(monster_type(props(cx.world, who.monster)) == "flying");
        let live = Live { grid: cx.grid, world: cx.world };
        let (body, goal) = (nav.bodies[f.mesh][flying].clone(), f.goal);
        let straight = body::way(&live, &body, feet, goal, false);
        if straight.clear && who.passes(cx, &straight.doors) {
            f.going = Going::Straight;
            return;
        }
        if !stale && matches!(&f.going, Going::Route { leg: Some(_), .. }) {
            return; // it goes on waiting
        }
        let on = match f.going {
            Going::Route { to, by, .. } if to != NONE && by != NONE => Some((to, by)),
            _ => None,
        };
        f.going = Going::AsEver;
        let ready = nav.ready(f.mesh, who.opens);
        let square = goal.map(|v| (v / 32.0).floor() as i64);
        let key = (square[0], square[1], square[2]);
        let ends = match ready.ends.get(&key) {
            Some(e) => e.clone(),
            None => {
                let e = Arc::new(nodes_near(&live, cx, &ready.graph, &body, who, goal, true));
                if ready.ends.len() >= 256 {
                    ready.ends.clear();
                }
                ready.ends.insert(key, e.clone());
                e
            }
        };
        if ends.is_empty() {
            return;
        }
        let keys = ready.graph.held(|k| crate::inventory::has_key(cx.world, who.monster, k));
        let mut starts = nodes_near(&live, cx, &ready.graph, &body, who, feet, false);
        // On a link that is still open it goes on, though something pokes into
        // the way: the nearest node may be the one it came from, for ever.
        if let Some((to, by)) = on {
            let open = ready.graph.edges.iter().any(|e| e.to == to && e.link == by && e.key & !keys == 0);
            if open && starts.iter().all(|s| s.1 != to) {
                starts.push((distance(ready.graph.places[to as usize], feet), to));
            }
        }
        let before = ready.shared.worked_out;
        let mut best: Option<(f64, u32, u32)> = None;
        for &(last, end) in ends.iter() {
            let ways = ready.shared.ways(&ready.graph, end as usize, keys);
            for &(first, start) in &starts {
                let cost = first + ways.cost[start as usize] + last;
                if cost.is_finite() && best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, start, end));
                }
            }
        }
        let more = ready.shared.worked_out - before;
        nav.worked_out += more;
        if let Some((_, to, last)) = best {
            let by = on.filter(|o| o.0 == to).map_or(NONE, |o| o.1);
            f.going = Going::Route { to, by, last, leg: None };
        }
    }

    /// The way on from `node`: the edge to take, `None` at the last node.
    fn nav_next(&self, cx: &Cx, nav: &mut Nav, mesh: usize, who: Who, node: u32, last: u32) -> Option<Option<fio_nav::route::Edge>> {
        if node == last {
            return Some(None);
        }
        let ready = nav.ready(mesh, who.opens);
        let keys = ready.graph.held(|k| crate::inventory::has_key(cx.world, who.monster, k));
        let ways: Arc<Ways> = ready.shared.ways(&ready.graph, last as usize, keys);
        let next = *ways.next.get(node as usize)?;
        (next != NONE).then(|| Some(ready.graph.edges[next as usize]))
    }

    #[allow(clippy::too_many_arguments)]
    fn nav_route(&mut self, cx: &mut Cx, nav: &mut Nav, f: &mut Follow, who: Who, flying: bool, here: Vec3, goal: Vec3, speed: f64, delta: f64) -> Option<Went> {
        let (mesh, monster) = (f.mesh, who.monster);
        let body = nav.bodies[mesh][usize::from(flying)].clone();
        let feet = feet_of(cx, monster, here);
        let half = here.y as f64 - feet[1];
        let place = |nav: &Nav, node: u32| nav.doc.meshes[mesh].nodes[node as usize].pos;
        let middle = |p: P3| Vec3::new(p[0] as f32, (p[1] + half) as f32, p[2] as f32);
        for _ in 0..4 {
            let Going::Route { to, last, leg, .. } = &mut f.going else { return None };
            if let Some(l) = leg {
                let doc = nav.doc.clone();
                let link = &doc.meshes[mesh].links[l.link as usize];
                let there = link.a == doc.meshes[mesh].nodes[l.from as usize].id;
                if l.phase == Phase::Portal {
                    // Into the opening, on its own height.
                    let entrance = portal_link(&nav.portals, link).map(|p| if there { p.from.0 } else { p.to.0 });
                    let pair = entrance.and_then(|id| match cx.world.lookup_id(&id) {
                        Some(ObjectRef::Thing(h)) => self.portal_sight.pairs.iter().find(|p| p.entrance == h).copied(),
                        _ => None,
                    });
                    let Some(pair) = pair else {
                        // It closed.
                        f.look = nav.tick;
                        f.going = Going::AsEver;
                        return Some(Went::Waiting);
                    };
                    let n = pair.a_basis[2];
                    let into = [pair.a_pos[0] - n[0] * 48.0, feet[1], pair.a_pos[2] - n[2] * 48.0];
                    let went = self.nav_step(cx, nav, mesh, monster, flying, here, middle(into), None, speed, delta);
                    return Some(if went == Went::Straight { Went::Round } else { went });
                }
                return self.nav_ride(cx, nav, f, who, flying, here, speed, delta, there, &link.object);
            }
            if *to == NONE {
                let went = self.nav_step(cx, nav, mesh, monster, flying, here, goal, None, speed, delta);
                return Some(if went == Went::Straight { Went::Round } else { went });
            }
            let at = place(nav, *to);
            let level = if flying { ARRIVE } else { body.step_up.max(8.0) + 24.0 };
            let far = flat(at, feet);
            let on_level = (at[1] - feet[1]).abs() <= level;
            if far > ARRIVE || (!on_level && (flying || far > 2.0)) {
                let went = self.nav_step(cx, nav, mesh, monster, flying, here, middle(at), None, speed, delta);
                return Some(if went == Went::Straight { Went::Round } else { went });
            }
            if !on_level {
                // Falling to it; or not to be got to from here.
                let falls = self.states.get(&monster).is_some_and(|s| s.vel_y != 0.0);
                return Some(if falls { Went::Waiting } else { Went::Held });
            }
            // ---- there: on to the next ----
            let (node, end) = (*to, *last);
            match self.nav_next(cx, nav, mesh, who, node, end) {
                None => {
                    // The way is shut now.
                    f.look = nav.tick;
                    f.going = Going::AsEver;
                    return Some(Went::Waiting);
                }
                Some(None) => f.going = Going::Route { to: NONE, by: NONE, last: end, leg: None },
                Some(Some(e)) => {
                    let kind = nav.doc.meshes[mesh].links[e.link as usize].kind;
                    let phase = match kind {
                        LinkKind::Mover => Some(Phase::Wait),
                        LinkKind::Portal => Some(Phase::Portal),
                        _ => None,
                    };
                    let leg = phase.map(|phase| Leg { link: e.link, from: node, to: e.to, phase, waited: 0.0, was: [0.0; 3] });
                    f.going = Going::Route { to: if leg.is_some() { node } else { e.to }, by: e.link, last: end, leg };
                }
            }
        }
        Some(Went::Waiting)
    }

    /// A tick of waiting for a mover, riding it or getting off.
    #[allow(clippy::too_many_arguments)]
    fn nav_ride(&mut self, cx: &mut Cx, nav: &mut Nav, f: &mut Follow, who: Who, flying: bool, here: Vec3, speed: f64, delta: f64, there: bool, object: &str) -> Option<Went> {
        let (mesh, monster) = (f.mesh, who.monster);
        let feet = feet_of(cx, monster, here);
        let half = here.y as f64 - feet[1];
        let Going::Route { to, leg: Some(leg), .. } = &mut f.going else { return None };
        let handle = brush(cx.world, object);
        let view = handle.and_then(|h| cx.host.mover(cx.world, h));
        let trip = nav.trips[mesh][leg.link as usize].and_then(|t| t[usize::from(!there)]);
        let (Some(handle), Some(view), Some((from_stop, to_stop, cost))) = (handle, view, trip) else {
            f.look = nav.tick;
            f.going = Going::AsEver;
            return Some(Went::Waiting);
        };
        let nodes = &nav.doc.meshes[mesh].nodes;
        let (from, end) = (nodes[leg.from as usize].pos, nodes[leg.to as usize].pos);
        let body = &nav.bodies[mesh][0];
        let step_up = body.step_up.max(8.0);
        let deck = view.pos[1] + view.half[1];
        let over = (feet[0] - view.pos[0]).abs() <= view.half[0] && (feet[2] - view.pos[2]).abs() <= view.half[2];
        let aboard = over && (feet[1] - deck).abs() <= step_up + 4.0;
        let at_stop = |stop: P3| flat(stop, view.pos) <= AT_STOP && (stop[1] - view.pos[1]).abs() <= step_up;
        let middle = |p: P3| Vec3::new(p[0] as f32, (p[1] + half) as f32, p[2] as f32);
        if leg.phase == Phase::Wait && (aboard || at_stop(from_stop)) {
            leg.phase = Phase::Board;
        }
        if leg.phase == Phase::Board {
            if aboard {
                leg.phase = Phase::Ride;
                leg.was = view.pos;
                if !nav.riders.contains(&monster) {
                    nav.riders.push(monster);
                }
            } else if !at_stop(from_stop) {
                leg.phase = Phase::Wait; // too late: the next time
            }
        }
        if leg.phase == Phase::Ride && at_stop(to_stop) {
            leg.phase = Phase::GetOff;
        }
        if leg.phase == Phase::GetOff && !at_stop(to_stop) && aboard {
            leg.phase = Phase::Ride;
        }
        let phase = leg.phase;
        let was_waiting = leg.waited;
        let (aim, near) = match phase {
            Phase::Wait => {
                // Just clear of where it comes to rest.
                let clear = [view.half[0] + body.wide * 0.5 + 4.0, view.half[2] + body.wide * 0.5 + 4.0];
                let d = [from[0] - from_stop[0], from[2] - from_stop[2]];
                let inside = [0, 1].map(|k| if d[k] == 0.0 { f64::INFINITY } else { clear[k] / d[k].abs() });
                let t = inside[0].min(inside[1]);
                let p = if t.is_finite() && t < 1.0 { [from_stop[0] + d[0] * t, from[1], from_stop[2] + d[1] * t] } else { from };
                (p, 4.0)
            }
            Phase::Board => (view.pos, 0.0),
            Phase::Ride => (view.pos, 8.0),
            _ => (end, 0.0),
        };
        let aim = [aim[0], feet[1], aim[2]];
        if phase == Phase::GetOff && flat(end, feet) <= ARRIVE && (end[1] - feet[1]).abs() <= step_up + 24.0 {
            // Off it.
            *to = leg.to;
            if let Going::Route { leg, .. } = &mut f.going {
                *leg = None;
            }
            f.look = nav.tick;
            return Some(Went::Round);
        }
        if flat(aim, feet) > near {
            let ride = matches!(phase, Phase::Board | Phase::Ride | Phase::GetOff).then_some(handle);
            let went = self.nav_step(cx, nav, mesh, monster, flying, here, middle(aim), ride, speed, delta);
            if phase != Phase::Wait && phase != Phase::Ride {
                return Some(if went == Went::Straight { Went::Round } else { went });
            }
        } else if phase == Phase::Wait {
            face_direction(cx.world, monster, view.pos[0] - feet[0], view.pos[2] - feet[2]);
        }
        if let Going::Route { leg: Some(leg), .. } = &mut f.going {
            if phase == Phase::Wait {
                leg.waited = was_waiting + delta;
                // It should have come by now, twice.
                if leg.waited > cost / MONSTER_MOVE_SPEED * 2.0 + 5.0 {
                    let link = leg.link;
                    nav.close(mesh, link);
                    nav.count_stuck(mesh, feet);
                    f.look = nav.tick;
                    f.going = Going::AsEver;
                }
            }
        }
        Some(Went::Waiting)
    }

    /// A step toward `aim` (for its middle) with the mesh's body: round what
    /// it brushes against, and through doors.
    #[allow(clippy::too_many_arguments)]
    fn nav_step(&mut self, cx: &mut Cx, nav: &Nav, mesh: usize, monster: Handle, flying: bool, here: Vec3, aim: Vec3, on: Option<Handle>, speed: f64, delta: f64) -> Went {
        let mut direction = aim - here;
        if !flying {
            direction.y = 0.0;
        }
        let length = glen(direction);
        if length as f64 <= 0.001 {
            return Went::Straight;
        }
        direction = direction / length;
        face_direction(cx.world, monster, direction.x as f64, direction.z as f64);
        let door_work = self.doors.wanted(cx, monster, false);
        if door_work {
            let Some(st) = self.states.get_mut(&monster) else { return Went::Held };
            if self.doors.before_step(cx, monster, st, here, direction, length as f64, delta) {
                return Went::Waiting; // for it to open
            }
        }
        let far = (speed * delta).min(length as f64) as f32;
        let body = &nav.bodies[mesh][usize::from(flying)];
        let room = Room { live: Live { grid: cx.grid, world: cx.world }, body, on, half: half_height(cx, monster) };
        // One that stands in something gets out as a thinner one.
        // (Just off an edge, all of it but its middle is in the ledge.)
        let wide = [body.wide, body.wide * 0.5].into_iter().find(|w| room.free(self, cx, here, *w)).unwrap_or(8.0);
        let goes = |to: Vec3| room.free(self, cx, to, wide) && !self.hill_stops(cx, monster, here, to);
        let step = direction * far;
        let mut moved = Some(here + step).filter(|p| goes(*p));
        if moved.is_none() {
            // Aside, to where the way on is free.
            let side = if flying && direction.x.abs() + direction.z.abs() < 1e-3 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(-direction.z, 0.0, direction.x) };
            let ahead = direction * far.max(8.0);
            let most = (body.wide * 0.5 / 8.0).ceil() as i32 + 1;
            moved = (1..=most).flat_map(|k| [k, -k]).find_map(|k| {
                let d = side * (k as f32 * 8.0);
                let to = here + side * (far * k.signum() as f32);
                (goes(here + d) && goes(here + d + ahead) && goes(to)).then_some(to)
            });
        }
        let moved = moved.or_else(|| {
            let slides = [Vec3::new(here.x + step.x, here.y, here.z), Vec3::new(here.x, here.y, here.z + step.z)];
            slides.into_iter().find(|p| glen(*p - here) > far * 0.05 && goes(*p))
        });
        let Some(moved) = moved else { return Went::Held };
        let moved = self.landed(cx, monster, flying, here, moved);
        set_pos_v(cx.world, monster, moved);
        if door_work {
            if let Some(st) = self.states.get_mut(&monster) {
                self.doors.after_step(cx, monster, st, here, moved);
            }
        }
        Went::Straight
    }
}

// ---- saved games ----

use fio_json::{Map, Value};

impl MonsterAi {
    /// What changed in the navigation since Play started: the nodes and
    /// links switched (by UUID, on or off), and who is waiting for a mover
    /// or riding one. Empty: nothing.
    pub fn save_navigation(&self, world: &World, start: Option<&Navigation>) -> Map {
        let mut out = Map::new();
        let Some(nav) = &self.nav else { return out };
        let mut switched = Map::new();
        if let Some(start) = start {
            for (was, now) in start.meshes.iter().zip(&nav.doc.meshes) {
                for (a, b) in was.nodes.iter().zip(&now.nodes).filter(|(a, b)| a.on != b.on) {
                    switched.insert(a.id.as_str(), Value::Bool(b.on));
                }
                for (a, b) in was.links.iter().zip(&now.links).filter(|(a, b)| a.on != b.on) {
                    switched.insert(a.id.as_str(), Value::Bool(b.on));
                }
            }
        }
        if !switched.is_empty() {
            out.insert("switched", Value::Object(switched));
        }
        let mut legs = Map::new();
        let id = |h: Handle| world.things.row(h).map(|r| world.things.ids[r].to_string());
        let t = &world.things;
        for h in (0..t.len()).map(|r| t.handle(r)) {
            let Some(Follow { going: Going::Route { last, leg: Some(leg), .. }, mesh, .. }) = nav.follows.get(&h) else { continue };
            let m = &nav.doc.meshes[*mesh];
            let mut o = Map::new();
            o.insert("mesh", Value::from(m.id.as_str()));
            o.insert("link", Value::from(m.links[leg.link as usize].id.as_str()));
            for (key, node) in [("from", leg.from), ("to", leg.to), ("last", *last)] {
                o.insert(key, Value::from(m.nodes[node as usize].id.as_str()));
            }
            o.insert("phase", Value::from(PHASES.iter().find(|p| p.0 == leg.phase).map_or("", |p| p.1)));
            o.insert("waited", Value::Float(leg.waited));
            o.insert("was", Value::vec3(leg.was));
            if let Some(id) = id(h).filter(|i| !i.is_empty()) {
                legs.insert(id, Value::Object(o));
            }
        }
        if !legs.is_empty() {
            out.insert("on_the_way", Value::Object(legs));
        }
        out
    }

    /// Put back what [`Self::save_navigation`] gave, over the navigation as
    /// the map has it. What is not there any more is left out.
    pub fn restore_navigation(&mut self, world: &World, saved: &Map) {
        let object = |key: &str| saved.get(key).and_then(Value::as_object).cloned().unwrap_or_default();
        let Some(nav) = self.nav.as_mut() else { return };
        nav.follows.clear();
        nav.riders.clear();
        nav.closed.clear();
        let switched = object("switched");
        let switched: Vec<(String, Switch)> = switched.iter().map(|(id, on)| (id.to_string(), if on.truthy() { Switch::On } else { Switch::Off })).collect();
        nav.switch(&switched);
        nav.changed([true, true]);
        let (tick, versions) = (nav.tick, nav.versions);
        let on_the_way = object("on_the_way");
        // Where each node and link is, by UUID.
        let mut places: HashMap<&str, (usize, u32)> = HashMap::new();
        let doc = nav.doc.clone();
        for (at, m) in doc.meshes.iter().enumerate().filter(|_| !on_the_way.is_empty()) {
            places.extend(m.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), (at, i as u32))));
            places.extend(m.links.iter().enumerate().map(|(i, l)| (l.id.as_str(), (at, m.nodes.len() as u32 + i as u32))));
        }
        for (id, o) in on_the_way.iter() {
            let Some(ObjectRef::Thing(h)) = world.lookup_id(id) else { continue };
            let text = |key: &str| o.get(key).and_then(Value::as_str).unwrap_or("");
            let Some(mesh) = nav.doc.meshes.iter().position(|m| m.id == text("mesh")) else { continue };
            let m = &nav.doc.meshes[mesh];
            let nodes = m.nodes.len() as u32;
            let place = |key: &str| places.get(text(key)).filter(|p| p.0 == mesh).map(|p| p.1);
            let node = |key: &str| place(key).filter(|&i| i < nodes);
            let link = place("link").and_then(|i| i.checked_sub(nodes));
            let phase = PHASES.iter().find(|p| p.1 == text("phase")).map(|p| p.0);
            let (Some(link), Some(from), Some(to), Some(last), Some(phase)) = (link, node("from"), node("to"), node("last"), phase) else { continue };
            let waited = o.get("waited").and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0);
            let was = o.get("was").and_then(Value::as_vec3).filter(|v| v.iter().all(|c| c.is_finite())).unwrap_or([0.0; 3]);
            let at = pos64(world, h);
            let opens = monster_opens_doors(props(world, h));
            nav.follows.insert(
                h,
                Follow {
                    goal: at,
                    asked: [f64::NAN; 3],
                    seen: at,
                    mesh,
                    going: Going::Route { to: from, by: link, last, leg: Some(Leg { link, from, to, phase, waited, was }) },
                    look: tick + LOOK_EVERY,
                    looked: tick,
                    version: versions[usize::from(!opens)],
                    anchor: at,
                    held: 0.0,
                    counted: false,
                },
            );
            if matches!(phase, Phase::Ride | Phase::GetOff) {
                nav.riders.push(h);
            }
        }
    }

    /// The way of everyone who has one, as it stands, for the play to go on
    /// after a load as it would have. ([`Self::save_navigation`] has the legs
    /// that take more than walking.)
    pub fn save_ways(&self, world: &World) -> Map {
        let mut out = Map::new();
        let Some(nav) = self.nav.as_ref().filter(|n| !n.follows.is_empty()) else { return out };
        let t = &world.things;
        let mut ways = Map::new();
        for r in 0..t.len() {
            let h = t.handle(r);
            let Some(f) = nav.follows.get(&h).filter(|_| !t.ids[r].is_empty()) else { continue };
            let m = &nav.doc.meshes[f.mesh];
            let mut o = Map::new();
            o.insert("mesh", Value::from(m.id.as_str()));
            match &f.going {
                Going::AsEver => {}
                Going::Straight => drop(o.insert("straight", Value::Bool(true))),
                Going::Route { to, by, last, .. } => {
                    let node = |i: u32| m.nodes.get(i as usize).map_or("", |n| &n.id);
                    let link = m.links.get(*by as usize).map_or("", |l| &l.id);
                    for (key, id) in [("to", node(*to)), ("by", link), ("last", node(*last))] {
                        o.insert(key, Value::from(id));
                    }
                }
            }
            for (key, at) in [("goal", f.goal), ("seen", f.seen), ("anchor", f.anchor)] {
                o.insert(key, Value::vec3(at));
            }
            if !f.asked[0].is_nan() {
                o.insert("asked", Value::vec3(f.asked));
            }
            o.insert("held", Value::Float(f.held));
            for (key, tick) in [("look", f.look), ("looked", f.looked)] {
                o.insert(key, Value::Int(tick as i64));
            }
            let stale = f.version != nav.versions[usize::from(!monster_opens_doors(&t.props[r]))];
            for (key, _) in [("counted", f.counted), ("stale", stale)].into_iter().filter(|(_, is)| *is) {
                o.insert(key, Value::Bool(true));
            }
            ways.insert(&*t.ids[r], Value::Object(o));
        }
        out.insert("tick", Value::Int(nav.tick as i64));
        out.insert("ways", Value::Object(ways));
        let closed = nav.closed.iter().map(|c| Value::Array(vec![Value::from(nav.doc.meshes[c.0].links[c.1 as usize].id.as_str()), Value::Int(c.2 as i64)]));
        if !nav.closed.is_empty() {
            out.insert("closed", Value::Array(closed.collect()));
        }
        out
    }

    /// Put back what [`Self::save_ways`] gave, after
    /// [`Self::restore_navigation`].
    pub fn restore_ways(&mut self, world: &World, saved: &Map) {
        let Some(nav) = self.nav.as_mut() else { return };
        let int = |m: &Map, key: &str| m.get(key).and_then(Value::as_i64).unwrap_or(0).clamp(0, 1 << 52) as u64;
        nav.tick = int(saved, "tick");
        nav.put_back = true;
        let doc = nav.doc.clone();
        for c in saved.get("closed").and_then(Value::as_array).into_iter().flatten() {
            let Some([Value::Str(id), Value::Int(until)]) = c.as_array().map(|c| &c[..]) else { continue };
            let link = |m: &Mesh| m.links.iter().position(|l| *l.id == **id);
            if let Some((mesh, link)) = doc.meshes.iter().enumerate().find_map(|(at, m)| Some((at, link(m)?))) {
                nav.closed.push((mesh, link as u32, (*until).max(0) as u64));
            }
        }
        // Where each node and link is, by UUID.
        let places: Vec<HashMap<&str, u32>> = doc
            .meshes
            .iter()
            .map(|m| m.nodes.iter().map(|n| &n.id).enumerate().chain(m.links.iter().map(|l| &l.id).enumerate()).map(|(i, id)| (id.as_str(), i as u32)).collect())
            .collect();
        for (id, o) in saved.get("ways").and_then(Value::as_object).into_iter().flat_map(|w| w.iter()) {
            let (Some(ObjectRef::Thing(h)), Some(o)) = (world.lookup_id(id), o.as_object()) else { continue };
            let text = |key: &str| o.get(key).and_then(Value::as_str).unwrap_or("");
            let Some(mesh) = doc.meshes.iter().position(|m| m.id == text("mesh")) else { continue };
            let place = |key: &str, most: usize| places[mesh].get(text(key)).copied().filter(|i| (*i as usize) < most);
            let node = |key: &str| place(key, doc.meshes[mesh].nodes.len());
            let by = place("by", doc.meshes[mesh].links.len()).unwrap_or(NONE);
            let at = |key: &str| o.get(key).and_then(Value::as_vec3).filter(|v| v.iter().all(|c| c.is_finite()));
            let is = |key: &str| o.get(key).is_some_and(Value::truthy);
            let going = match nav.follows.remove(&h).map(|f| f.going) {
                Some(leg) => leg,
                None if is("straight") => Going::Straight,
                None => match node("last") {
                    // (To a node that is not there any more: it looks again.)
                    Some(last) if text("to").is_empty() || node("to").is_some() => Going::Route { to: node("to").unwrap_or(NONE), by, last, leg: None },
                    _ => Going::AsEver,
                },
            };
            let here = pos64(world, h);
            let look = int(o, "look").min(nav.tick + CLOSED_TICKS);
            let held = o.get("held").and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0);
            let version = if is("stale") { STALE } else { 0 };
            let follow = Follow {
                goal: at("goal").unwrap_or(here),
                asked: at("asked").unwrap_or([f64::NAN; 3]),
                seen: at("seen").unwrap_or(here),
                mesh,
                going,
                look,
                looked: int(o, "looked").min(nav.tick),
                version,
                anchor: at("anchor").unwrap_or(here),
                held,
                counted: is("counted"),
            };
            nav.follows.insert(h, follow);
        }
    }
}
