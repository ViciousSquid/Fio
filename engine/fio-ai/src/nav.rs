//! A monster's way round, in a map with a navigation file (Rust only).
//!
//! Its orders (a patrol's next stop, `walk_to`, `target_name`, whoever it
//! chases, what it heard) say where it goes; this only says how. While the
//! straight way there is clear for the body of its mesh it goes straight;
//! else it takes the mesh's route: from node to node, through doors, into
//! portals, and on movers, which it waits for, rides and gets off; one that
//! has `calls_lifts` also has them come and go ([`fio_nav::movers`]). With no
//! route it does what a monster of a map without navigation does.
//!
//! [`MonsterAi::nav`] is `None` in such a map, and nothing here runs.
//!
//! Under a gravity volume the floor may be a wall or a ceiling. A walker is
//! at home on the nodes that are the right way up for it, where gravity
//! holds it; all of its own way is worked out in its frame
//! ([`fio_nav::turn`]), and over a change of gravity it falls to where the
//! route goes on. Which nodes gravity holds anybody at is looked at when a
//! volume changes ([`MonsterAi::nav_pulls`]); without volumes that pull
//! monsters none of it is asked.
//!
//! Everything is worked out in the monsters' order, on one thread, and only
//! [`LOOKS`] monsters look for their way in one tick. The routes are shared,
//! and worked out again only when a door, mover, portal or link changes.
//!
//! What a tick may take has an end ([`WORK`]): on a large mesh a way may be
//! some ticks in the making, and a change takes some to be heard of
//! ([`settle`]); whoever waits goes on as before. All of it is counted in
//! nodes and ticks, never in time, so it is the same on every machine.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use fio_math::{det, Vec3};
use fio_nav::body::{self, pull_of, Block, Live, Walls};
use fio_nav::movers::{Service, To, Trip};
use fio_nav::ride::{beside, reach, Line};
use fio_nav::route::{joined, Gate, Graph, Hop, Keys, Search};
use fio_nav::scene::{body_of, portal_link, portals_of, Portal};
use fio_nav::turn::{self, flat, Foot, Pull, Turned};
use fio_nav::{distance, LinkKind, Mesh, Navigation, StuckSpot, Users, MONSTER_KEY, NO_MESH, P3};
use fio_physics::gravity_volumes::AFFECTS_MONSTERS;
use fio_world::fasthash::FastMap;
use fio_world::{Handle, ObjectRef, World};

use crate::ai::{glen, pos32, pos64, props, set_pos, set_pos_v, Cx, MonsterAi};
use crate::constants::{monster_opens_doors, MONSTER_MOVE_SPEED};
use crate::debug::name_of;
use crate::host::{MoverView, DOOR_OPEN};
use crate::portals::mouth_clear;
use crate::props::get_str;
use crate::supplies::Stock;

mod blocked;
mod detours;
pub(crate) use blocked::Stands;
mod saved;
mod stray;

/// How many monsters may look for their way in one tick.
const LOOKS: u32 = 8;
/// How many nodes may be looked at for them in one tick.
const WORK: u32 = 20_000;
/// How many ways are remembered of a mesh: at least so many, and more of a
/// small one ([`KEPT_NODES`] over its nodes).
const KEPT: usize = 64;
const KEPT_MOST: usize = 512;
const KEPT_NODES: usize = 4_000_000;
/// A monster looks again after so many ticks (half a second).
const LOOK_EVERY: u64 = 15;
/// Where it goes has moved this far: it looks again, but not at once.
const GOAL_MOVED: f64 = 48.0;
const LOOK_SOON: u64 = 6;
/// It is at a node this near it.
const ARRIVE: f64 = 24.0;
/// One that flies looks every so many ticks whether it can cut a corner.
const CUTS: u64 = 8;
/// How many of the nearest nodes are tried to get onto a mesh, and how many
/// of them have to be in sight for it to be enough.
const TRIED: usize = 16;
const ENOUGH: usize = 5;
/// With none in sight, one this near will do.
const NEAR: f64 = 256.0;
/// How often a flyer's goal is raised by 16 to get it out of the floor.
const RAISED: u8 = 4;
/// So long without getting on, and it tries a jump ([`crate::jump`]).
const HELD_BEFORE_A_JUMP: f64 = 0.4;
/// It is stuck when it has not got this far in so many seconds.
const STUCK_REACH: f64 = 24.0;
const STUCK_SECONDS: f64 = 3.0;
/// Straight on it has not to be held up as long: it only goes by the nodes
/// then. Nor on its way to a node, of which there are others.
const STRAIGHT_SECONDS: f64 = 0.6;
const NODE_SECONDS: f64 = 1.5;
/// Not held up for longer than this, one gets on.
const GETS_ON: f64 = 0.2;
/// One that walks but does not leave a place this wide for so long walks in a
/// circle: what it does there undoes itself.
const ROUND_REACH: f64 = 128.0;
const ROUND_SECONDS: f64 = 3.0;
/// Farther from where it last was than anybody gets in a tick: it was put
/// there (it died, and started anew).
const PUT_ELSEWHERE: f64 = 192.0;
/// Two places nearer than this are one [`StuckSpot`].
const ONE_SPOT: f64 = 64.0;
const MOST_STUCK: usize = 256;
/// A door that would not open or a mover that did not come is left alone for
/// so many ticks.
const CLOSED_TICKS: u64 = 600;
/// How many places one could not get to are remembered for as long, and how
/// near where it was held.
const LEFT_ALONE: usize = 4;
const HELD_NEAR: f64 = 256.0;
/// A mover is at its stop this near it.
const AT_STOP: f64 = 24.0;
const NONE: u32 = u32::MAX;
/// Whoever has called a mover, or pressed a floor, lets it get going for so
/// many ticks before pressing again; at a door that stays shut in front of
/// one that is there, it is held up for so many seconds first.
const PRESS_AGAIN: u64 = 120;
const HELD_AT_DOOR: f64 = 1.0;
/// How long it waits for a mover it can call, over what the trip takes, and
/// how long it stands on one that does not go, in seconds.
const CALL_SECONDS: f64 = 25.0;
/// None of [`Nav::versions`]: the gates have changed since.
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
        ["enable", "disable", "toggle"]
            .iter()
            .position(|n| input.eq_ignore_ascii_case(n))
            .map(|i| [Switch::On, Switch::Off, Switch::Toggle][i])
    }

    pub fn input(self) -> &'static str {
        match self {
            Switch::On => "Enable",
            Switch::Off => "Disable",
            Switch::Toggle => "Toggle",
        }
    }
}

/// What a link's door, mover or portal says now.
#[derive(Clone, Debug, PartialEq)]
enum Now {
    Open,
    Shut,
    /// For those who open doors; for the others it is there when it is open.
    Door {
        opens: bool,
        open: bool,
        key: String,
    },
}

/// The trips of a mover's link, along the link and back.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Trips {
    /// Those it makes by itself: from where to where the mover goes, and what
    /// it costs.
    line: [Option<(P3, P3, f64)>; 2],
    /// Those for who asks for them.
    called: [Option<Trip>; 2],
}

/// What a monster can do on its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Can {
    /// Open doors.
    opens: bool,
    /// Call lifts, and choose the floor.
    calls: bool,
}

/// For how many ticks at least a mesh of `nodes` stays as it was when last
/// looked at, however often its links change: none, for one of a common size.
fn settle(nodes: usize) -> u64 {
    (nodes as u64 / 2000).min(30)
}

/// The square a place is in.
type Square = (i64, i64, i64);
/// The searches over a mesh: to each square, for those with some keys, and
/// when each was last asked for.
type Searches = BTreeMap<(Square, Keys), (u64, Search)>;

/// The search under `key`, put there if it is new, to the nodes `ends`.
fn search<'a>(
    all: &'a mut Searches,
    asked: &mut u64,
    graph: &Graph,
    key: (Square, Keys),
    ends: impl FnOnce() -> Vec<(f64, u32)>,
) -> &'a mut Search {
    *asked += 1;
    if !all.contains_key(&key) {
        if all.len() >= (KEPT_NODES / graph.places.len().max(1)).clamp(KEPT, KEPT_MOST) {
            let oldest = all.iter().min_by_key(|(_, (asked, _))| *asked);
            oldest.map(|(k, _)| *k).and_then(|k| all.remove(&k));
        }
        all.insert(key, (0, Search::new(graph, &ends())));
    }
    let (last, search) = all.get_mut(&key).expect("put there");
    *last = *asked;
    search
}

#[derive(Debug)]
struct Ready {
    graph: Graph,
    ways: Searches,
    asked: u64,
    /// The tick it was made; whether something has changed since.
    made: u64,
    old: bool,
}

impl Ready {
    /// Whether whoever needs it in that tick makes it anew.
    fn over(&self, tick: u64) -> bool {
        self.old && tick >= self.made + settle(self.graph.places.len())
    }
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

const PHASES: [(Phase, &str); 5] = [
    (Phase::Wait, "wait"),
    (Phase::Board, "board"),
    (Phase::Ride, "ride"),
    (Phase::GetOff, "off"),
    (Phase::Portal, "portal"),
];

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
    /// What it goes to press, by its place among the mover's calls, and where
    /// it stands for that; and the tick it last pressed something.
    press: Option<(u32, P3)>,
    pressed: u64,
}

#[derive(Clone, Debug, PartialEq)]
enum Going {
    /// No way was found: as without navigation.
    AsEver,
    Straight,
    /// To the node `to` ([`NONE`]: from there straight to the goal), by the
    /// link `by` ([`NONE`]: none), on the way to the node `last`; from `to`
    /// on by `hops`, from the `at`th.
    Route {
        to: u32,
        by: u32,
        last: u32,
        leg: Option<Leg>,
        hops: Arc<[Hop]>,
        at: u32,
    },
}

/// One monster's way.
#[derive(Clone, Debug, PartialEq)]
struct Follow {
    /// Where it goes (feet; which way up it is there), and the order's own
    /// place that is for.
    goal: P3,
    goal_up: u8,
    asked: P3,
    /// Where that was at its last look.
    seen: P3,
    mesh: usize,
    going: Going,
    /// The tick of its next look, and of its last.
    look: u64,
    looked: u64,
    /// The tick it last went anywhere.
    walked: u64,
    /// The gates it looked at.
    version: u64,
    /// Where it last got on, and for how long it has not.
    anchor: P3,
    held: f64,
    /// Where it last got away from, and for how long it has walked near it.
    round: (P3, f64),
    counted: bool,
    stray: stray::Stretch,
    /// The long trips it is on ([`detours`]).
    tours: Vec<detours::Tour>,
    /// The nodes it was held on its way to ([`NONE`]: where it goes itself),
    /// though they were in sight, and where that was: from about there it goes
    /// by others until these ticks.
    left: [(u32, u64, P3); LEFT_ALONE],
}

impl Follow {
    /// It does not get to `node` from here: another one, for a while.
    fn leave(&mut self, node: u32, tick: u64, here: P3) {
        let oldest = (0..LEFT_ALONE).min_by_key(|&k| self.left[k].1);
        self.left[oldest.unwrap_or(0)] = (node, tick + CLOSED_TICKS, here);
    }

    fn leaves(&self, node: u32, tick: u64, here: P3) -> bool {
        self.left
            .iter()
            .any(|&(n, until, at)| n == node && until > tick && distance(at, here) < HELD_NEAR)
    }

    /// Of the nodes to start by, those it was not held on its way to. If it
    /// was to all of them, for a wall it stands too close to, or down in a
    /// hole: the nearest it has not tried. (The one it is on its way to now is
    /// as good as any: held on that way, it would not be on it.)
    fn untried(&self, graph: &Graph, starts: &mut Vec<(f64, u32)>, tick: u64, here: P3) {
        let on = match &self.going {
            Going::Route { to, .. } => *to,
            _ => NONE,
        };
        let new = |i: u32| i == on || !self.leaves(i, tick, here);
        if starts.iter().any(|s| new(s.1)) {
            starts.retain(|s| new(s.1));
        } else if !starts.is_empty() {
            let next = (0..graph.places.len() as u32)
                .filter(|&i| graph.node_on[i as usize] && new(i))
                .map(|i| (distance(graph.places[i as usize], here), i))
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            if let Some(next) = next {
                *starts = vec![next];
            }
        }
    }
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
    /// Per mesh and link: the nodes it joins.
    joined: Vec<Vec<Option<(u32, u32)>>>,
    /// Per mesh: the drops a rocket gets one up ([`crate::leap`]).
    pub(crate) ledges: Vec<Vec<(P3, P3)>>,
    /// The doors and movers links go by, and those links by mesh and place.
    gates: Vec<(LinkKind, String, Now, Vec<(u32, u32)>)>,
    /// Per mesh and link: its place among them ([`NONE`]: it has none).
    gate_of: Vec<Vec<u32>>,
    /// (`None`: not read yet, for its mover has not been in the world.)
    trips: Vec<Vec<Option<Trips>>>,
    /// What the movers of the map do, by UUID, as Play began.
    services: Arc<BTreeMap<String, Arc<Service>>>,
    portals: Vec<Portal>,
    /// The portal table `portals` was read at.
    sight: Option<u64>,
    /// Counts up as the gates change: for monsters that open doors, and for
    /// the others.
    versions: [u64; 2],
    /// What each volume that pulls monsters does (`None`: it is off), when it
    /// was last looked at; and per mesh the nodes that gravity holds nobody
    /// at for that.
    pulls: Option<Vec<Option<Pull>>>,
    aloft: Vec<HashSet<u32>>,
    ready: BTreeMap<(usize, Can), Ready>,
    follows: FastMap<Handle, Follow>,
    /// Those on a mover, in the order they got on.
    riders: Vec<Handle>,
    /// Links left alone until a tick.
    closed: Vec<(usize, u32, u64)>,
    pub(crate) tick: u64,
    looks: u32,
    /// What is left of [`WORK`].
    work: u32,
    /// There was not enough of it: only who has waited since this tick, or
    /// longer, looks now.
    turn: Option<u64>,
    /// Those of [`Nav::follows`] that are not in the world any more and that
    /// a save has only the number of.
    gone: usize,
    missing: Vec<String>,
    /// Where monsters got stuck.
    pub stuck: Vec<StuckSpot>,
    /// Lines for the console, until somebody takes them.
    pub told: Vec<String>,
    /// How many routes were worked out.
    pub worked_out: u64,
    /// How many nodes were looked at for them.
    pub nodes: u64,
}

/// The feet of one whose middle, `half` over them, is `at`.
fn feet_of(up: u8, half: f64, at: Vec3) -> P3 {
    turn::above(up, wide(at), -half)
}

fn wide(at: Vec3) -> P3 {
    [at.x as f64, at.y as f64, at.z as f64]
}

/// The map as it is now, with its gravity.
fn live_of<'a>(cx: &'a Cx) -> Live<'a> {
    let volumes = cx.host.gravity_volumes();
    Live {
        grid: cx.grid,
        world: cx.world,
        volumes: volumes.filter(|v| v.active && v.affects & AFFECTS_MONSTERS != 0),
    }
}

fn pos_of(at: P3) -> Vec3 {
    Vec3::from_array(at.map(|v| v as f32))
}

fn brush(world: &World, id: &str) -> Option<Handle> {
    match world.lookup_id(id)? {
        ObjectRef::Brush(h) => Some(h),
        ObjectRef::Thing(_) => None,
    }
}

impl Nav {
    /// `None`: there is nothing to go by.
    pub fn new(
        doc: Arc<Navigation>,
        services: Arc<BTreeMap<String, Arc<Service>>>,
    ) -> Option<Box<Nav>> {
        if doc.is_empty() {
            return None;
        }
        let mut gates = Vec::new();
        let mut known: HashMap<(bool, &str), u32> = HashMap::new();
        let mut gate = |m: usize, i: usize| {
            let l = &doc.meshes[m].links[i];
            // (Unknown until they are looked at: doors open, movers shut.)
            let start = match l.kind {
                LinkKind::Door => Now::Open,
                LinkKind::Mover => Now::Shut,
                _ => return NONE,
            };
            let at = known.len() as u32;
            let at = *known
                .entry((l.kind == LinkKind::Door, l.object.as_str()))
                .or_insert(at);
            if at as usize == gates.len() {
                gates.push((l.kind, l.object.clone(), start, Vec::new()));
            }
            gates[at as usize].3.push((m as u32, i as u32));
            at
        };
        let mut gate_of = Vec::new();
        for (m, mesh) in doc.meshes.iter().enumerate() {
            gate_of.push((0..mesh.links.len()).map(|i| gate(m, i)).collect());
        }
        let body = |m: &Mesh, used_by| Mesh {
            nodes: Vec::new(),
            links: Vec::new(),
            used_by,
            ..m.clone()
        };
        Some(Box::new(Nav {
            bodies: doc
                .meshes
                .iter()
                .map(|m| [body(m, Users::Walking), body(m, Users::Flying)])
                .collect(),
            joined: doc.meshes.iter().map(joined).collect(),
            ledges: crate::leap::ledges(&doc),
            gates,
            gate_of,
            trips: doc
                .meshes
                .iter()
                .map(|m| vec![None; m.links.len()])
                .collect(),
            // (With no volume nobody stands any other way up.)
            aloft: doc
                .meshes
                .iter()
                .map(|m| {
                    let nodes = m.nodes.iter().enumerate();
                    let turned = nodes.filter(|(_, n)| n.up != 0 && !m.flies());
                    turned.map(|(i, _)| i as u32).collect()
                })
                .collect(),
            doc,
            services,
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
            let toggles: usize = asks()
                .map(|a| a.1.len() - a.1.partition_point(|&i| last.is_some_and(|l| i < l.0)))
                .sum();
            *on = last.map_or(*on, |l| l.1) ^ (toggles % 2 == 1);
            found |= asks().next().is_some();
        };
        let doc = Arc::make_mut(&mut self.doc);
        for mesh in &mut doc.meshes {
            for n in &mut mesh.nodes {
                let named = Some(&n.name).filter(|m| !m.is_empty() && **m != n.id);
                set(
                    &mut n.on,
                    [
                        by_name.get(n.id.as_str()),
                        named.and_then(|m| by_name.get(m.as_str())),
                    ],
                );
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
                for (_, r) in self.ready.iter_mut().filter(|(k, _)| k.1.opens == opens) {
                    r.old = true;
                }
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
            all.extend(
                self.portals
                    .iter()
                    .filter(|p| !all.iter().any(|q| q.id == p.id))
                    .cloned()
                    .collect::<Vec<_>>(),
            );
            let same = |a: &Portal, b: &Portal| {
                a.id == b.id
                    && a.on == b.on
                    && a.to == b.to
                    && a.width == b.width
                    && a.height == b.height
            };
            if all.len() != self.portals.len()
                || !all.iter().zip(&self.portals).all(|(a, b)| same(a, b))
            {
                changed = [true; 2];
            }
            self.portals = all;
        }
        let mut lines = HashMap::new();
        for (kind, object, was, links) in &mut self.gates {
            let Some(h) = brush(cx.world, object) else {
                continue;
            };
            let now = if *kind == LinkKind::Door {
                match cx.host.door(cx.world, h) {
                    None => Now::Open,
                    Some(d) => Now::Door {
                        opens: d.code == DOOR_OPEN || !d.locked,
                        open: d.code == DOOR_OPEN,
                        key: d.key_name,
                    },
                }
            } else {
                let service = self.services.get(object.as_str());
                let mut line = false;
                for &(m, i) in links.iter() {
                    let (mesh, trips) = (
                        &doc.meshes[m as usize],
                        &mut self.trips[m as usize][i as usize],
                    );
                    trips.get_or_insert_with(|| {
                        let link = &mesh.links[i as usize];
                        Self::read_trips(cx, mesh, link, h, service, &mut lines)
                    });
                    line |= trips.is_some_and(|t| t.line != [None; 2]);
                }
                // (One that goes only where it is sent is never on its way by
                // itself.)
                if line && cx.host.mover(cx.world, h).is_some_and(|v| v.running) {
                    Now::Open
                } else {
                    Now::Shut
                }
            };
            if *was == now {
                continue;
            }
            match (&*was, &now) {
                (
                    Now::Door {
                        opens: a, key: j, ..
                    },
                    Now::Door {
                        opens: b, key: k, ..
                    },
                ) if a == b && j == k => changed[1] = true,
                _ => changed = [true; 2],
            }
            *was = now;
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
    fn read_trips(
        cx: &Cx,
        mesh: &Mesh,
        link: &fio_nav::Link,
        mover: Handle,
        service: Option<&Arc<Service>>,
        lines: &mut HashMap<Handle, Line>,
    ) -> Trips {
        let same = |f: &(Foot, Foot)| f.0.up == f.1.up;
        let (Some(view), Some(rec), Some((a, b))) = (
            cx.host.mover(cx.world, mover),
            cx.world.brushes.record(mover),
            mesh.feet(link).filter(same),
        ) else {
            return Trips::default();
        };
        // (All of it in the frame of those who stand there.)
        let up = a.up;
        let own = |p: P3| turn::local(up, p);
        let (a, b, half) = (own(a.at), own(b.at), own(view.half).map(f64::abs));
        let line = lines
            .entry(mover)
            .or_insert_with(|| Line::of(cx.world, rec, view.original));
        let near =
            |p: P3| move |stop: P3| beside(half, own(stop), p, reach(mesh.wide), mesh.step_up);
        let live = live_of(cx);
        let called = |a: P3, b: P3| {
            let s = service.filter(|s| !s.calls.is_empty())?;
            match up {
                0 => s.trip(&live, mesh, a, b),
                _ => s.turned(up).trip(&Turned { walls: &live, up }, mesh, a, b),
            }
        };
        Trips {
            line: [
                line.between(near(a), near(b)),
                line.between(near(b), near(a)),
            ],
            called: [called(a, b), called(b, a)],
        }
    }

    /// What a link's door or mover says; any other's is open.
    fn now(&self, mesh: usize, link: usize) -> &Now {
        self.gates
            .get(self.gate_of[mesh][link] as usize)
            .map_or(&Now::Open, |g| &g.2)
    }

    /// Whether anybody gets by a link, the key and the portal aside, and what
    /// that costs.
    fn gate(&self, mesh: usize, link: usize, Can { opens, calls }: Can) -> Gate {
        let now = self.now(mesh, link);
        let mover = self.doc.meshes[mesh].links[link].kind == LinkKind::Mover;
        match now {
            Now::Open | Now::Shut if mover => {
                let trips = self.trips[mesh][link].unwrap_or_default();
                let cost = |i: usize| {
                    let line = trips.line[i].filter(|_| *now == Now::Open);
                    let called = trips.called[i].filter(|_| calls);
                    line.map(|t| t.2)
                        .or(called.map(|t| t.cost))
                        .unwrap_or(f64::INFINITY)
                };
                let (there, back) = (cost(0), cost(1));
                match there.is_finite() || back.is_finite() {
                    true => Gate::Ride { there, back },
                    false => Gate::Shut,
                }
            }
            Now::Shut => Gate::Shut,
            Now::Door { opens: o, open, .. } => {
                if if opens { *o } else { *open } {
                    Gate::Open
                } else {
                    Gate::Shut
                }
            }
            Now::Open => Gate::Open,
        }
    }

    /// The key a link needs: the one its door asks for now, not the one it
    /// was marked with.
    fn needs(&self, mesh: usize, link: usize) -> &str {
        match self.now(mesh, link) {
            Now::Door { key, .. } => key,
            _ => &self.doc.meshes[mesh].links[link].needs,
        }
    }

    /// A mesh made ready as everything is now.
    fn graph(&self, mesh: usize, can: Can) -> Graph {
        self.graph_but(mesh, can, HashSet::new())
    }

    /// The same without the links in `closed`.
    fn graph_but(&self, mesh: usize, can: Can, mut closed: HashSet<u32>) -> Graph {
        closed.extend(self.closed.iter().filter(|c| c.0 == mesh).map(|c| c.1));
        let gate = |i: usize| {
            if closed.contains(&(i as u32)) {
                Gate::Shut
            } else {
                self.gate(mesh, i, can)
            }
        };
        Graph::of(
            &self.doc.meshes[mesh],
            &self.joined[mesh],
            &self.portals,
            &gate,
            &|i| self.needs(mesh, i),
            &|i| !self.aloft[mesh].contains(&(i as u32)),
        )
    }

    fn ready(&mut self, mesh: usize, can: Can) -> &mut Ready {
        let tick = self.tick;
        if self.ready.get(&(mesh, can)).is_none_or(|r| r.over(tick)) {
            let graph = self.graph(mesh, can);
            // (That was work too: about what a look at every node is.)
            self.work = self.work.saturating_sub(graph.places.len() as u32);
            self.ready.insert(
                (mesh, can),
                Ready {
                    graph,
                    ways: BTreeMap::new(),
                    asked: 0,
                    made: tick,
                    old: false,
                },
            );
        }
        self.ready.get_mut(&(mesh, can)).expect("made just now")
    }

    /// Whether the way by `hop` is open for `who` as things are now: what a
    /// route was worked out from may have changed.
    fn open_now(&self, mesh: usize, who: Who<'_>, from: u32, hop: Hop) -> bool {
        let i = hop.link as usize;
        let m = &self.doc.meshes[mesh];
        let link = &m.links[i];
        let node_on = |i: u32| m.nodes[i as usize].on && !self.aloft[mesh].contains(&i);
        let on = link.on && node_on(from) && node_on(hop.to);
        if !on || self.closed.iter().any(|c| (c.0, c.1) == (mesh, hop.link)) {
            return false;
        }
        let needs = self.needs(mesh, i);
        let there = self.joined[mesh][i].is_some_and(|j| j.0 == from);
        let goes = match self.gate(mesh, i, who.can) {
            Gate::Shut => false,
            Gate::Open => true,
            Gate::Ride { there: a, back: b } => if there { a } else { b }.is_finite(),
        };
        goes && (needs.is_empty() || who.stock.has_key(needs))
            && (link.kind != LinkKind::Portal
                || portal_link(&self.portals, link).is_some_and(|p| p.open && p.fits(m)))
    }

    fn count_stuck(&mut self, mesh: usize, at: P3) {
        let id = &self.doc.meshes[mesh].id;
        let full = self.stuck.len() >= MOST_STUCK;
        match self
            .stuck
            .iter_mut()
            .find(|s| s.mesh == *id && distance(s.pos, at) <= ONE_SPOT)
        {
            Some(s) => s.times += 1,
            // (In the end it has enough to show.)
            None if full => {}
            None => self.stuck.push(StuckSpot {
                mesh: id.clone(),
                pos: at,
                times: 1,
            }),
        }
    }

    /// Leave a link alone for a while.
    fn close(&mut self, mesh: usize, link: u32) {
        self.closed.push((mesh, link, self.tick + CLOSED_TICKS));
        self.changed([true, true]);
    }
}

/// The nodes that are got to straight from `foot` (or the other way round,
/// for `back`), nearest first; else the nearest one, if it is near. Those
/// one stands at another way up only when there is none of them.
fn nodes_near(
    live: &Live,
    cx: &Cx,
    graph: &Graph,
    (body, mesh): (&Mesh, &Mesh),
    who: Who<'_>,
    foot: Foot,
    back: bool,
) -> Vec<(f64, u32)> {
    let near = nodes_near_of(live, cx, graph, (body, mesh), who, foot, back, false);
    if near.is_empty() && live.volumes.is_some() && !body.flies() {
        return nodes_near_of(live, cx, graph, (body, mesh), who, foot, back, true);
    }
    near
}

#[allow(clippy::too_many_arguments)]
fn nodes_near_of(
    live: &Live,
    cx: &Cx,
    graph: &Graph,
    (body, mesh): (&Mesh, &Mesh),
    who: Who<'_>,
    foot: Foot,
    back: bool,
    other: bool,
) -> Vec<(f64, u32)> {
    let at = foot.at;
    let mut all: Vec<(f64, u32)> = (0..graph.places.len())
        .filter(|&i| graph.node_on[i] && (body.flies() || (mesh.nodes[i].up != foot.up) == other))
        .map(|i| (distance(graph.places[i], at), i as u32))
        .collect();
    let nearer = |a: &(f64, u32), b: &(f64, u32)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
    if all.len() > TRIED {
        all.select_nth_unstable_by(TRIED, nearer);
        all.truncate(TRIED);
    }
    all.sort_unstable_by(nearer);
    let clear = |i: u32| {
        let node = mesh.nodes[i as usize].foot();
        let (a, b) = if back { (node, foot) } else { (foot, node) };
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
    if seen.is_empty() && !other {
        seen.extend(all.first().filter(|n| n.0 <= NEAR));
    }
    seen
}

/// Whom doors let by.
#[derive(Clone, Copy)]
struct Who<'a> {
    monster: Handle,
    can: Can,
    flying: bool,
    /// Half as tall as it is.
    half: f64,
    /// Which way up it is.
    up: u8,
    stock: &'a Stock,
}

impl Who<'_> {
    fn passes(self, cx: &Cx, doors: &[String]) -> bool {
        doors.iter().all(|id| {
            let Some(view) = brush(cx.world, id).and_then(|h| cx.host.door(cx.world, h)) else {
                return true;
            };
            let key = || !view.needs_key || self.stock.has_key(&view.key_name);
            view.code == DOOR_OPEN || (self.can.opens && !view.locked && key())
        })
    }
}

/// `far` on the way from `here` to `there`, or there.
fn toward(here: Vec3, there: Vec3, far: f64) -> Vec3 {
    let by = there - here;
    here + by * (far as f32 / glen(by)).min(1.0)
}

/// A step's body among what there is now.
struct Room<'a> {
    live: Live<'a>,
    body: &'a Mesh,
    /// The mover it steps onto or rides.
    on: Option<Handle>,
    /// How far under its middle its feet are.
    half: f64,
    /// Which way up it is.
    up: u8,
}

impl Room<'_> {
    fn free(&self, ai: &MonsterAi, cx: &Cx, middle: Vec3, wide: f64) -> bool {
        if let Some(row) = ai.gravity.current {
            if let Some(clear) = ai.gravity_mouth(cx.grid, row, self::wide(middle)) {
                return clear;
            }
            // (One that flies stays upright: a ramp is a ramp for it, not a
            // box it could never rise out of.)
            if self.body.flies() {
                return self.free_of(cx, &self.live, self::wide(middle), wide);
            }
            // (In a volume every wall is its box.)
            let walls = Turned {
                walls: &self.live,
                up: self.up,
            };
            return self.free_of(cx, &walls, turn::local(self.up, self::wide(middle)), wide);
        }
        let (x, y, z) = (middle.x as f64, middle.y as f64, middle.z as f64);
        if !ai.portal_sight.is_empty() {
            if let Ok(clear) = mouth_clear(&ai.portal_sight, cx.grid, [x, y, z], wide * 0.5) {
                return clear;
            }
        }
        self.free_of(cx, &self.live, [x, y, z], wide)
    }

    fn free_of(&self, cx: &Cx, walls: &impl Walls, [x, y, z]: P3, wide: f64) -> bool {
        let (tall, step) = (
            self.body.tall,
            if self.body.flies() {
                0.0
            } else {
                self.body.step_up
            },
        );
        let feet = [x, y - self.half, z];
        // It squeezes through any door.
        let around = wide * 0.5 + 8.0;
        let mut wide = wide;
        let is_door = |b: &Block| b.is_door;
        let (lo, hi) = (
            [x - around, feet[1] + step, z - around],
            [x + around, feet[1] + tall, z + around],
        );
        if cx.grid.has_doors() {
            walls.each(lo, hi, &mut |b| {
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
        !walls.each(lo, hi, &mut |b| {
            if !b.meets(lo, hi) || (step > 0.0 && b.climbs(lo, hi)) {
                return false;
            }
            if is_door(b) {
                return cx
                    .host
                    .door(cx.world, self.live.handle(b))
                    .is_none_or(|d| d.code != DOOR_OPEN);
            }
            !(b.is_mover && self.on == Some(self.live.handle(b)))
        })
    }
}

impl MonsterAi {
    /// Give the monsters a navigation, or take it from them.
    /// (`services`: what the movers of the map do, as Play begins.)
    pub fn set_navigation(
        &mut self,
        doc: Option<Arc<Navigation>>,
        services: Arc<BTreeMap<String, Arc<Service>>>,
    ) {
        self.nav = doc.and_then(|doc| Nav::new(doc, services));
        self.roll.forget_meshes();
    }

    /// Those who walked somewhere in the last few ticks, in no order: by
    /// which mesh (its place in the document), and where their feet are.
    pub fn nav_walkers<'a>(
        &'a self,
        world: &'a World,
    ) -> impl Iterator<Item = (Handle, usize, P3)> + 'a {
        let all = self.nav.as_ref().into_iter().flat_map(|nav| {
            // (One far away thinks in one tick of six.)
            let late = |f: &Follow| f.walked + 6 >= nav.tick;
            nav.follows.iter().filter(move |(_, f)| late(f))
        });
        all.filter(|(h, _)| world.things.row(**h).is_some())
            .map(|(&h, f)| {
                let at = pos32(world, h);
                let row = self.gravity_row_of(h).filter(|&r| !self.table.flying[r]);
                let up = row.map_or(0, |r| self.table.g[r].axis);
                (h, f.mesh, feet_of(up, self.half_height(world, h), at))
            })
    }

    /// Whether a monster goes by a mesh.
    pub(crate) fn nav_has(&mut self, world: &World, monster: Handle) -> bool {
        self.nav.is_some() && self.nav_mesh(world, monster).is_some()
    }

    /// Where the middle of `monster` would be at each node it goes by within
    /// `most` of `at`; `half`: half its height. `None`: it goes by none.
    pub(crate) fn nodes_within(
        &mut self,
        world: &World,
        monster: Handle,
        at: P3,
        most: f64,
        half: f64,
    ) -> Option<Vec<P3>> {
        self.nav.as_ref()?;
        let mesh = self.nav_mesh(world, monster)?;
        let mesh = &self.nav.as_ref()?.doc.meshes[mesh];
        let up = if mesh.flies() { 0.0 } else { half };
        let nodes = mesh.nodes.iter().filter(|n| n.on && n.up == 0);
        let nodes = nodes.map(|n| [n.pos[0], n.pos[1] + up, n.pos[2]]);
        Some(nodes.filter(|p| distance(*p, at) <= most).collect())
    }

    /// The mesh `monster` goes by: looked for when its record was read.
    fn nav_mesh(&mut self, world: &World, monster: Handle) -> Option<usize> {
        if let Some(mesh) = self.roll.mesh_of(world, monster) {
            return mesh;
        }
        let mesh = self.nav_mesh_of(world, monster);
        self.roll.goes_by(world, monster, mesh);
        mesh
    }

    fn nav_mesh_of(&mut self, world: &World, monster: Handle) -> Option<usize> {
        let flying = self.fact(world, monster).flying;
        let nav = self.nav.as_mut()?;
        let p = props(world, monster);
        let row = get_str(p, MONSTER_KEY).trim();
        let id = match nav.doc.mesh_of(row, flying, body_of(p)) {
            Some(m) => &m.id,
            None => {
                if !row.is_empty() && row != NO_MESH && !nav.missing.iter().any(|m| m == row) {
                    nav.missing.push(row.to_string());
                    nav.told.push(format!(
                        "Navigation: {} is to go by a mesh that is not there; it goes without",
                        name_of(world, monster)
                    ));
                }
                return None;
            }
        };
        let at = nav.doc.meshes.iter().position(|m| m.id == *id)?;
        (!nav.doc.meshes[at].nodes.is_empty()).then_some(at)
    }

    /// What the volumes do, looked at again when one of them has changed:
    /// which nodes anybody stands at.
    fn nav_pulls(cx: &Cx, nav: &mut Nav) {
        let live = live_of(cx);
        let now: Option<Vec<Option<Pull>>> = live.volumes.map(|v| {
            let all = v.volumes.iter().enumerate();
            all.map(|(i, v)| {
                (v.enabled && v.affects & AFFECTS_MONSTERS != 0).then(|| pull_of(v, i))
            })
            .collect()
        });
        if nav.pulls == now {
            return;
        }
        nav.pulls = now;
        for (mesh, aloft) in nav.doc.meshes.iter().zip(&mut nav.aloft) {
            if mesh.flies() {
                continue;
            }
            let nodes = mesh.nodes.iter().enumerate();
            let held = |n: &Foot| live.pull(n.middle(mesh.tall)).holds(n.up);
            *aloft = nodes
                .filter(|(_, n)| !held(&n.foot()))
                .map(|(i, _)| i as u32)
                .collect();
        }
        nav.changed([true, true]);
    }

    /// Which way up a walker is that has its tick; a flyer has none.
    fn nav_up(&self, flying: bool) -> u8 {
        match self.gravity.current {
            Some(row) if !flying => self.table.g[row].axis,
            _ => 0,
        }
    }

    /// Before the monsters' tick: what the links go through, and those on
    /// movers are carried along.
    pub(crate) fn nav_tick(&mut self, cx: &mut Cx) {
        let Some(mut nav) = self.nav.take() else {
            return;
        };
        nav.tick += 1;
        nav.looks = LOOKS;
        // Not enough for all: those who have waited longest come first.
        nav.turn = (nav.work == 0).then(|| {
            let mut due: Vec<u64> = nav
                .follows
                .values()
                .filter(|f| f.look < nav.tick && f.walked + 1 == nav.tick)
                .map(|f| f.look)
                .collect();
            due.sort_unstable();
            due.get(LOOKS as usize - 1).copied().unwrap_or(nav.tick)
        });
        nav.work = WORK;
        // (The generation of a table that was never made is 0.)
        nav.look_at_gates(cx, self.portal_sight.generation);
        Self::nav_pulls(cx, &mut nav);
        if nav.tick % 600 == 0 {
            nav.gone = 0;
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
        let gone = cx.world.things.row(rider).is_none() || self.fact(cx.world, rider).dead;
        let mesh = nav.follows.get(&rider).map_or(0, |f| f.mesh);
        let Some(Going::Route { leg: Some(leg), .. }) = nav
            .follows
            .get_mut(&rider)
            .filter(|_| !gone)
            .map(|f| &mut f.going)
        else {
            return false;
        };
        if !matches!(leg.phase, Phase::Ride | Phase::GetOff) {
            return false;
        }
        let object = &nav.doc.meshes[mesh].links[leg.link as usize].object;
        let Some(v) = brush(cx.world, object).and_then(|h| cx.host.mover(cx.world, h)) else {
            return false;
        };
        let half = self.half_height(cx.world, rider);
        let row = self.gravity_row_of(rider);
        let up = row.map_or(0, |r| self.table.g[r].axis);
        let own = |p: P3| turn::local(up, p);
        let (at, deck) = (own(pos64(cx.world, rider)), own(v.half).map(f64::abs));
        let (now, was) = (own(v.pos), own(std::mem::replace(&mut leg.was, v.pos)));
        // On its deck as that was.
        let on = (at[0] - was[0]).abs() <= deck[0]
            && (at[2] - was[2]).abs() <= deck[2]
            && (at[1] - half - was[1] - deck[1]).abs() <= 40.0;
        if on && now != was {
            let to = [
                at[0] + now[0] - was[0],
                now[1] + deck[1] + half,
                at[2] + now[2] - was[2],
            ];
            set_pos(cx.world, rider, turn::world(up, to));
            if let Some(row) = row {
                self.table.g[row].vel = [0.0; 3];
            }
            if let Some(st) = self.states.get_mut(&rider) {
                st.vel_y = 0.0;
            }
        }
        true
    }

    /// Whether a walker of `mesh`, `half` as tall as it is, has room with its
    /// middle at `at`, `wide` across.
    pub(crate) fn has_room(&self, cx: &Cx, mesh: usize, half: f64, at: Vec3, wide: f64) -> bool {
        let Some(nav) = self.nav.as_ref() else {
            return false;
        };
        let room = Room {
            live: live_of(cx),
            body: &nav.bodies[mesh][0],
            on: None,
            half,
            up: 0,
        };
        room.free(self, cx, at, wide)
    }

    /// It has not got on for a while, on a way that it walks.
    pub(crate) fn nav_holds(&self, monster: Handle) -> bool {
        let f = self.nav.as_ref().and_then(|n| n.follows.get(&monster));
        f.is_some_and(|f| f.held > HELD_BEFORE_A_JUMP)
    }

    /// It went through a portal pair.
    pub(crate) fn nav_through(&mut self, monster: Handle) {
        let Some(nav) = self.nav.as_mut() else { return };
        let tick = nav.tick;
        let Some(f) = nav.follows.get_mut(&monster) else {
            return;
        };
        match &mut f.going {
            Going::Route { to, leg, .. }
                if leg.as_ref().is_some_and(|l| l.phase == Phase::Portal) =>
            {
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
    pub(crate) fn nav_walk(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        flying: bool,
        here: Vec3,
        goal: Vec3,
        speed: f64,
        delta: f64,
    ) -> Option<Went> {
        self.nav.as_ref()?;
        if self.gravity.current.is_some_and(|row| !self.g_may_walk(row)) {
            return None; // it drifts
        }
        let mesh = self.nav_mesh(cx.world, monster)?;
        if self.leaps(monster)
            || self.lifting.contains(&monster)
            || self.leap_up(cx, monster, mesh, here, goal) {
            return Some(Went::Waiting);
        }
        let mut nav = self.nav.take()?;
        let mut follow = nav.follows.remove(&monster).filter(|f| f.mesh == mesh);
        let went = self.nav_go(
            cx,
            &mut nav,
            &mut follow,
            monster,
            flying,
            mesh,
            here,
            goal,
            speed,
            delta,
        );
        if let Some(f) = follow {
            nav.follows.insert(monster, f);
        }
        self.nav = Some(nav);
        went
    }

    #[allow(clippy::too_many_arguments)]
    fn nav_go(
        &mut self,
        cx: &mut Cx,
        nav: &mut Nav,
        follow: &mut Option<Follow>,
        monster: Handle,
        flying: bool,
        mesh: usize,
        here: Vec3,
        goal: Vec3,
        speed: f64,
        delta: f64,
    ) -> Option<Went> {
        let (is, stock) = (self.fact(cx.world, monster), self.stock(cx.world, monster));
        let up = self.nav_up(flying);
        let feet = feet_of(up, is.sprite_height / 2.0, here);
        let half = turn::rise(up, wide(here), feet);
        let asked = [goal.x as f64, goal.y as f64, goal.z as f64];
        let who = Who {
            monster,
            can: Can {
                opens: is.human,
                calls: is.calls && !is.flying,
            },
            flying: is.flying,
            half: is.sprite_height / 2.0,
            up,
            stock: &stock,
        };
        let version = nav.versions[usize::from(!who.can.opens)];
        let tick = nav.tick;
        let f = follow.get_or_insert_with(|| Follow {
            goal: asked,
            goal_up: 0,
            asked: [f64::NAN; 3],
            seen: asked,
            mesh,
            going: Going::AsEver,
            look: tick,
            looked: 0,
            walked: tick,
            version,
            anchor: feet,
            round: (feet, 0.0),
            held: 0.0,
            counted: false,
            stray: Default::default(),
            tours: Vec::new(),
            left: Default::default(),
        });
        f.tours_end(tick, f.walked, feet);
        f.walked = tick;
        // (A volume that turned may have another floor under that place.)
        if f.asked != asked || (f.version != version && nav.pulls.is_some() && f.look <= tick) {
            // Its feet there: on the floor under it, for one that walks.
            let live = live_of(cx);
            let pull = match flying {
                true => Pull::default(),
                false => live.pull(asked),
            };
            let [x, y, z] = turn::local(pull.up, asked);
            let under = if flying {
                None
            } else if pull.volume.is_none() {
                body::floor(&live, asked, 1.0)
            } else {
                let walls = Turned {
                    walls: &live,
                    up: pull.up,
                };
                body::floor(&walls, [x, y, z], 1.0)
            };
            let under = under.filter(|floor| y - floor <= body::DEEPEST_DROP);
            f.asked = asked;
            f.goal_up = pull.up;
            f.goal = turn::world(pull.up, [x, under.unwrap_or(y - half), z]);
            if flying {
                // What it goes for may lie lower than its middle comes: over it.
                let body = &nav.bodies[f.mesh][1];
                let over = (0..=RAISED).map(|k| [x, y - half + 16.0 * f64::from(k), z]);
                let stands = |at: &P3| body::stands(&live, *at, body.wide, body.tall, 0.0);
                f.goal = over.into_iter().find(stands).unwrap_or(f.goal);
            }
            if distance(f.goal, f.seen) > GOAL_MOVED {
                f.left
                    .iter_mut()
                    .filter(|l| l.0 == NONE)
                    .for_each(|l| l.1 = 0);
                f.look = f.look.min(f.looked + LOOK_SOON);
            }
        }
        let goal = match flying {
            true => pos_of(turn::above(up, f.goal, half)),
            false => goal,
        };
        // Not by the lift any more that it was about to take, or on.
        if distance(feet, f.anchor) > PUT_ELSEWHERE {
            let rides = |l: &Leg| l.phase == Phase::Ride;
            if matches!(&f.going, Going::Route { leg: Some(l), .. } if !rides(l)) {
                f.going = Going::AsEver;
                f.look = tick;
            }
        }
        // ---- which way ----
        let busy = matches!(&f.going, Going::Route { leg: Some(l), .. } if l.phase != Phase::Wait);
        let stale = f.version != version;
        // (On a large mesh a change is seen at the next look it has anyway.)
        let due = f.look <= tick || (stale && settle(nav.doc.meshes[f.mesh].nodes.len()) == 0);
        if !busy && due && nav.looks > 0 && nav.work > 0 && nav.turn.is_none_or(|t| f.look <= t) {
            nav.looks -= 1;
            if self.nav_look(cx, nav, f, who, feet, stale, is.detours) {
                f.version = version;
                f.looked = tick;
                f.seen = f.goal;
                // (Longer when there are more than can look in that time.)
                f.look = tick
                    + LOOK_EVERY.max((nav.follows.len() + nav.gone) as u64 / u64::from(LOOKS) + 1);
            }
        }
        let aside = match is.strays {
            0 => None,
            strays => self.nav_stray(cx, nav, f, who, feet, strays),
        };
        let went = match f.going {
            _ if aside.is_some() => {
                let to = pos_of(turn::above(up, aside.unwrap_or_default(), half));
                Some(self.nav_step(
                    cx, nav, f.mesh, monster, flying, here, to, None, speed, delta,
                ))
            }
            // (What its feet are in, it does not know without the mesh.)
            Going::AsEver if flying => {
                let body = nav.bodies[f.mesh][1].clone();
                let room = Room {
                    live: live_of(cx),
                    body: &body,
                    on: None,
                    half: who.half,
                    up,
                };
                self.way_out(cx, &room, here).map(|out| {
                    set_pos_v(cx.world, monster, toward(here, out, speed * delta));
                    Went::Straight
                })
            }
            Going::AsEver => None,
            Going::Straight => Some(self.nav_step(
                cx, nav, f.mesh, monster, flying, here, goal, None, speed, delta,
            )),
            Going::Route { .. } => {
                self.nav_route(cx, nav, f, who, flying, here, goal, speed, delta)
            }
        };
        // ---- does it get on? ----
        let now = feet_of(
            up,
            self.half_height(cx.world, monster),
            pos32(cx.world, monster),
        );
        if went == Some(Went::Waiting) || distance(now, f.anchor) > STUCK_REACH {
            if went != Some(Went::Waiting) {
                f.counted = false;
            }
            f.anchor = now;
            f.held = 0.0;
        } else {
            f.held += delta;
        }
        let patience = match f.going {
            Going::Straight if distance(now, f.goal) > ROUND_REACH => STRAIGHT_SECONDS,
            Going::Route { leg: None, .. } => NODE_SECONDS,
            _ => STUCK_SECONDS,
        };
        let near = distance(now, f.round.0) <= ROUND_REACH && distance(now, f.goal) > ROUND_REACH;
        if near && matches!(went, Some(Went::Straight | Went::Round)) {
            f.round.1 += delta;
        } else {
            f.round = (now, 0.0);
        }
        let circles = f.round.1 >= ROUND_SECONDS.max(6.0 * ROUND_REACH / speed.max(1.0));
        if circles || f.held >= patience.max(2.0 * STUCK_REACH / speed.max(1.0)) {
            f.held = 0.0;
            f.round = (now, 0.0);
            if circles {
                f.leave(NONE, tick, now);
            }
            f.look = tick;
            if !std::mem::replace(&mut f.counted, true) {
                nav.count_stuck(f.mesh, now);
            }
            f.tours_short();
            // (The same look from the same place would find the same again.)
            if f.going == Going::Straight {
                f.leave(NONE, tick, now);
            }
            if let Going::Route {
                to, by, leg: None, ..
            } = f.going
            {
                f.leave(to, tick, now);
                // A door on its way that would not open.
                if by != NONE && nav.doc.meshes[f.mesh].links[by as usize].kind == LinkKind::Door {
                    nav.close(f.mesh, by);
                }
                f.going = Going::AsEver;
            }
        }
        went
    }

    /// Straight there, or by which nodes. False: it is not worked out yet,
    /// and goes on as it did.
    #[allow(clippy::too_many_arguments)]
    fn nav_look(
        &mut self,
        cx: &Cx,
        nav: &mut Nav,
        f: &mut Follow,
        who: Who<'_>,
        feet: P3,
        stale: bool,
        detours: u8,
    ) -> bool {
        let flying = usize::from(who.flying);
        let live = live_of(cx);
        let (body, goal) = (nav.bodies[f.mesh][flying].clone(), f.goal);
        let foot = Foot {
            at: feet,
            up: who.up,
        };
        let end = Foot {
            at: goal,
            up: f.goal_up,
        };
        let straight = body::way(&live, &body, foot, end, false);
        if straight.clear
            && !f.leaves(NONE, nav.tick, feet)
            && who.passes(cx, &straight.doors)
            && !self.crossed(who.monster, feet, goal)
        {
            f.going = Going::Straight;
            return true;
        }
        // (One that flies goes on straight as long as it gets on: a corner comes
        // in and out of the way as it nears it.)
        let on = match f.going {
            Going::Straight => !f.leaves(NONE, nav.tick, feet),
            // (From its last node.)
            Going::Route { to, leg: None, .. } => to == NONE,
            _ => false,
        };
        if who.flying && on && f.held < GETS_ON && distance(goal, f.seen) <= GOAL_MOVED {
            return true;
        }
        if let Going::Route { leg: Some(leg), .. } = &f.going {
            let from = nav.doc.meshes[f.mesh].nodes[leg.from as usize].pos;
            if !stale && (leg.phase != Phase::Wait || distance(from, feet) <= NEAR) {
                return true; // it goes on waiting
            }
        }
        if let Some((to, hops)) = self.own_way(cx, nav, f, who, foot, end) {
            f.tours_go(NONE);
            f.going = Going::Route {
                to,
                by: NONE,
                last: hops.last().map_or(to, |h| h.to),
                leg: None,
                hops: hops.into(),
                at: 0,
            };
            return true;
        }
        let on = match f.going {
            Going::Route { to, by, .. } if to != NONE && by != NONE => Some((to, by)),
            _ => None,
        };
        let by = self.nav_tour(cx, nav, f, who, foot, end, detours);
        nav.ready(f.mesh, who.can);
        let (mut work, tick) = (nav.work, nav.tick);
        let doc = nav.doc.clone();
        let mesh = &doc.meshes[f.mesh];
        let ready = nav.ready(f.mesh, who.can);
        let (graph, all, asked) = (&ready.graph, &mut ready.ways, &mut ready.asked);
        let keys = graph.held(|k| who.stock.has_key(k));
        let square = goal.map(|v| (v / 32.0).floor() as i64);
        let key = ((square[0], square[1], square[2]), keys);
        let mut more = 0;
        let mut starts = nodes_near(&live, cx, graph, (&body, mesh), who, foot, false);
        // On a link that is still open it goes on, though something pokes into
        // the way: the nearest node may be the one it came from, for ever.
        if let Some((to, by)) = on {
            if graph.leads(by, to, keys) && starts.iter().all(|s| s.1 != to) {
                starts.push((distance(graph.places[to as usize], feet), to));
            }
        }
        f.untried(graph, &mut starts, tick, feet);
        // By the node it goes by first, if there is a way by it.
        let mut before = None;
        if by != NONE {
            let key = (detours::square(by), keys);
            let to = [(0.0, by)];
            // (A save of another mesh may have another under it.)
            if all.get(&key).is_some_and(|s| s.1.so_far().0 != to) {
                all.remove(&key);
            }
            let ways = search(all, asked, graph, key, || to.to_vec());
            let first = ways.first(graph, keys, &starts, &mut work).flatten();
            before = first.map(|n| (n, ways.hops(graph, n)));
        }
        let ways = search(all, asked, graph, key, || {
            let ends = nodes_near(&live, cx, graph, (&body, mesh), who, end, true);
            more = u64::from(!ends.is_empty());
            ends
        });
        let mut first = None;
        let mut hops = None;
        let mut goes_by = NONE;
        if let Some((to, mut there)) = before {
            first = ways.first(graph, keys, &[(0.0, by)], &mut work);
            if first.flatten().is_some() {
                there.extend(ways.hops(graph, by));
                hops = Some((to, there));
                goes_by = by;
            }
        }
        if hops.is_none() && (by == NONE || work > 0) {
            first = ways.first(graph, keys, &starts, &mut work);
            hops = first.flatten().map(|n| (n, ways.hops(graph, n)));
        }
        nav.worked_out += more;
        nav.nodes += u64::from(nav.work - work);
        nav.work = work;
        if first.is_none() {
            return false;
        }
        f.tours_go(goes_by);
        f.going = match hops {
            Some((to, hops)) => {
                let by = on.filter(|o| o.0 == to).map_or(NONE, |o| o.1);
                Going::Route {
                    to,
                    by,
                    last: hops.last().map_or(to, |h| h.to),
                    leg: None,
                    hops: hops.into(),
                    at: 0,
                }
            }
            None => Going::AsEver,
        };
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn nav_route(
        &mut self,
        cx: &mut Cx,
        nav: &mut Nav,
        f: &mut Follow,
        who: Who<'_>,
        flying: bool,
        here: Vec3,
        goal: Vec3,
        speed: f64,
        delta: f64,
    ) -> Option<Went> {
        let (mesh, monster) = (f.mesh, who.monster);
        let body = nav.bodies[mesh][usize::from(flying)].clone();
        let up = who.up;
        let feet = feet_of(up, who.half, here);
        let half = turn::rise(up, wide(here), feet);
        let place = |nav: &Nav, node: u32| nav.doc.meshes[mesh].nodes[node as usize].foot();
        let middle = |p: P3| pos_of(turn::above(up, p, half));
        for _ in 0..4 {
            let Going::Route {
                to,
                last,
                leg,
                hops,
                at: hop,
                ..
            } = &mut f.going
            else {
                return None;
            };
            if let Some(l) = leg {
                let doc = nav.doc.clone();
                let link = &doc.meshes[mesh].links[l.link as usize];
                let there = link.a == doc.meshes[mesh].nodes[l.from as usize].id;
                if l.phase == Phase::Portal {
                    // Into the opening, on its own height.
                    let entrance =
                        portal_link(&nav.portals, link)
                            .map(|p| if there { p.from.0 } else { p.to.0 });
                    let pair = entrance.and_then(|id| match cx.world.lookup_id(&id) {
                        Some(ObjectRef::Thing(h)) => self
                            .portal_sight
                            .pairs
                            .iter()
                            .find(|p| p.entrance == h)
                            .copied(),
                        _ => None,
                    });
                    let Some(pair) = pair else {
                        // It closed.
                        f.look = nav.tick;
                        f.going = Going::AsEver;
                        return Some(Went::Waiting);
                    };
                    let n = pair.a_basis[2];
                    let into = [0, 1, 2].map(|k| pair.a_pos[k] - n[k] * 48.0);
                    let [x, _, z] = turn::local(up, into);
                    let into = turn::world(up, [x, turn::local(up, feet)[1], z]);
                    let went = self.nav_step(
                        cx,
                        nav,
                        mesh,
                        monster,
                        flying,
                        here,
                        middle(into),
                        None,
                        speed,
                        delta,
                    );
                    return Some(if went == Went::Straight {
                        Went::Round
                    } else {
                        went
                    });
                }
                return self.nav_ride(
                    cx,
                    nav,
                    f,
                    who,
                    flying,
                    here,
                    speed,
                    delta,
                    there,
                    &link.object,
                );
            }
            if *to == NONE {
                let went = self.nav_step(
                    cx, nav, mesh, monster, flying, here, goal, None, speed, delta,
                );
                return Some(if went == Went::Straight {
                    Went::Round
                } else {
                    went
                });
            }
            let foot = place(nav, *to);
            let at = foot.at;
            let level = if flying {
                ARRIVE
            } else {
                body.step_up.max(8.0) + 24.0
            };
            let far = flat(up, at, feet);
            let on_level = turn::rise(up, at, feet).abs() <= level && (flying || foot.up == up);
            // In the open air round a node it need not go by the middle.
            let air = nav.doc.meshes[mesh].nodes[*to as usize].air;
            let cuts = flying
                && nav.tick % CUTS == 0
                && distance(at, feet) <= air * 0.5
                && hops.get(*hop as usize).is_some_and(|h| {
                    let plain = nav.doc.meshes[mesh].links[h.link as usize].kind;
                    let next = place(nav, h.to);
                    let way = || body::way(&live_of(cx), &body, feet, next, false);
                    plain == LinkKind::Walk && way().clear
                });
            if !cuts && (far > ARRIVE || (!on_level && (flying || far > 2.0))) {
                let went = self.nav_step(
                    cx,
                    nav,
                    mesh,
                    monster,
                    flying,
                    here,
                    middle(at),
                    None,
                    speed,
                    delta,
                );
                return Some(if went == Went::Straight {
                    Went::Round
                } else {
                    went
                });
            }
            if !on_level && !cuts {
                // Falling to it; or not to be got to from here.
                let falls = match self.gravity.current {
                    Some(row) => self.table.g[row].vel != [0.0; 3],
                    None => self.states.get(&monster).is_some_and(|s| s.vel_y != 0.0),
                };
                return Some(if falls { Went::Waiting } else { Went::Held });
            }
            // ---- there: on to the next ----
            let (node, end) = (*to, *last);
            if node == end {
                *to = NONE;
                if let Going::Route { by, .. } = &mut f.going {
                    *by = NONE;
                }
                continue;
            }
            let (hops, hop) = (hops.clone(), *hop);
            let next = hops
                .get(hop as usize)
                .copied()
                .filter(|h| nav.open_now(mesh, who, node, *h));
            let Some(next) = next else {
                // The way is shut now.
                f.look = nav.tick;
                f.going = Going::AsEver;
                return Some(Went::Waiting);
            };
            let phase = match nav.doc.meshes[mesh].links[next.link as usize].kind {
                LinkKind::Mover => Some(Phase::Wait),
                LinkKind::Portal => Some(Phase::Portal),
                _ => None,
            };
            let leg = phase.map(|phase| Leg {
                link: next.link,
                from: node,
                to: next.to,
                phase,
                waited: 0.0,
                was: [0.0; 3],
                press: None,
                pressed: 0,
            });
            f.going = Going::Route {
                to: if leg.is_some() { node } else { next.to },
                by: next.link,
                last: end,
                leg,
                hops,
                at: hop + 1,
            };
        }
        Some(Went::Waiting)
    }

    /// Where one that flies gets out of what its feet are in: it was put
    /// there, or a fight took it there, where only its upper half meets the
    /// walls. Straight up, else to the side. `None`: it is in nothing, too.
    fn way_out(&self, cx: &Cx, room: &Room, here: Vec3) -> Option<Vec3> {
        if !room.body.flies() || room.free(self, cx, here, 8.0) {
            return None;
        }
        let far = (1..=(room.half / 8.0) as i32 + 2).map(|n| f64::from(n) * 8.0);
        let ways = [
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
        ];
        ways.into_iter().find_map(|way| {
            let to = |far: f64| here + pos_of(turn::world(room.up, way.map(|k| k * far)));
            let to = far.clone().map(to).find(|to| room.free(self, cx, *to, 8.0));
            to.filter(|to| cx.grid.has_clear_line(here, *to))
        })
    }

    /// A tick of waiting for a mover, riding it or getting off.
    #[allow(clippy::too_many_arguments)]
    fn nav_ride(
        &mut self,
        cx: &mut Cx,
        nav: &mut Nav,
        f: &mut Follow,
        who: Who<'_>,
        flying: bool,
        here: Vec3,
        speed: f64,
        delta: f64,
        there: bool,
        object: &str,
    ) -> Option<Went> {
        let (mesh, monster) = (f.mesh, who.monster);
        // (All of it in the frame of who rides.)
        let up = who.up;
        let own = |p: P3| turn::local(up, p);
        let feet = own(feet_of(up, who.half, here));
        let half = own(wide(here))[1] - feet[1];
        let Going::Route { leg: Some(leg), .. } = &mut f.going else {
            return None;
        };
        let handle = brush(cx.world, object);
        let view = handle.and_then(|h| cx.host.mover(cx.world, h)).map(|v| MoverView {
            pos: own(v.pos),
            half: own(v.half).map(f64::abs),
            ..v
        });
        let trips = nav.trips[mesh][leg.link as usize].unwrap_or_default();
        let way = usize::from(!there);
        let service = nav.services.get(object).cloned();
        let service = match up {
            0 => service,
            _ => service.map(|s| Arc::new(s.turned(up))),
        };
        // By asking for it, unless it goes by itself.
        let asks = trips.called[way]
            .filter(|_| who.can.calls && *nav.now(mesh, leg.link as usize) != Now::Open);
        let asks = asks.zip(service.as_deref());
        let trip = asks
            .map(|(t, s)| (s.stops[t.from], s.stops[t.to], t.cost))
            .or(trips.line[way].map(|t| (own(t.0), own(t.1), t.2)));
        let nodes = &nav.doc.meshes[mesh].nodes;
        let (from, end) = (&nodes[leg.from as usize], &nodes[leg.to as usize]);
        // (Turned over on its way to it, it looks for another.)
        let trip = trip.filter(|_| from.up == up);
        let (from, end) = (own(from.pos), own(end.pos));
        let (Some(handle), Some(view), Some((from_stop, to_stop, cost))) = (handle, view, trip)
        else {
            f.look = nav.tick;
            f.going = Going::AsEver;
            return Some(Went::Waiting);
        };
        let body = &nav.bodies[mesh][0];
        let step_up = body.step_up.max(8.0);
        let deck = view.pos[1] + view.half[1];
        let over = (feet[0] - view.pos[0]).abs() <= view.half[0]
            && (feet[2] - view.pos[2]).abs() <= view.half[2];
        let aboard = over && (feet[1] - deck).abs() <= step_up + 4.0;
        let at_stop =
            |stop: P3| flat(0, stop, view.pos) <= AT_STOP && (stop[1] - view.pos[1]).abs() <= step_up;
        let middle = |p: P3| pos_of(turn::world(up, [p[0], p[1] + half, p[2]]));
        // (One that is sent stands still where it stops: on its way past a
        // floor nobody gets off.)
        let rests = asks.is_none() || !view.running;
        let at_stop = |stop: P3| rests && at_stop(stop);
        if leg.phase == Phase::Wait && (aboard || at_stop(from_stop)) {
            leg.phase = Phase::Board;
            leg.press = None;
        }
        if leg.phase == Phase::Board {
            if aboard {
                leg.phase = Phase::Ride;
                leg.was = turn::world(up, view.pos);
                if !nav.riders.contains(&monster) {
                    nav.riders.push(monster);
                }
            } else if !at_stop(from_stop) {
                leg.phase = Phase::Wait; // too late: the next time
            }
        }
        let beside = |k: usize| (feet[k] - view.pos[k]).abs() > view.half[k] + body.wide;
        if leg.phase == Phase::Ride && (beside(0) || beside(2)) {
            // It is not on it any more.
            f.look = nav.tick;
            f.going = Going::AsEver;
            return Some(Went::Waiting);
        }
        if leg.phase == Phase::Ride && at_stop(to_stop) {
            leg.phase = Phase::GetOff;
        }
        if leg.phase == Phase::GetOff && !at_stop(to_stop) && aboard {
            leg.phase = Phase::Ride;
        }
        let (phase, link) = (leg.phase, leg.link);
        if let Some((trip, service)) = asks {
            if view.running && phase == Phase::Ride {
                leg.waited = 0.0;
            }
            leg.waited += delta;
            let most = CALL_SECONDS + 2.0 * cost / MONSTER_MOVE_SPEED;
            if leg.waited > most {
                // It never came, or does not go: another way.
                nav.close(mesh, link);
                nav.count_stuck(mesh, feet);
                f.look = nav.tick;
                f.going = Going::AsEver;
                return Some(Went::Waiting);
            }
            // (Once on its way to the button it goes there.)
            let shut = phase == Phase::Board && (f.held >= HELD_AT_DOOR || leg.press.is_some());
            let asks = match phase {
                Phase::Wait => !Self::nav_ridden(cx, nav, (monster, up), object, &view),
                Phase::Board => shut,
                Phase::Ride => true,
                _ => false,
            };
            let Going::Route { leg: Some(leg), .. } = &mut f.going else {
                return None;
            };
            let quiet = leg.pressed == 0 || nav.tick >= leg.pressed + PRESS_AGAIN;
            if !asks || view.running || !quiet {
                leg.press = None;
            } else if leg.press.is_none() {
                leg.press = Self::nav_press_of(cx, service, trip, body, &view, (feet, up), phase);
            }
            if let Some((call, place)) = leg.press {
                let press = &service.calls[call as usize].press;
                if flat(0, place, feet) <= 6.0 {
                    let by = [0, 1, 2].map(|k| view.pos[k] - service.stops[0][k]);
                    let by = if press.rides { by } else { [0.0; 3] };
                    leg.press = None;
                    leg.pressed = nav.tick;
                    f.held = 0.0;
                    let to = [0, 1, 2].map(|k| press.at[k] + by[k] - feet[k]);
                    let to = turn::world(up, [to[0], 0.0, to[2]]);
                    self.faces(cx.world, monster, to[0], to[2]);
                    cx.host.press(cx.world, monster, press);
                    return Some(Went::Waiting);
                }
                let on = matches!(phase, Phase::Board | Phase::Ride).then_some(handle);
                let went = self.nav_step(
                    cx,
                    nav,
                    mesh,
                    monster,
                    flying,
                    here,
                    middle([place[0], feet[1], place[2]]),
                    on,
                    speed,
                    delta,
                );
                return Some(match went {
                    Went::Straight => Went::Round,
                    // (Nor can it be got to: by the time that is up it goes
                    // another way.)
                    _ => Went::Waiting,
                });
            }
        }
        let Going::Route {
            to, leg: Some(leg), ..
        } = &mut f.going
        else {
            return None;
        };
        let (was_waiting, pressed) = (leg.waited, leg.pressed);
        let (aim, near) = match phase {
            Phase::Wait => {
                // Just clear of where it comes to rest.
                let clear = [
                    view.half[0] + body.wide * 0.5 + 4.0,
                    view.half[2] + body.wide * 0.5 + 4.0,
                ];
                let d = [from[0] - from_stop[0], from[2] - from_stop[2]];
                let inside = [0, 1].map(|k| {
                    if d[k] == 0.0 {
                        f64::INFINITY
                    } else {
                        clear[k] / d[k].abs()
                    }
                });
                let t = inside[0].min(inside[1]);
                let p = if t.is_finite() && t < 1.0 {
                    [from_stop[0] + d[0] * t, from[1], from_stop[2] + d[1] * t]
                } else {
                    from
                };
                (p, 4.0)
            }
            Phase::Board => (view.pos, 0.0),
            Phase::Ride => (view.pos, 8.0),
            _ => (end, 0.0),
        };
        let aim = [aim[0], feet[1], aim[2]];
        if phase == Phase::GetOff
            && flat(0, end, feet) <= ARRIVE
            && (end[1] - feet[1]).abs() <= step_up + 24.0
        {
            // Off it.
            *to = leg.to;
            if let Going::Route { leg, .. } = &mut f.going {
                *leg = None;
            }
            f.look = nav.tick;
            return Some(Went::Round);
        }
        if flat(0, aim, feet) > near {
            let ride =
                matches!(phase, Phase::Board | Phase::Ride | Phase::GetOff).then_some(handle);
            let went = self.nav_step(
                cx,
                nav,
                mesh,
                monster,
                flying,
                here,
                middle(aim),
                ride,
                speed,
                delta,
            );
            if phase != Phase::Wait && phase != Phase::Ride {
                return Some(match went {
                    Went::Straight => Went::Round,
                    // (Its doors are on their way.)
                    Went::Held if asks.is_some() && nav.tick < pressed + PRESS_AGAIN => {
                        Went::Waiting
                    }
                    went => went,
                });
            }
        } else if phase == Phase::Wait {
            let to = [view.pos[0] - feet[0], 0.0, view.pos[2] - feet[2]];
            let to = turn::world(up, to);
            self.faces(cx.world, monster, to[0], to[2]);
        }
        if let Going::Route { leg: Some(leg), .. } = &mut f.going {
            if phase == Phase::Wait && asks.is_none() {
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

    /// Whether somebody else is on the mover, or getting on or off: then
    /// nobody calls it away.
    fn nav_ridden(
        cx: &Cx,
        nav: &Nav,
        (monster, up): (Handle, u8),
        object: &str,
        view: &MoverView,
    ) -> bool {
        let on = |p: P3| {
            (p[0] - view.pos[0]).abs() <= view.half[0]
                && (p[2] - view.pos[2]).abs() <= view.half[2]
                && (-8.0..256.0).contains(&(p[1] - view.pos[1] - view.half[1]))
        };
        let all = std::slice::from_ref(&cx.player);
        let all = if cx.players.is_empty() { all } else { &cx.players };
        let rides = |h: &Handle| {
            let Some(f) = nav.follows.get(h) else {
                return false;
            };
            let Going::Route { leg: Some(leg), .. } = &f.going else {
                return false;
            };
            *h != monster && nav.doc.meshes[f.mesh].links[leg.link as usize].object == object
        };
        all.iter().any(|p| !p.dead && on(turn::local(up, p.pos64()))) || nav.riders.iter().any(rides)
    }

    /// What `who` has to press now, and where it stands for that: to have the
    /// mover come, or, on it, to be taken to where it goes.
    fn nav_press_of(
        cx: &Cx,
        service: &Service,
        trip: Trip,
        body: &Mesh,
        view: &MoverView,
        (feet, up): (P3, u8),
        phase: Phase,
    ) -> Option<(u32, P3)> {
        let at = service.stop_at(view.pos, AT_STOP);
        let mut calls = service.calls.iter().zip(0..);
        if phase == Phase::Ride {
            return calls.find_map(|(c, i)| {
                let leads = c.to == To::Stop(trip.to) || at.is_some_and(|at| service.leads(c, at) == Some(trip.to));
                let to = c.press.stand_aboard(body, service.half, service.stops[0], view.pos, feet);
                Some((i, to.filter(|_| leads)?))
            });
        }
        let live = live_of(cx);
        calls.find_map(|(c, i)| {
            let brings = c.to == To::Stop(trip.from) || at.is_some_and(|at| service.leads(c, at) == Some(trip.from));
            let stand = || match up {
                0 => c.press.stand(&live, body, feet),
                _ => c.press.stand(&Turned { walls: &live, up }, body, feet),
            };
            Some((i, (brings && !c.press.rides).then(stand)??))
        })
    }

    /// A step toward `aim` (for its middle) with the mesh's body: round what
    /// it brushes against, and through doors.
    #[allow(clippy::too_many_arguments)]
    fn nav_step(
        &mut self,
        cx: &mut Cx,
        nav: &Nav,
        mesh: usize,
        monster: Handle,
        flying: bool,
        here: Vec3,
        aim: Vec3,
        on: Option<Handle>,
        speed: f64,
        delta: f64,
    ) -> Went {
        // (All of a step is worked out in its own frame.)
        let up = self.nav_up(flying);
        let own = |v: Vec3| pos_of(turn::local(up, wide(v)));
        let of_world = |v: Vec3| pos_of(turn::world(up, wide(v)));
        let mut direction = own(aim - here);
        if !flying {
            direction.y = 0.0;
        }
        let length = glen(direction);
        if length as f64 <= 0.001 {
            return Went::Straight;
        }
        direction = of_world(direction / length);
        self.faces(cx.world, monster, direction.x as f64, direction.z as f64);
        // (On a ceiling a door is as good as on the floor.)
        let door_work = self.door_work(cx, monster)
            || (self.gravity.current.is_some()
                && up <= 1
                && cx.grid.has_doors()
                && self.fact(cx.world, monster).human);
        if door_work {
            let stock = self.stock(cx.world, monster);
            let Some(st) = self.states.get_mut(&monster) else {
                return Went::Held;
            };
            if self.doors.before_step(
                cx,
                monster,
                &stock,
                st,
                here,
                direction,
                length as f64,
                delta,
            ) {
                return Went::Waiting; // for it to open
            }
        }
        let far = (speed * delta).min(length as f64) as f32;
        let body = &nav.bodies[mesh][usize::from(flying)];
        let room = Room {
            live: live_of(cx),
            body,
            on,
            half: self.half_height(cx.world, monster),
            up,
        };
        // One that stands in something gets out as a thinner one.
        // (Just off an edge, all of it but its middle is in the ledge.)
        let wide = [body.wide, body.wide * 0.5]
            .into_iter()
            .find(|w| room.free(self, cx, here, *w))
            .unwrap_or(8.0);
        if wide == 8.0 {
            if let Some(out) = self.way_out(cx, &room, here) {
                set_pos_v(cx.world, monster, toward(here, out, speed * delta));
                return Went::Straight;
            }
        }
        let hill = |to: Vec3| up == 0 && self.hill_stops(cx, monster, here, to);
        // (What it has walked into itself.)
        let bars = self.bars(monster, here, room.half);
        let goes = |to: Vec3| room.free(self, cx, to, wide) && !hill(to) && !bars.stop(to);
        let step = direction * far;
        let mut moved = Some(here + step).filter(|p| goes(*p));
        if moved.is_none() && flying && up == 0 {
            // Under a ledge or before a wall: along it, or up or down to where
            // the way on is free.
            let (flat, rise) = (Vec3::new(step.x, 0.0, step.z), aim.y - here.y);
            let level = glen(flat);
            let along = (level > far * 0.25).then_some(here + flat);
            let by = |high: f32| Vec3::new(0.0, high.min(rise.abs()) * rise.signum(), 0.0);
            let on = flat * (8.0 / level.max(0.01)).max(1.0);
            let clear = level < far * 0.1
                || (1..=16)
                    .map(|k| 8.0 * k as f32)
                    .take_while(|high| *high < rise.abs() + 8.0)
                    .any(|high| goes(here + by(high) + on));
            let past = (rise.abs() > 1.0 && clear).then(|| here + by(far));
            moved = [along, past].into_iter().flatten().find(|p| goes(*p));
            if moved.is_none() && rise.abs() > level / far * 16.0 + 1.0 && level < far * 0.7 {
                // The nearest place beside it from where the way up or down is free.
                let off = by(16.0);
                let ways = [(1., 0.), (-1., 0.), (0., 1.), (0., -1.), (0.7, 0.7), (0.7, -0.7), (-0.7, 0.7), (-0.7, -0.7)];
                let to = |k: i32, (x, z): (f32, f32), far: f32| here + Vec3::new(x, 0.0, z) * (k as f32 * far);
                let free = |k: i32, w| goes(to(k, w, 8.0)) && goes(to(k, w, 8.0) + off);
                moved = (1..=8)
                    .find_map(|k| ways.into_iter().find(|w| free(k, *w)))
                    .map(|w| to(1, w, far))
                    .filter(|p| goes(*p));
            }
        }
        if moved.is_none() {
            // Aside, to where the way on is free.
            let d = own(direction);
            let side = of_world(if flying && d.x.abs() + d.z.abs() < 1e-3 {
                Vec3::new(1.0, 0.0, 0.0)
            } else {
                Vec3::new(-d.z, 0.0, d.x)
            });
            let ahead = direction * far.max(8.0);
            let most = (body.wide * 0.5 / 8.0).ceil() as i32 + 1;
            // Past what stands there, by the nearer side that is free so far.
            let past = |k: i32| {
                let sign = k.signum() as f32;
                let on = |i: i32| here + side * (i as f32 * 8.0 * sign);
                let free = |p: Vec3| room.free(self, cx, p, wide) && !hill(p);
                (1..=k.abs())
                    .take_while(|i| free(on(*i)))
                    .find(|i| free(on(*i) + ahead) && !bars.hold(on(*i) + ahead))
            };
            let sides = [1, -1].map(|s| if bars.none() { None } else { past(s * bars.steps()) });
            let which = match sides {
                [Some(a), Some(b)] => Some(if b < a { -1.0 } else { 1.0 }),
                [Some(_), None] => Some(1.0),
                [None, Some(_)] => Some(-1.0),
                _ => None,
            };
            // (Close to a wall that is not quite along its way, straight aside
            // is a hair into it: then along the wall.)
            let aside = |sign: f32| {
                let (from, by) = (own(here), own(side * (far * sign)));
                let mut along = [
                    Vec3::new(from.x + by.x, from.y, from.z),
                    Vec3::new(from.x, from.y, from.z + by.z),
                ];
                if by.z.abs() > by.x.abs() {
                    along.reverse();
                }
                let straight = here + side * (far * sign);
                std::iter::once(straight)
                    .chain(std::iter::once(of_world(along[0])))
                    .find(|to| goes(*to))
            };
            moved = which.and_then(aside);
            let few = if bars.none() { most } else { 0 };
            moved = moved.or_else(|| (1..=few).flat_map(|k| [k, -k]).find_map(|k| {
                let d = side * (k as f32 * 8.0);
                let free = goes(here + d) && goes(here + d + ahead);
                free.then(|| aside(k.signum() as f32)).flatten()
            }));
        }
        // Up steep stairs, its shoulders over the steps after the next.
        if moved.is_none() && !flying && up == 0 && bars.none() {
            let to = here + step;
            let low = here.y as f64 - room.half;
            let climbs = [0.0, body.wide * 0.25, body.wide * 0.5].into_iter().any(|on| {
                let at = to + direction * on as f32;
                let feet = [at.x as f64, low, at.z as f64];
                body::floor(&room.live, feet, body.step_up + 0.5).is_some_and(|f| f > low + 1.0)
            });
            let slim = [body.wide * 0.5, body.wide * 0.25];
            let fits = |w: f64| w < wide && room.free(self, cx, to, w);
            if climbs && slim.into_iter().any(fits) && !hill(to) {
                moved = Some(to);
            }
        }
        // (Along the front of what bars it it gets nowhere.)
        let slid_past = moved.is_some();
        let moved = moved.or_else(|| {
            let (from, by) = (own(here), own(step));
            let slides = [
                Vec3::new(from.x + by.x, from.y, from.z),
                Vec3::new(from.x, from.y, from.z + by.z),
            ]
            .map(of_world);
            slides
                .into_iter()
                .find(|p| glen(*p - here) > far * 0.05 && goes(*p))
        });
        let blocked = !bars.none() && bars.stop(here + step);
        let moved = moved.filter(|_| !blocked || slid_past);
        let Some(moved) = moved else {
            if blocked {
                self.stands_before(monster, &bars, here + step, delta);
            }
            return Went::Held;
        };
        let moved = match self.gravity.current {
            Some(row) if flying => self.gravity_floor_clamp(cx.grid, row, moved),
            _ if up != 0 => moved,
            _ => self.landed(cx, monster, flying, here, moved),
        };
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
                for (a, b) in was
                    .nodes
                    .iter()
                    .zip(&now.nodes)
                    .filter(|(a, b)| a.on != b.on)
                {
                    switched.insert(a.id.as_str(), Value::Bool(b.on));
                }
                for (a, b) in was
                    .links
                    .iter()
                    .zip(&now.links)
                    .filter(|(a, b)| a.on != b.on)
                {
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
            let Some(Follow {
                going:
                    Going::Route {
                        last,
                        leg: Some(leg),
                        ..
                    },
                mesh,
                ..
            }) = nav.follows.get(&h)
            else {
                continue;
            };
            let m = &nav.doc.meshes[*mesh];
            let mut o = Map::new();
            o.insert("mesh", Value::from(m.id.as_str()));
            o.insert("link", Value::from(m.links[leg.link as usize].id.as_str()));
            for (key, node) in [("from", leg.from), ("to", leg.to), ("last", *last)] {
                o.insert(key, Value::from(m.nodes[node as usize].id.as_str()));
            }
            o.insert(
                "phase",
                Value::from(PHASES.iter().find(|p| p.0 == leg.phase).map_or("", |p| p.1)),
            );
            o.insert("waited", Value::Float(leg.waited));
            o.insert("was", Value::vec3(leg.was));
            if let Some((call, at)) = leg.press {
                o.insert("press", Value::Int(call.into()));
                o.insert("press_at", Value::vec3(at));
            }
            if leg.pressed > 0 {
                o.insert("pressed", Value::Int(leg.pressed as i64));
            }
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
        let object = |key: &str| {
            saved
                .get(key)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default()
        };
        let Some(nav) = self.nav.as_mut() else { return };
        nav.follows.clear();
        nav.riders.clear();
        nav.closed.clear();
        let switched = object("switched");
        let switched: Vec<(String, Switch)> = switched
            .iter()
            .map(|(id, on)| {
                (
                    id.to_string(),
                    if on.truthy() { Switch::On } else { Switch::Off },
                )
            })
            .collect();
        nav.switch(&switched);
        nav.changed([true, true]);
        let (tick, versions) = (nav.tick, nav.versions);
        let on_the_way = object("on_the_way");
        // Where each node and link is, by UUID.
        let mut places: HashMap<&str, (usize, u32)> = HashMap::new();
        let doc = nav.doc.clone();
        for (at, m) in doc
            .meshes
            .iter()
            .enumerate()
            .filter(|_| !on_the_way.is_empty())
        {
            places.extend(
                m.nodes
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (n.id.as_str(), (at, i as u32))),
            );
            places.extend(
                m.links
                    .iter()
                    .enumerate()
                    .map(|(i, l)| (l.id.as_str(), (at, m.nodes.len() as u32 + i as u32))),
            );
        }
        for (id, o) in on_the_way.iter() {
            let Some(ObjectRef::Thing(h)) = world.lookup_id(id) else {
                continue;
            };
            let text = |key: &str| o.get(key).and_then(Value::as_str).unwrap_or("");
            let Some(mesh) = nav.doc.meshes.iter().position(|m| m.id == text("mesh")) else {
                continue;
            };
            let m = &nav.doc.meshes[mesh];
            let nodes = m.nodes.len() as u32;
            let place = |key: &str| places.get(text(key)).filter(|p| p.0 == mesh).map(|p| p.1);
            let node = |key: &str| place(key).filter(|&i| i < nodes);
            let link = place("link").and_then(|i| i.checked_sub(nodes));
            let phase = PHASES.iter().find(|p| p.1 == text("phase")).map(|p| p.0);
            let (Some(link), Some(from), Some(to), Some(last), Some(phase)) =
                (link, node("from"), node("to"), node("last"), phase)
            else {
                continue;
            };
            let waited = o
                .get("waited")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .unwrap_or(0.0);
            let place = |key: &str| {
                o.get(key)
                    .and_then(Value::as_vec3)
                    .filter(|v| v.iter().all(|c| c.is_finite()))
            };
            let was = place("was").unwrap_or([0.0; 3]);
            let whole = |key: &str| o.get(key).and_then(Value::as_i64).filter(|v| *v >= 0);
            let calls = nav
                .services
                .get(&m.links[link as usize].object)
                .map_or(0, |s| s.calls.len() as i64);
            let press = whole("press").filter(|c| *c < calls).map(|c| c as u32);
            let press = press.zip(place("press_at"));
            let pressed = whole("pressed").unwrap_or(0) as u64;
            let at = pos64(world, h);
            let opens = monster_opens_doors(props(world, h));
            nav.follows.insert(
                h,
                Follow {
                    goal: at,
                    goal_up: 0,
                    asked: [f64::NAN; 3],
                    seen: at,
                    mesh,
                    going: Going::Route {
                        to: from,
                        by: link,
                        last,
                        leg: Some(Leg {
                            link,
                            from,
                            to,
                            phase,
                            waited,
                            was,
                            press,
                            pressed,
                        }),
                        hops: Arc::new([]),
                        at: 0,
                    },
                    look: tick + LOOK_EVERY,
                    looked: tick,
                    walked: tick,
                    version: versions[usize::from(!opens)],
                    anchor: at,
                    round: (at, 0.0),
                    held: 0.0,
                    counted: false,
                    stray: Default::default(),
                    tours: Vec::new(),
                    left: Default::default(),
                },
            );
            if matches!(phase, Phase::Ride | Phase::GetOff) {
                nav.riders.push(h);
            }
        }
    }

    /// The way of everyone who has one, as it stands, and all that was
    /// worked out and seen for them, for the play to go on after a load as it
    /// would have. ([`Self::save_navigation`] has the legs that take more
    /// than walking.) Empty: there is none.
    pub fn save_ways(&self, world: &World) -> Map {
        let Some(nav) = self
            .nav
            .as_ref()
            .filter(|n| !n.follows.is_empty() || !n.ready.is_empty())
        else {
            return Map::new();
        };
        saved::save(nav, world)
    }

    /// Put back what [`Self::save_ways`] gave, after
    /// [`Self::restore_navigation`].
    pub fn restore_ways(&mut self, world: &World, ways: &Map) {
        if let Some(nav) = self.nav.as_mut() {
            saved::restore(nav, world, ways);
        }
    }
}
