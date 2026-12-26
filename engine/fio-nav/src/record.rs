//! Recording: whoever walks leaves nodes and links behind.
//!
//! A node is left at a turn, at a change of slope and after a while; walking
//! by a node there is joins to it, which closes loops. What was fallen down,
//! ridden or stepped through becomes a drop, a mover's or a portal's link. A
//! way somebody walked is known to work, so nothing is worked out.

use crate::doc::{Link, LinkKind, Mesh, Navigation};
use crate::scene::Scene;
use crate::turn::{self, Foot};
use crate::{distance, length, mix, sub, P3};
use fio_format::ids::UuidSource;
use std::sync::Arc;

/// A node at least this often.
const FAR: f64 = 256.0;
/// Walking this near a node joins to it.
const JOIN: f64 = 48.0;
/// The walk may leave the straight line by this before a node marks the turn.
const TURN: f64 = 20.0;
/// How far apart the places remembered since the last node are.
const CRUMB: f64 = 8.0;
/// The most nodes one Undo stretch takes back.
const STRETCH: usize = 5;

/// Where the walker is this tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    /// Their feet, and which way up they are ([`turn::UPS`]).
    pub feet: P3,
    pub up: u8,
    pub on_ground: bool,
    /// The portal they went into this tick, by UUID (`feet` is where they
    /// came out).
    pub portal: String,
    /// The mover they stand on, by UUID.
    pub mover: String,
}

/// Something to tell the one who records.
#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    pub text: String,
    /// The nodes and link it is about.
    pub nodes: Vec<String>,
    pub link: String,
    /// Counts up, so that the same words twice are two.
    pub serial: u64,
}

#[derive(Clone, Debug)]
struct Left {
    /// The node and the link this added (either may be empty).
    node: String,
    link: String,
    /// It ends a stretch: Undo stops after it.
    ends: bool,
}

/// How the walker left the last place they stood.
#[derive(Clone, Debug, Default, PartialEq)]
enum Going {
    #[default]
    Walking,
    /// In the air since `was`.
    Falling,
    Riding(String),
    /// Through a portal, not on the ground yet.
    Portal(String),
}

/// Whether a node is on the floor `p` stands on, within a step.
fn level(n: &crate::Node, p: Foot, step: f64) -> bool {
    n.up == p.up && turn::rise(p.up, n.pos, p.at).abs() <= step
}

/// One recording. It holds the navigation it records into; whoever shows it
/// takes a copy of the `Arc`.
#[derive(Clone, Debug)]
pub struct Recorder {
    /// The map's navigation with what was recorded so far. Of a patrol: one
    /// mesh of its own, whose nodes in their order are the stops.
    pub nav: Arc<Navigation>,
    /// The mesh recorded into, by UUID.
    pub mesh: String,
    /// The walk becomes a patrol's stops: nothing is joined.
    pub patrol: bool,
    pub paused: bool,
    /// The last thing to tell.
    pub told: Option<Told>,
    last: Option<String>,
    /// A stretch was taken back: nothing is left until the walker comes by a
    /// node there is.
    lost: bool,
    /// The last place on the ground.
    was: Option<Foot>,
    crumbs: Vec<P3>,
    going: Going,
    left: Vec<Left>,
    serial: u64,
}

impl Recorder {
    /// Record into a mesh of `nav`. `None`: it has no such mesh.
    pub fn new(nav: Arc<Navigation>, mesh: &str) -> Option<Recorder> {
        nav.mesh(mesh)?;
        Some(Recorder {
            nav,
            mesh: mesh.into(),
            patrol: false,
            paused: false,
            told: None,
            last: None,
            lost: false,
            was: None,
            crumbs: Vec::new(),
            going: Going::Walking,
            left: Vec::new(),
            serial: 0,
        })
    }

    /// Record a patrol's stops for a body like `like`'s.
    pub fn of_patrol(like: &Mesh) -> Recorder {
        let mesh = Mesh { nodes: Vec::new(), links: Vec::new(), ..like.clone() };
        let id = mesh.id.clone();
        let nav = Arc::new(Navigation { meshes: vec![mesh], ignored: Vec::new() });
        let mut r = Recorder::new(nav, &id).expect("its own mesh");
        r.patrol = true;
        r
    }

    /// The mesh as recorded so far.
    pub fn recorded(&self) -> &Mesh {
        self.nav.mesh(&self.mesh).expect("the mesh it records into")
    }

    /// The places of the nodes, in the order they were left: a patrol's
    /// stops.
    pub fn trail(&self) -> Vec<P3> {
        self.recorded().nodes.iter().map(|n| n.pos).collect()
    }

    pub fn nodes(&self) -> usize {
        self.recorded().nodes.len()
    }

    /// Stop leaving nodes, or go on: from where the walker is then.
    pub fn pause(&mut self, paused: bool) {
        if paused && !self.paused {
            self.stop_here();
        }
        self.paused = paused;
    }

    /// The walk is broken off: what comes next hangs on nothing of it.
    pub fn stop_here(&mut self) {
        self.last = None;
        self.was = None;
        self.crumbs.clear();
        self.going = Going::Walking;
        if let Some(l) = self.left.last_mut() {
            l.ends = true;
        }
    }

    fn mesh_mut(&mut self) -> &mut Mesh {
        Arc::make_mut(&mut self.nav).mesh_mut(&self.mesh).expect("the mesh it records into")
    }

    fn tell(&mut self, text: &str, nodes: Vec<String>, link: String) {
        self.serial += 1;
        self.told = Some(Told { text: text.into(), nodes, link, serial: self.serial });
    }

    /// The node to stand for `p`: one there is near it, else a new one.
    fn node_at(&mut self, p: Foot, ids: &mut dyn UuidSource) -> (String, bool) {
        let step = self.recorded().step_up.max(8.0) + 8.0;
        let near = self.recorded().nearest(p.at).filter(|(n, d)| !self.patrol && *d <= JOIN && level(n, p, step));
        match near.map(|(n, _)| n.id.clone()) {
            Some(id) => (id, false),
            None => (self.mesh_mut().add_node(p, ids), true),
        }
    }

    /// Go on to the node for `p`, linked from the last one.
    fn go_to(&mut self, p: Foot, kind: LinkKind, object: &str, scene: Option<&Scene>, ids: &mut dyn UuidSource) {
        let before = self.last.clone();
        let (node, new) = self.node_at(p, ids);
        self.go_on(before, node, new, kind, object, scene, ids);
    }

    #[allow(clippy::too_many_arguments)]
    fn go_on(&mut self, before: Option<String>, node: String, new: bool, kind: LinkKind, object: &str, scene: Option<&Scene>, ids: &mut dyn UuidSource) {
        let mut made = String::new();
        if let Some(from) = before.as_ref().filter(|b| **b != node) {
            let joined = !new && self.recorded().link_between(from, &node).is_none() && self.connected(from, &node);
            if self.recorded().link_between(from, &node).is_none() {
                let mesh = self.mesh_mut();
                let id = mesh.add_link(from, &node, ids).unwrap_or_default();
                if let Some(l) = mesh.link_mut(&id) {
                    l.kind = kind;
                    l.object = object.into();
                    l.one_way = kind == LinkKind::Drop;
                }
                // A door on the way is a door's link.
                if let (Some(scene), LinkKind::Walk) = (scene, kind) {
                    let read = mesh.link(&id).map(|l| scene.read_link(mesh, l)).filter(|l| l.kind == LinkKind::Door);
                    if let (Some(read), Some(l)) = (read, mesh.link_mut(&id)) {
                        *l = Link { one_way: false, a: l.a.clone(), b: l.b.clone(), ..read };
                    }
                }
                made = id;
            } else {
                self.came_back(from, &node);
            }
            if !new && !made.is_empty() {
                let text = if joined { "Joined to an earlier node: the loop is closed" } else { "Joined to an earlier node" };
                self.tell(text, vec![from.clone(), node.clone()], made.clone());
            }
        }
        if new || !made.is_empty() {
            self.left.push(Left { node: if new { node.clone() } else { String::new() }, link: made, ends: !new });
        }
        self.last = Some(node);
        self.crumbs.clear();
    }

    /// The way between floors of other gravity is one way only, until
    /// somebody has come back by it.
    fn came_back(&mut self, from: &str, to: &str) {
        let turned = |m: &Mesh, l: &Link| m.feet(l).is_some_and(|(a, b)| a.up != b.up);
        let mesh = self.recorded();
        let back = mesh.link_between(from, to).filter(|l| l.one_way && l.kind == LinkKind::Drop && l.b == from && turned(mesh, l));
        if let Some(id) = back.map(|l| l.id.clone()) {
            if let Some(l) = self.mesh_mut().link_mut(&id) {
                (l.kind, l.one_way) = (LinkKind::Walk, false);
            }
        }
    }

    /// Whether links lead from `a` to `b`, either way round.
    fn connected(&self, a: &str, b: &str) -> bool {
        let mesh = self.recorded();
        let (mut seen, mut todo) = (std::collections::HashSet::from([a]), vec![a]);
        while let Some(at) = todo.pop() {
            if at == b {
                return true;
            }
            for l in mesh.links.iter().filter(|l| l.a == at || l.b == at) {
                let other = if l.a == at { l.b.as_str() } else { l.a.as_str() };
                if seen.insert(other) {
                    todo.push(other);
                }
            }
        }
        false
    }

    /// The walker's tick. True: something was added.
    pub fn step(&mut self, step: &Step, scene: Option<&Scene>, ids: &mut dyn UuidSource) -> bool {
        if self.paused || !step.feet.iter().all(|v| v.is_finite()) {
            return false;
        }
        let had = self.left.len();
        let at = Foot { at: step.feet, up: step.up };
        if self.lost {
            self.was = step.on_ground.then_some(at);
            let near = self.recorded().nearest(at.at).filter(|(n, d)| step.on_ground && *d <= JOIN && n.up == at.up).map(|(n, _)| n.id.clone());
            self.lost = near.is_none();
            self.last = near;
            return false;
        }
        if !step.portal.is_empty() {
            // A node where they went in; the one where they come out waits
            // for the ground.
            if let Some(was) = self.was {
                self.go_to(was, LinkKind::Walk, "", scene, ids);
            }
            self.going = Going::Portal(step.portal.clone());
        }
        if !step.mover.is_empty() && step.on_ground {
            if self.going == Going::Walking {
                if let Some(was) = self.was {
                    self.go_to(was, LinkKind::Walk, "", scene, ids);
                }
                self.going = Going::Riding(step.mover.clone());
            }
            return self.left.len() != had;
        }
        if !step.on_ground {
            if self.going == Going::Walking {
                self.going = Going::Falling;
            }
            return self.left.len() != had;
        }
        // (On a floor of other gravity they came by falling, however short.)
        if self.going == Going::Walking && self.was.is_some_and(|w| w.up != at.up) {
            self.going = Going::Falling;
        }
        match std::mem::take(&mut self.going) {
            Going::Portal(id) => {
                self.go_to(at, LinkKind::Portal, &id, scene, ids);
                self.was = Some(at);
            }
            Going::Riding(id) => {
                self.go_to(at, LinkKind::Mover, &id, scene, ids);
                self.was = Some(at);
            }
            Going::Falling => self.landed(at, scene, ids),
            Going::Walking => {}
        }
        self.walked(at, scene, ids);
        self.was = Some(at);
        self.left.len() != had
    }

    /// Back on the ground at `at`, from `was`.
    fn landed(&mut self, at: Foot, scene: Option<&Scene>, ids: &mut dyn UuidSource) {
        let Some(was) = self.was else { return };
        if was.up != at.up {
            return self.turned_over(was, at, scene, ids);
        }
        let rise = self.recorded().step_up + 1.0;
        let height = turn::rise(at.up, was.at, at.at);
        let over = scene.is_some_and(|s| {
            let way = s.way(self.recorded(), was, at);
            !way.clear || way.drop > 0.0
        });
        if height.abs() <= rise && !over {
            return; // a hop on the way
        }
        self.go_to(was, LinkKind::Walk, "", scene, ids);
        if height > rise {
            self.go_to(at, LinkKind::Drop, "", scene, ids);
        } else {
            // A jump up, or over a gap: no monster can. (Up a ledge, they
            // can come down it.)
            let from = self.last.take();
            let (node, new) = self.node_at(at, ids);
            if height < -rise {
                if let Some(from) = from {
                    self.go_on(Some(node.clone()), from, new, LinkKind::Drop, "", scene, ids);
                }
            } else if new {
                self.left.push(Left { node: node.clone(), link: String::new(), ends: true });
                self.tell("A jump: monsters cannot, so it is not linked", vec![node.clone()], String::new());
            }
            if new && self.left.last().is_some_and(|l| l.node.is_empty()) {
                if let Some(l) = self.left.last_mut() {
                    l.node.clone_from(&node);
                }
            }
            self.last = Some(node);
            self.crumbs.clear();
        }
        self.was = Some(at);
    }

    /// Under other gravity than at `was`. They walked into it, and fell; or
    /// it turned about them, which is no way for anybody.
    fn turned_over(&mut self, was: Foot, at: Foot, scene: Option<&Scene>, ids: &mut dyn UuidSource) {
        let tall = self.recorded().tall;
        let volume = |at: P3, up: u8| scene.and_then(|s| s.volume_at(Foot { at, up }.middle(tall)));
        let there = volume(at.at, at.up);
        // (The last few steps may have been in it already.)
        let lately = |p: &P3| volume(*p, was.up) != there;
        let walked = there.is_none() || lately(&was.at) || self.crumbs.iter().rev().take(6).any(lately);
        self.go_to(was, LinkKind::Walk, "", scene, ids);
        if !walked {
            self.stop_here();
        }
        self.go_to(at, LinkKind::Drop, "", scene, ids);
        self.was = Some(at);
    }

    /// A tick on the ground.
    fn walked(&mut self, at: Foot, scene: Option<&Scene>, ids: &mut dyn UuidSource) {
        let Some(last) = self.last.clone() else {
            return self.go_to(at, LinkKind::Walk, "", scene, ids);
        };
        let Some(from) = self.recorded().node(&last).map(|n| n.pos) else {
            self.last = None;
            return;
        };
        // By an earlier node: join to it.
        let step = self.recorded().step_up.max(8.0) + 8.0;
        let near = |n: &&crate::Node| n.id != last && distance(n.pos, at.at) <= JOIN && level(n, at, step);
        let join = if self.patrol { None } else { self.recorded().nodes.iter().filter(near).min_by(|a, b| distance(a.pos, at.at).total_cmp(&distance(b.pos, at.at))) };
        if let Some((id, pos)) = join.map(|n| (n.id.clone(), n.pos)) {
            // Not while still by the last one, unless it is nearer.
            if distance(pos, at.at) < distance(from, at.at) {
                self.turned(from, at, scene, ids);
                let before = self.last.clone();
                self.go_on(before, id, false, LinkKind::Walk, "", scene, ids);
                return;
            }
        }
        if self.crumbs.last().is_none_or(|c| distance(*c, at.at) >= CRUMB) {
            self.crumbs.push(at.at);
            if self.turned(from, at, scene, ids) {
                return;
            }
            if distance(from, at.at) >= FAR {
                self.go_to(at, LinkKind::Walk, "", scene, ids);
            }
        }
    }

    /// Leave a node where the walk since the last one turned most, if it
    /// left the straight line to `at` by enough.
    fn turned(&mut self, from: P3, to: Foot, scene: Option<&Scene>, ids: &mut dyn UuidSource) -> bool {
        let at = to.at;
        let mut worst: Option<(f64, usize)> = None;
        for (i, c) in self.crumbs.iter().enumerate() {
            let line = sub(at, from);
            let len = length(line);
            let to = sub(*c, from);
            let t = if len > 1e-6 { ((to[0] * line[0] + to[1] * line[1] + to[2] * line[2]) / (len * len)).clamp(0.0, 1.0) } else { 0.0 };
            let off = distance(mix(from, at, t), *c);
            if off > TURN && worst.is_none_or(|w| off > w.0) {
                worst = Some((off, i));
            }
        }
        let Some((_, i)) = worst else { return false };
        let (corner, rest) = (self.crumbs[i], self.crumbs[i + 1..].to_vec());
        self.go_to(Foot { at: corner, up: to.up }, LinkKind::Walk, "", scene, ids);
        self.crumbs = rest;
        true
    }

    /// The walk ends: a node where the walker stands, if they went on from
    /// the last one.
    pub fn leave_last(&mut self, ids: &mut dyn UuidSource) {
        let from = self.last.as_deref().and_then(|id| self.recorded().node(id)).map(|n| n.pos);
        if let (Some(at), Some(from)) = (self.was, from) {
            if !self.paused && self.going == Going::Walking && distance(from, at.at) > JOIN {
                self.go_to(at, LinkKind::Walk, "", None, ids);
            }
        }
    }

    /// Leave a node here and now.
    pub fn drop_node(&mut self, ids: &mut dyn UuidSource) -> bool {
        let Some(at) = self.was.filter(|_| !self.paused) else { return false };
        let had = self.left.len();
        let step = self.recorded().step_up.max(8.0) + 8.0;
        if self.recorded().nearest(at.at).is_some_and(|(n, d)| d < 8.0 && level(n, at, step)) {
            return false;
        }
        let node = self.mesh_mut().add_node(at, ids);
        self.lost = false;
        let before = self.last.clone();
        self.go_on(before, node, true, LinkKind::Walk, "", None, ids);
        self.left.len() != had
    }

    /// Take back the last stretch: to where the walk last joined, began or
    /// was paused, no more than a few nodes. The walk goes on when it comes
    /// by a node again.
    pub fn undo_stretch(&mut self) -> bool {
        let mut taken = 0;
        while let Some(l) = self.left.last() {
            if taken > 0 && (l.ends || taken >= STRETCH) {
                break;
            }
            let l = self.left.pop().expect("there is one");
            let mesh = self.mesh_mut();
            mesh.remove_link(&l.link);
            mesh.remove_node(&l.node);
            taken += 1;
        }
        if taken > 0 {
            self.last = None;
            self.lost = self.nodes() > 0;
            self.crumbs.clear();
            self.was = None;
            self.going = Going::Walking;
            self.tell("The last stretch is taken back", Vec::new(), String::new());
        }
        taken > 0
    }
}
