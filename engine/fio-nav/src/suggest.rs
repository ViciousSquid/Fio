//! What could be better about a map's navigation, each with the place to
//! point at and what its button does.

use crate::doc::{Link, LinkKind, Mesh, Navigation, Node};
use crate::paths::{Chain, ChainKind};
use crate::route::{Gate, Graph, Keys, Ways};
use crate::scene::Scene;
use crate::turn::{self, Foot};
use crate::{distance, mix, P3};
use fio_format::ids::UuidSource;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Nodes further apart than this are not offered a link.
const LINK_REACH: f64 = 384.0;
/// Two nodes of a mesh already joined are offered one when the way there is
/// is this many times as long.
const ROUND_ABOUT: f64 = 3.0;
/// The most links offered at once in a mesh: more come as these are taken.
const MOST_LINKS: usize = 12;
/// How often monsters have to get stuck in a place for it to be told.
const STUCK_TIMES: u32 = 3;
/// A portal's node is no further from its front than this.
const PORTAL_REACH: f64 = 128.0;

/// Where monsters got stuck in Play.
#[derive(Clone, Debug, PartialEq)]
pub struct StuckSpot {
    /// The mesh they were going by, by UUID.
    pub mesh: String,
    pub pos: P3,
    pub times: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Link through this door, gap or portal, or by this lift.
    Link,
    Portal,
    Mover,
    /// Monsters got stuck here.
    Stuck,
    /// The last scout did not get to this floor ([`crate::missed`]).
    Missed,
    /// A wall is in the way of links.
    Broken,
    /// A door needs a key.
    Key,
    /// Nodes doing the same job.
    Same,
    /// A part that cannot be reached.
    Apart,
    /// Gravity holds nobody at these nodes, now or later.
    Turned,
    /// A gravity volume can turn, and has no nodes for that.
    Unturned,
    /// Of a patrol: a leg is blocked, a stop is off the floor, nobody walks
    /// it.
    Leg,
    Stop,
    Unused,
}

/// The colour of its spot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Yellow.
    Offer,
    /// Red.
    Trouble,
    /// Grey.
    Note,
    /// Purple.
    Portal,
}

/// What a broken link becomes.
#[derive(Clone, Debug, PartialEq)]
pub enum Mend {
    /// Bent round by a new node here.
    Bend(Foot),
    Become(Link),
    Remove,
}

/// What a suggestion's button does.
#[derive(Clone, Debug, PartialEq)]
pub enum Fix {
    /// It has none.
    None,
    /// Make this link (its own UUID is empty).
    Link(Link),
    MoveNode {
        node: String,
        to: P3,
    },
    Repair(Vec<(String, Mend)>),
    /// Put these nodes on what is the floor now.
    Turn(Vec<(String, Foot)>),
    /// Have these links say the key they need.
    Mark {
        links: Vec<String>,
        key: String,
    },
    /// `gone`'s links go to `keep`.
    Merge {
        keep: String,
        gone: String,
    },
    /// Edits of the map's own PathNodes, by UUID: [`apply`] leaves them to
    /// the editor.
    MoveStop {
        stop: String,
        to: P3,
    },
    AddStops {
        after: String,
        at: Vec<P3>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    /// The same each time for the same thing: what [`Navigation::ignored`]
    /// holds.
    pub key: String,
    pub kind: Kind,
    pub tone: Tone,
    /// The mesh or the patrol ([`Chain::id`]) it is about; the other is
    /// empty.
    pub mesh: String,
    pub chain: String,
    /// The tab's line ("Link through this door? The way is clear.").
    pub title: String,
    /// The note's two ("Link through this door?", "The way is clear and 48
    /// units wide.").
    pub short: String,
    pub detail: String,
    /// The word on its button; empty: none.
    pub button: &'static str,
    /// The spot to ring and frame.
    pub at: P3,
    /// The door, portal, mover or wall to outline, by UUID.
    pub object: String,
    /// Two corners of the gap to outline when there is no such thing.
    pub gap: Option<(P3, P3)>,
    /// A line to draw dashed.
    pub line: Option<(P3, P3)>,
    pub nodes: Vec<String>,
    pub links: Vec<String>,
    pub fix: Fix,
}

/// Which nodes hang together, whatever the direction of the links.
struct Parts(Vec<usize>);

impl Parts {
    fn of(mesh: &Mesh, row: &HashMap<&str, usize>) -> Parts {
        let mut p = Parts((0..mesh.nodes.len()).collect());
        for l in &mesh.links {
            if let (Some(&a), Some(&b)) = (row.get(l.a.as_str()), row.get(l.b.as_str())) {
                p.join(a, b);
            }
        }
        p
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

fn new_link(a: &str, b: &str, kind: LinkKind, object: &str) -> Link {
    Link {
        id: String::new(),
        a: a.into(),
        b: b.into(),
        one_way: false,
        kind,
        on: true,
        needs: String::new(),
        object: object.into(),
        heat: 0,
    }
}

/// Everything that could be better, the meshes' first, in the order the tab
/// lists them. The ones the user ignored are left out. `chains`: the map's
/// [`crate::patrols`]; `stuck`: what the last Play saw.
pub fn suggest(
    nav: &Navigation,
    scene: &Scene,
    chains: &[Chain],
    stuck: &[StuckSpot],
) -> Vec<Suggestion> {
    let mut out = Vec::new();
    for mesh in &nav.meshes {
        if !mesh.nodes.is_empty() {
            of_mesh(mesh, scene, stuck, &mut out);
        }
    }
    for chain in chains.iter().filter(|c| c.kind == ChainKind::Patrol) {
        of_patrol(nav, scene, chain, &mut out);
    }
    let ignored: HashSet<&str> = nav.ignored.iter().map(String::as_str).collect();
    out.retain(|s| !ignored.contains(s.key.as_str()));
    out
}

/// Do what is suggested for the nodes `made` just now by itself: link those
/// that see each other, and merge those that do the same job. The user's own
/// stay as they are.
pub fn tidy(mesh: &mut Mesh, scene: &Scene, made: &HashSet<String>, ids: &mut dyn UuidSource) {
    // (A merge may make room for a link, and that is all.)
    for _ in 0..3 {
        let mut all = Vec::new();
        of_mesh(mesh, scene, &[], &mut all);
        let mut any = false;
        for s in all {
            match s.fix {
                Fix::Merge { keep, gone } => {
                    let of = |mesh: &Mesh, n: &str| {
                        mesh.links
                            .iter()
                            .filter(|l| l.a == n || l.b == n)
                            .map(|l| l.id.clone())
                            .collect::<Vec<_>>()
                    };
                    for (keep, gone) in [(&keep, &gone), (&gone, &keep)] {
                        if !made.contains(gone) {
                            continue;
                        }
                        let (mut new, theirs) = (mesh.clone(), of(mesh, gone));
                        let works = new.merge(keep, gone)
                            && theirs
                                .iter()
                                .filter_map(|id| new.link(id))
                                .all(|l| scene.link_works(&new, l));
                        if works {
                            (*mesh, any) = (new, true);
                            break;
                        }
                    }
                }
                Fix::Link(link) if made.contains(&link.a) || made.contains(&link.b) => {
                    if mesh.link_between(&link.a, &link.b).is_none() {
                        if let Some(id) = mesh.add_link(&link.a, &link.b, ids) {
                            if let Some(l) = mesh.link_mut(&id) {
                                *l = Link { id, ..link };
                            }
                            any = true;
                        }
                    }
                }
                _ => {}
            }
        }
        if !any {
            break;
        }
    }
}

fn of_mesh(mesh: &Mesh, scene: &Scene, stuck: &[StuckSpot], out: &mut Vec<Suggestion>) {
    let row: HashMap<&str, usize> = mesh
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.as_str(), i))
        .collect();
    let mut parts = Parts::of(mesh, &row);
    let blank = |key: String, kind, tone, at| Suggestion {
        key,
        kind,
        tone,
        mesh: mesh.id.clone(),
        chain: String::new(),
        title: String::new(),
        short: String::new(),
        detail: String::new(),
        button: "",
        at,
        object: String::new(),
        gap: None,
        line: None,
        nodes: Vec::new(),
        links: Vec::new(),
        fix: Fix::None,
    };
    let pair = |a: &Node, b: &Node| {
        if a.id < b.id {
            format!("{}:{}", a.id, b.id)
        } else {
            format!("{}:{}", b.id, a.id)
        }
    };

    portals(mesh, scene, &row, &mut parts, &blank, out);
    movers(mesh, scene, &row, &mut parts, &blank, out);

    // ---- links ----
    let graph = Graph::new(mesh, &scene.portals, &|_| Gate::Open);
    let mut known: HashMap<usize, Ways> = HashMap::new();
    let mut near: Vec<(f64, usize, usize)> = Vec::new();
    for (i, a) in mesh.nodes.iter().enumerate() {
        for (j, b) in mesh.nodes.iter().enumerate().skip(i + 1) {
            let d = distance(a.pos, b.pos);
            if d <= LINK_REACH && d > same_reach(mesh) {
                near.push((d, i, j));
            }
        }
    }
    near.sort_by(|x, y| x.0.total_cmp(&y.0).then((x.1, x.2).cmp(&(y.1, y.2))));
    let linked: HashSet<(usize, usize)> = mesh
        .links
        .iter()
        .filter_map(|l| Some((*row.get(l.a.as_str())?, *row.get(l.b.as_str())?)))
        .collect();
    let (mut offered, mut busy) = (0, HashSet::new());
    for (d, i, j) in near {
        if offered >= MOST_LINKS {
            break;
        }
        if linked.contains(&(i, j)) || linked.contains(&(j, i)) {
            continue;
        }
        let apart = parts.root(i) != parts.root(j);
        if !apart {
            if busy.contains(&i) || busy.contains(&j) || d < mesh.wide {
                continue;
            }
            let ways = known.entry(j).or_insert_with(|| graph.ways(j, Keys::MAX));
            if ways.cost[i] <= d * ROUND_ABOUT {
                continue;
            }
        }
        let (a, b) = (&mesh.nodes[i], &mesh.nodes[j]);
        let link = scene.read_link(mesh, &new_link(&a.id, &b.id, LinkKind::Walk, ""));
        let Some((one, other)) = mesh.feet(&link) else {
            continue;
        };
        let (from, to) = (one.at, other.at);
        let way = scene.way(mesh, one, other);
        let level = one.up == 0 && other.up == 0;
        if !way.clear || link.kind == LinkKind::Mover {
            continue;
        }
        offered += 1;
        busy.extend([i, j]);
        parts.join(i, j);
        let door = scene.solid(&link.object);
        let what = match (door, way.drop > 0.0) {
            (Some(_), _) => "through this door",
            (None, true) if one.up != other.up => "over this change of gravity",
            (None, true) => "down this drop",
            (None, false) if way.width < 256.0 => "through this gap",
            _ => "these two nodes",
        };
        let short = format!("Link {what}?");
        let at = door.map_or(way.narrow_at, |d| d.centre());
        let half = way.width * 0.5;
        let detail = match way.width {
            _ if way.drop > 0.0 && !link.one_way => "They fall over, and can come back.".into(),
            _ if way.drop > 0.0 => format!("It goes down {:.0} units: one way.", way.drop),
            w if w < 256.0 => format!("The way is clear and {w:.0} units wide."),
            _ => "The way is clear.".into(),
        };
        out.push(Suggestion {
            title: format!("{short} The way is clear."),
            short,
            detail,
            button: "Link",
            object: link.object.clone(),
            gap: (door.is_none() && level).then(|| {
                let across = if (to[0] - from[0]).abs() > (to[2] - from[2]).abs() {
                    [2.0, 0.0, half]
                } else {
                    [half, 0.0, 2.0]
                };
                let n = way.narrow_at;
                (
                    [n[0] - across[0], n[1], n[2] - across[2]],
                    [n[0] + across[0], n[1] + mesh.tall, n[2] + across[2]],
                )
            }),
            line: Some((from, to)),
            nodes: vec![link.a.clone(), link.b.clone()],
            fix: Fix::Link(link),
            ..blank(format!("link:{}", pair(a, b)), Kind::Link, Tone::Offer, at)
        });
    }

    // ---- where monsters got stuck ----
    for s in stuck
        .iter()
        .filter(|s| s.mesh == mesh.id && s.times >= STUCK_TIMES)
    {
        let node = mesh
            .nearest(s.pos)
            .filter(|(_, d)| *d <= 256.0)
            .map(|(n, _)| n);
        let to = node.and_then(|n| better_place(mesh, scene, n, s.pos));
        let title = format!("Monsters got stuck here {} times.", s.times);
        out.push(Suggestion {
            title: title.clone(),
            short: title,
            detail: if to.is_some() {
                "The node can stand where there is more room."
            } else {
                "Look for what is in their way."
            }
            .into(),
            button: if to.is_some() { "Move node" } else { "" },
            line: node.zip(to).map(|(n, to)| (n.pos, to)),
            nodes: node.map(|n| n.id.clone()).into_iter().collect(),
            fix: node.zip(to).map_or(Fix::None, |(n, to)| Fix::MoveNode {
                node: n.id.clone(),
                to,
            }),
            ..blank(
                format!(
                    "stuck:{}:{:.0},{:.0},{:.0}",
                    mesh.id, s.pos[0], s.pos[1], s.pos[2]
                ),
                Kind::Stuck,
                Tone::Trouble,
                s.pos,
            )
        });
    }

    broken(mesh, scene, &blank, out);

    // ---- keys ----
    let mut doors: BTreeMap<&str, Vec<&Link>> = BTreeMap::new();
    for l in mesh.links.iter().filter(|l| l.kind == LinkKind::Door) {
        if scene
            .solid(&l.object)
            .is_some_and(|d| !d.key.is_empty() && d.key != l.needs)
        {
            doors.entry(&l.object).or_default().push(l);
        }
    }
    for (id, links) in doors {
        let Some(door) = scene.solid(id) else {
            continue;
        };
        out.push(Suggestion {
            title: format!("Door needs {}: only holders can pass.", door.key),
            short: format!("Door needs {}", door.key),
            detail: "Mark the link, and only monsters that have the key go this way.".into(),
            button: "Mark",
            object: id.into(),
            links: links.iter().map(|l| l.id.clone()).collect(),
            fix: Fix::Mark {
                links: links.iter().map(|l| l.id.clone()).collect(),
                key: door.key.clone(),
            },
            ..blank(
                format!("key:{}:{id}", mesh.id),
                Kind::Key,
                Tone::Offer,
                door.centre(),
            )
        });
    }

    // ---- nodes doing the same job ----
    let mut gone = HashSet::new();
    for (i, a) in mesh.nodes.iter().enumerate() {
        for (j, b) in mesh.nodes.iter().enumerate().skip(i + 1) {
            let level = a.up == b.up
                && turn::rise(a.up, a.pos, b.pos).abs() <= mesh.step_up.max(8.0);
            if distance(a.pos, b.pos) > same_reach(mesh)
                || !level
                || gone.contains(&i)
                || gone.contains(&j)
                || !scene.fits(mesh, a.foot(), b.foot())
            {
                continue;
            }
            gone.insert(j);
            out.push(Suggestion {
                title: "2 nodes do the same job.".into(),
                short: "2 nodes do the same job.".into(),
                detail: "Merge them, and the first keeps the links of both.".into(),
                button: "Merge",
                nodes: vec![a.id.clone(), b.id.clone()],
                fix: Fix::Merge {
                    keep: a.id.clone(),
                    gone: b.id.clone(),
                },
                ..blank(
                    format!("same:{}", pair(a, b)),
                    Kind::Same,
                    Tone::Note,
                    mix(a.pos, b.pos, 0.5),
                )
            });
        }
    }

    turned(mesh, scene, &blank, out);

    // ---- parts that cannot be reached, those offered a link left out ----
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..mesh.nodes.len() {
        groups.entry(parts.root(i)).or_default().push(i);
    }
    // (Those that wait for gravity to turn: it is what brings one there.)
    groups.retain(|_, g| !g.iter().all(|&i| scene.waits(mesh, &mesh.nodes[i])));
    let biggest = groups
        .iter()
        .max_by_key(|(root, g)| (g.len(), std::cmp::Reverse(**root)))
        .map(|(r, _)| *r);
    for (root, nodes) in groups {
        if Some(root) == biggest {
            continue;
        }
        let first = nodes
            .iter()
            .map(|&i| &mesh.nodes[i].id)
            .min()
            .cloned()
            .unwrap_or_default();
        out.push(Suggestion {
            title: if nodes.len() == 1 {
                "This node cannot be reached.".into()
            } else {
                format!("These {} nodes cannot be reached.", nodes.len())
            },
            short: "This part cannot be reached.".into(),
            detail: "Nothing links it to the rest of the mesh.".into(),
            nodes: nodes.iter().map(|&i| mesh.nodes[i].id.clone()).collect(),
            ..blank(
                format!("apart:{first}"),
                Kind::Apart,
                Tone::Trouble,
                mesh.nodes[nodes[0]].pos,
            )
        });
    }
}

/// Nodes that were put on what is no longer the floor, by the volume.
fn turned(mesh: &Mesh, scene: &Scene, blank: &Blank, out: &mut Vec<Suggestion>) {
    let mut found: BTreeMap<&str, (P3, Vec<&crate::Node>)> = BTreeMap::new();
    for n in &mesh.nodes {
        if !scene.holds(mesh, n) && !scene.waits(mesh, n) {
            let at = n.foot().middle(mesh.tall);
            let here = scene.turning(at).map_or(n.volume.as_str(), |t| t.id.as_str());
            found.entry(here).or_insert((at, Vec::new())).1.push(n);
        }
    }
    // A volume that turns, with nodes for some of its ways only.
    for t in scene.turnings().iter().filter(|t| t.ups.len() > 1) {
        let own: Vec<&Node> = mesh.nodes.iter().filter(|n| n.volume == t.id).collect();
        // (From its nodes, and from all over it: those may stand at its edge.)
        let part = |k: usize, of: f64| t.lo[k] + (t.hi[k] - t.lo[k]) * of;
        let all = [0.5, 0.25, 0.75];
        let spread = all.iter().flat_map(|&x| all.iter().map(move |&z| (x, z)));
        let within: Vec<Foot> = spread
            .map(|(x, z)| [part(0, x), part(1, 0.5) - mesh.tall * 0.5, part(2, z)].into())
            .collect();
        let lands = |up: u8| {
            let from = own.iter().map(|n| n.foot()).chain(within.iter().copied());
            from.filter_map(|f| scene.turned(mesh, f, up)).next()
        };
        let not: Vec<(u8, Foot)> = (t.ups.iter())
            .filter(|&&up| !own.is_empty() && own.iter().all(|n| n.up != up))
            .filter_map(|&up| Some((up, lands(up)?)))
            .collect();
        let Some(&(_, there)) = not.first() else { continue };
        let ways: Vec<&str> = not.iter().map(|n| turn::gravity_name(n.0)).collect();
        out.push(Suggestion {
            title: format!("{} has no nodes for when it pulls {}.", t.name, ways.join(" or ")),
            short: format!("No nodes for when this pulls {}.", ways.join(" or ")),
            detail: "A wire can turn this gravity volume, and what is the floor then has no nodes. Send a Scout, or choose that gravity in the bar and add them.".into(),
            object: t.id.clone(),
            ..blank(format!("unturned:{}:{}", t.id, ways.join(",")), Kind::Unturned, Tone::Offer, there.at)
        });
    }
    for (volume, (at, nodes)) in found {
        let now = scene.turning(at);
        let up = scene.pull_at(at);
        let to: Vec<(String, Foot)> = (nodes.iter())
            .filter_map(|n| Some((n.id.clone(), scene.turned(mesh, n.foot(), up)?)))
            .filter(|(id, to)| mesh.node(id).is_some_and(|n| n.foot() != *to))
            .collect();
        let many = match nodes.len() {
            1 => "This node is".to_string(),
            n => format!("These {n} nodes are"),
        };
        let name = now.map_or("", |t| t.name.as_str());
        let what = match (now, turn::gravity_name(up)) {
            (None, _) => "The gravity volume that was here is gone".to_string(),
            (Some(_), way) if to.is_empty() => format!("{name} pulls {way}, and holds nobody here"),
            (Some(_), way) => format!("{name} pulls {way} now, and no wire turns it back"),
        };
        out.push(Suggestion {
            title: format!("{many} not on the floor any more."),
            short: "Not on the floor any more.".into(),
            detail: format!("{what}. Monsters pass over nodes that gravity does not hold them at."),
            button: if to.is_empty() { "" } else { "Turn over" },
            object: now.map_or(String::new(), |t| t.id.clone()),
            nodes: nodes.iter().map(|n| n.id.clone()).collect(),
            fix: if to.is_empty() { Fix::None } else { Fix::Turn(to) },
            ..blank(
                format!("turned:{volume}:{}", turn::gravity_name(nodes[0].up)),
                Kind::Turned,
                Tone::Trouble,
                nodes[0].pos,
            )
        });
    }
}

/// Nodes nearer than this to each other do the same job.
fn same_reach(mesh: &Mesh) -> f64 {
    (mesh.wide * 0.5).max(24.0)
}

type Blank<'a> = dyn Fn(String, Kind, Tone, P3) -> Suggestion + 'a;

fn portals(
    mesh: &Mesh,
    scene: &Scene,
    row: &HashMap<&str, usize>,
    parts: &mut Parts,
    blank: &Blank,
    out: &mut Vec<Suggestion>,
) {
    let mut done: HashSet<&str> = HashSet::new();
    for from in &scene.portals {
        let Some(to) = from.to.as_deref().and_then(|id| scene.portal(id)) else {
            continue;
        };
        if done.contains(from.id.as_str()) {
            continue;
        }
        if to.to.as_deref() == Some(&from.id) {
            done.insert(&to.id);
        }
        if mesh
            .links
            .iter()
            .any(|l| l.kind == LinkKind::Portal && (l.object == from.id || l.object == to.id))
        {
            continue;
        }
        let near = |p: P3| {
            mesh.nearest(p)
                .filter(|(_, d)| *d <= PORTAL_REACH)
                .map(|(n, _)| n)
        };
        let (Some(a), Some(b)) = (near(scene.portal_front(from)), near(scene.portal_front(to)))
        else {
            continue;
        };
        let link = new_link(&a.id, &b.id, LinkKind::Portal, &from.id);
        let Some(now) = scene.portal_link(&link).filter(|_| a.id != b.id) else {
            continue;
        };
        if !now.fits(mesh) {
            continue;
        }
        parts.join(row[a.id.as_str()], row[b.id.as_str()]);
        out.push(Suggestion {
            title: format!("Link through this portal? {} fit.", mesh.name),
            short: "Link through this portal?".into(),
            detail: format!("{} comes out at {}. {} fit.", from.name, to.name, mesh.name),
            button: "Link",
            object: from.id.clone(),
            line: Some((a.pos, b.pos)),
            nodes: vec![a.id.clone(), b.id.clone()],
            fix: Fix::Link(link),
            ..blank(
                format!("portal:{}:{}", mesh.id, from.id),
                Kind::Portal,
                Tone::Portal,
                from.pos,
            )
        });
    }
}

fn movers(
    mesh: &Mesh,
    scene: &Scene,
    row: &HashMap<&str, usize>,
    parts: &mut Parts,
    blank: &Blank,
    out: &mut Vec<Suggestion>,
) {
    if mesh.flies() {
        return;
    }
    let reach = crate::ride::reach(mesh.wide);
    for s in scene
        .solids
        .iter()
        .filter(|s| s.is_mover)
    {
        let stops = s.stops();
        if stops.len() < 2 {
            continue;
        }
        if mesh
            .links
            .iter()
            .any(|l| l.kind == LinkKind::Mover && l.object == s.id)
        {
            continue;
        }
        // The node beside each stop.
        let beside = |stop: P3| {
            let there = mesh
                .nodes
                .iter()
                .filter(|n| s.beside(stop, n.foot(), reach, mesh.step_up));
            there.min_by(|a, b| {
                distance(a.pos, s.deck(stop)).total_cmp(&distance(b.pos, s.deck(stop)))
            })
        };
        let at: Vec<&Node> = stops.iter().filter_map(|&p| beside(p)).collect();
        let Some(&a) = at.first() else { continue };
        let Some(&b) = at
            .iter()
            .find(|b| parts.root(row[b.id.as_str()]) != parts.root(row[a.id.as_str()]))
        else {
            continue;
        };
        let link = new_link(&a.id, &b.id, LinkKind::Mover, &s.id);
        if !scene.link_works(mesh, &link) {
            continue;
        }
        parts.join(row[a.id.as_str()], row[b.id.as_str()]);
        let name = if s.name.is_empty() { "It" } else { &s.name };
        out.push(Suggestion {
            title: "This lift joins two parts: link by it?".into(),
            short: "Link by this lift?".into(),
            detail: format!("{name} stops beside both nodes. Monsters wait for it and ride."),
            button: "Link",
            object: s.id.clone(),
            line: Some((a.pos, b.pos)),
            nodes: vec![a.id.clone(), b.id.clone()],
            fix: Fix::Link(link),
            ..blank(
                format!("mover:{}:{}", mesh.id, s.id),
                Kind::Mover,
                Tone::Offer,
                s.centre(),
            )
        });
    }
}

fn broken(mesh: &Mesh, scene: &Scene, blank: &Blank, out: &mut Vec<Suggestion>) {
    // By what is in the way, in the order it is met.
    let mut groups: Vec<(String, P3, Vec<(String, Mend)>)> = Vec::new();
    let mut uncalled = false;
    for l in mesh.links.iter().filter(|l| !scene.link_works(mesh, l)) {
        let Some((one, other)) = mesh.feet(l) else {
            continue;
        };
        let (a, b) = (one.at, other.at);
        let (what, at, mend) = match l.kind {
            LinkKind::Portal => ("portal".to_string(), mix(a, b, 0.5), Mend::Remove),
            LinkKind::Mover => {
                let lift = scene.solid(&l.object).and_then(|s| s.service.as_ref());
                uncalled |= lift.is_some_and(|s| !s.is_called());
                ("mover".to_string(), mix(a, b, 0.5), Mend::Remove)
            }
            _ => {
                let way = scene.way(mesh, one, other);
                let now = scene.read_link(mesh, l);
                let mend = match scene.link_works(mesh, &now) {
                    true => Mend::Become(now),
                    false => bend(mesh, scene, one, other, way.stopped_at)
                        .map_or(Mend::Remove, Mend::Bend),
                };
                (
                    way.stopped_by,
                    if way.clear {
                        mix(a, b, 0.5)
                    } else {
                        way.stopped_at
                    },
                    mend,
                )
            }
        };
        match groups
            .iter_mut()
            .find(|g| g.0 == what && (!what.is_empty() || distance(g.1, at) < 256.0))
        {
            Some(g) => g.2.push((l.id.clone(), mend)),
            None => groups.push((what, at, vec![(l.id.clone(), mend)])),
        }
    }
    for (what, at, mends) in groups {
        let n = plural(mends.len(), "link");
        let (title, detail, object) = match what.as_str() {
            "portal" => (
                format!("A portal that is gone breaks {n}."),
                "The portal, or the one it led to, is not there, or is too small.",
                "",
            ),
            "mover" if uncalled => (
                format!("Nothing calls this lift: {n} by it will not work."),
                "Give it a button that sends it to each floor, or have it start on.",
                "",
            ),
            "mover" => (
                format!("A lift breaks {n}."),
                "The mover is gone, or does not go there any more.",
                "",
            ),
            "" => (
                format!("The floor you changed breaks {n}."),
                "There is no floor to walk on, or the step is too high.",
                "",
            ),
            wall => (
                format!("A wall you changed breaks {n}."),
                "Repair takes them round it, or takes them out.",
                wall,
            ),
        };
        let links: Vec<String> = mends.iter().map(|m| m.0.clone()).collect();
        out.push(Suggestion {
            short: title.clone(),
            title,
            detail: detail.into(),
            button: "Repair",
            object: object.into(),
            key: String::new(),
            fix: Fix::Repair(mends),
            links: links.clone(),
            ..blank(String::new(), Kind::Broken, Tone::Trouble, at)
        });
        // Another link broken by the same wall is something new to say.
        let mut ids = links;
        ids.sort();
        if let Some(s) = out.last_mut() {
            s.key = format!("broken:{}", ids.join(","));
        }
    }
}

/// A place beside `at` to go round by, from `a` to `b`.
fn bend(mesh: &Mesh, scene: &Scene, a: Foot, b: Foot, at: P3) -> Option<Foot> {
    let up = a.up;
    if up != b.up {
        return None;
    }
    let ([ax, _, az], [bx, _, bz]) = (turn::local(up, a.at), turn::local(up, b.at));
    let at = turn::local(up, at);
    let (dx, dz) = (bx - ax, bz - az);
    let flat = (dx * dx + dz * dz).sqrt();
    if flat < 1.0 {
        return None;
    }
    let side = [-(bz - az) / flat, (bx - ax) / flat];
    for i in 1..=20 {
        for sign in [1.0, -1.0] {
            let d = sign * f64::from(i) * 16.0;
            let p = [at[0] + side[0] * d, at[1], at[2] + side[1] * d];
            let mut p = Foot {
                at: turn::world(up, p),
                up,
            };
            if !mesh.flies() {
                let Some(floor) = scene.floor_of(p, mesh.step_up + 1.0) else {
                    continue;
                };
                p = floor;
            }
            let goes = |a: Foot, b: Foot| {
                let w = scene.way(mesh, a, b);
                w.clear && w.drop == 0.0
            };
            if scene.stands(p, mesh.wide, mesh.tall, mesh.step_up) && goes(a, p) && goes(p, b) {
                return Some(p);
            }
        }
    }
    None
}

/// Where `node` has more room, away from `stuck`, its links as good.
fn better_place(mesh: &Mesh, scene: &Scene, node: &Node, stuck: P3) -> Option<P3> {
    const ROUND: [[f64; 2]; 8] = [
        [1.0, 0.0],
        [0.7, 0.7],
        [0.0, 1.0],
        [-0.7, 0.7],
        [-1.0, 0.0],
        [-0.7, -0.7],
        [0.0, -1.0],
        [0.7, -0.7],
    ];
    let mut moved = mesh.clone();
    let up = node.up;
    let room = |at: P3| {
        (1..=6)
            .take_while(|&i| {
                scene.stands(Foot { at, up }, mesh.wide + f64::from(i) * 32.0, mesh.tall, mesh.step_up)
            })
            .count()
    };
    let was = (room(node.pos), distance(node.pos, stuck));
    let mut best: Option<((usize, f64), P3)> = None;
    for r in [32.0, 64.0, 96.0] {
        for way in ROUND {
            let [x, y, z] = turn::local(up, node.pos);
            let mut p = turn::world(up, [x + way[0] * r, y, z + way[1] * r]);
            if !mesh.flies() {
                let floor = scene.floor_of(Foot { at: p, up }, mesh.step_up + 1.0);
                let level = |f: &Foot| turn::rise(up, f.at, node.pos).abs() <= mesh.step_up + 1.0;
                let Some(floor) = floor.filter(level) else {
                    continue;
                };
                p = floor.at;
            }
            let score = (room(p), distance(p, stuck));
            if score.0 <= was.0
                || best
                    .as_ref()
                    .is_some_and(|b| score.0 < b.0 .0 || (score.0 == b.0 .0 && score.1 <= b.0 .1))
            {
                continue;
            }
            if let Some(n) = moved.node_mut(&node.id) {
                n.pos = p;
            }
            if moved
                .links
                .iter()
                .filter(|l| l.a == node.id || l.b == node.id)
                .all(|l| scene.link_works(&moved, l))
            {
                best = Some((score, p));
            }
        }
    }
    best.map(|b| b.1)
}

fn of_patrol(nav: &Navigation, scene: &Scene, chain: &Chain, out: &mut Vec<Suggestion>) {
    let blank = |key: String, kind, tone, at| Suggestion {
        key,
        kind,
        tone,
        mesh: String::new(),
        chain: chain.id().to_string(),
        title: String::new(),
        short: String::new(),
        detail: String::new(),
        button: "",
        at,
        object: String::new(),
        gap: None,
        line: None,
        nodes: Vec::new(),
        links: Vec::new(),
        fix: Fix::None,
    };
    let Some(first) = chain.stops.first() else {
        return;
    };
    let Some(user) = chain.users.first() else {
        out.push(Suggestion {
            title: "Nobody uses this path.".into(),
            short: "Nobody uses this path.".into(),
            detail: "No monster walks it, and no mover follows it: give it to one, or take it out."
                .into(),
            nodes: chain.stops.iter().map(|s| s.id.clone()).collect(),
            ..blank(
                format!("unused:{}", first.id),
                Kind::Unused,
                Tone::Note,
                first.pos,
            )
        });
        return;
    };
    // By the body of the first who walks it.
    let own = nav.mesh_of(&user.navigation, user.flying, user.body);
    let (wide, tall) = user.body;
    let mut body = Mesh::new(
        String::new(),
        "",
        [0; 3],
        wide.min(64.0),
        tall.min(96.0),
        if user.flying { 0.0 } else { 18.0 },
    );
    if user.flying {
        body.used_by = crate::Users::Flying;
    }
    // Where the feet are when it is at each stop.
    let mut feet: Vec<Option<Foot>> = Vec::new();
    for s in &chain.stops {
        let here = scene.pull_at(s.pos);
        let floor = if user.flying {
            Some(s.pos.into())
        } else {
            let foot = Foot {
                at: s.pos,
                up: here,
            };
            scene
                .floor_of(foot, 1.0)
                .filter(|f| turn::rise(here, s.pos, f.at) <= 256.0)
        };
        if floor.is_none() {
            let beside = (1..=8).flat_map(|i| {
                [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]].map(|d| {
                    [
                        s.pos[0] + d[0] * 32.0 * f64::from(i),
                        s.pos[1],
                        s.pos[2] + d[1] * 32.0 * f64::from(i),
                    ]
                })
            });
            let to = beside
                .filter_map(|p| {
                    Some([
                        p[0],
                        scene.floor(p, 64.0).filter(|y| (p[1] - y).abs() <= 256.0)?,
                        p[2],
                    ])
                })
                .find(|p| scene.stands(*p, body.wide, body.tall, body.step_up));
            out.push(Suggestion {
                title: format!("The stop {} is off the floor.", s.name),
                short: "This stop is off the floor.".into(),
                detail: format!(
                    "{} can not stand there.",
                    if user.name.is_empty() {
                        "The monster"
                    } else {
                        &user.name
                    }
                ),
                button: if to.is_some() { "Move stop" } else { "" },
                line: to.map(|to| (s.pos, to)),
                nodes: vec![s.id.clone()],
                fix: to.map_or(Fix::None, |to| Fix::MoveStop {
                    stop: s.id.clone(),
                    to,
                }),
                ..blank(format!("stop:{}", s.id), Kind::Stop, Tone::Trouble, s.pos)
            });
        }
        feet.push(floor);
    }
    for (i, j) in chain.legs() {
        let (a, b) = (&chain.stops[i], &chain.stops[j]);
        let (Some(from), Some(to)) = (feet[i], feet[j]) else {
            continue;
        };
        let way = scene.way(&body, from, to);
        // It has arrived when it is within the stop's radius.
        if way.clear || distance(way.stopped_at, to.at) <= b.radius.max(1.0) {
            continue;
        }
        if own.is_some_and(|m| crate::route(nav, &m.id, from, to, scene).is_some()) {
            continue; // the mesh takes it round
        }
        let round = bend(&body, scene, from, to, way.stopped_at);
        out.push(Suggestion {
            title: format!("The way from {} to {} is blocked.", a.name, b.name),
            short: "A leg of this patrol is blocked.".into(),
            detail: match (&round, own) {
                (Some(_), _) => "One more stop takes it round.",
                (None, Some(_)) => "The mesh has no way round either.",
                (None, None) => "Record or draw a mesh here, and the patrol takes its way.",
            }
            .into(),
            button: if round.is_some() { "Route round" } else { "" },
            object: way.stopped_by,
            line: Some((from.at, to.at)),
            nodes: vec![a.id.clone(), b.id.clone()],
            fix: round.map_or(Fix::None, |p| Fix::AddStops {
                after: a.id.clone(),
                at: vec![p.at],
            }),
            ..blank(
                format!("leg:{}:{}", a.id, b.id),
                Kind::Leg,
                Tone::Trouble,
                way.stopped_at,
            )
        });
    }
}

/// Do what a suggestion's button says. False: it changed nothing (it has no
/// button, what it is about is gone, or it is an edit of the map's own
/// PathNodes, which is the editor's to make).
pub fn apply(nav: &mut Navigation, suggestion: &Suggestion, ids: &mut dyn UuidSource) -> bool {
    let Some(mesh) = nav.mesh_mut(&suggestion.mesh) else {
        return false;
    };
    match &suggestion.fix {
        Fix::None | Fix::MoveStop { .. } | Fix::AddStops { .. } => false,
        Fix::Link(link) => {
            if mesh.link_between(&link.a, &link.b).is_some() {
                return false;
            }
            let Some(id) = mesh.add_link(&link.a, &link.b, ids) else {
                return false;
            };
            if let Some(l) = mesh.link_mut(&id) {
                *l = Link { id, ..link.clone() };
            }
            true
        }
        Fix::MoveNode { node, to } => mesh.node_mut(node).map(|n| n.pos = *to).is_some(),
        Fix::Turn(nodes) => {
            let mut any = false;
            for (id, foot) in nodes {
                if let Some(n) = mesh.node_mut(id) {
                    (n.pos, n.up, any) = (foot.at, foot.up, true);
                }
            }
            any
        }
        Fix::Repair(mends) => {
            let mut any = false;
            for (id, mend) in mends {
                let Some(l) = mesh.link(id).cloned() else {
                    continue;
                };
                any = true;
                match mend {
                    Mend::Remove => {
                        mesh.remove_link(id);
                    }
                    Mend::Become(new) => {
                        if let Some(at) = mesh.link_mut(id) {
                            *at = new.clone();
                        }
                    }
                    Mend::Bend(p) => {
                        mesh.bend(&l.id, *p, ids);
                    }
                }
            }
            any
        }
        Fix::Mark { links, key } => {
            let mut any = false;
            for l in mesh.links.iter_mut().filter(|l| links.contains(&l.id)) {
                any |= l.needs != *key;
                l.needs.clone_from(key);
            }
            any
        }
        Fix::Merge { keep, gone } => mesh.merge(keep, gone),
    }
}
