//! The map as navigation sees it: walls, doors, movers and portals, and
//! whether a body gets from one place to another. Read from the World in one
//! go, so that it can be used on another thread. Furniture (models, props)
//! and curves are not looked at.

use crate::body::{self, pull_of, Block, Walls, Way};
use crate::doc::{Link, LinkKind, Mesh};
use crate::ride::{reach, Line};
use crate::turn::{self, Foot, Pull, Turned, UPS};
use crate::{mix, Node, P3};
use fio_geometry::kinds::{self, PASS_MONSTERS};
use fio_json::{Map, Value};
use fio_physics::classify;
use fio_physics::gravity_volumes::{volume_bounds, Volume, AFFECTS_MONSTERS};
use fio_physics::inputs::Terrain;
use fio_world::World;
use std::collections::HashMap;
use std::sync::Arc;

/// The size of the squares solids are filed under.
const CELL: f64 = 256.0;
/// How far a portal's node stands in front of it.
pub const PORTAL_FRONT: f64 = 48.0;
/// A brush.
#[derive(Clone, Debug)]
pub struct Solid {
    pub id: String,
    pub name: String,
    pub lo: P3,
    pub hi: P3,
    /// Its sides when it is not that box: inside where `n . p <= d`.
    planes: Vec<[f64; 4]>,
    pub is_door: bool,
    /// Something that carries: a mover that is no door.
    pub is_mover: bool,
    /// The key a door asks for.
    pub key: String,
    pub locked: bool,
    /// Where a mover goes; of a wall or door, nothing.
    pub line: Line,
}

impl Solid {
    fn block(&self) -> Block<'_> {
        Block {
            lo: self.lo,
            hi: self.hi,
            planes: &self.planes,
            is_door: self.is_door,
            is_mover: self.is_mover,
            id: &self.id,
            row: 0,
        }
    }

    pub fn centre(&self) -> P3 {
        mix(self.lo, self.hi, 0.5)
    }

    /// Where the middle of its top is with its centre at `stop`.
    pub fn deck(&self, stop: P3) -> P3 {
        [stop[0], stop[1] + (self.hi[1] - self.lo[1]) * 0.5, stop[2]]
    }

    /// Whether someone with their feet at `at` is beside it, or on it, when
    /// it is at `stop`: within `reach` of its edge, and level with its top.
    pub fn beside(&self, stop: P3, at: P3, reach: f64, step_up: f64) -> bool {
        let half = [0, 1, 2].map(|k| (self.hi[k] - self.lo[k]) * 0.5);
        crate::ride::beside(half, stop, at, reach, step_up)
    }
}

/// A portal, and where it leads.
#[derive(Clone, Debug)]
pub struct Portal {
    pub id: String,
    pub name: String,
    pub pos: P3,
    /// The way it faces.
    pub normal: P3,
    pub width: f64,
    pub height: f64,
    pub on: bool,
    /// The UUID of the portal it leads to.
    pub to: Option<String>,
}

/// What a portal link is, from its portals as they are now.
#[derive(Clone, Debug, PartialEq)]
pub struct PortalLink {
    /// UUID and name of the portal at `a`'s end, and of the one it leads to.
    pub from: (String, String),
    pub to: (String, String),
    /// The far one leads back.
    pub both_ways: bool,
    /// Both are on.
    pub open: bool,
    /// The size of the smaller opening.
    pub width: f64,
    pub height: f64,
}

impl PortalLink {
    pub fn fits(&self, mesh: &Mesh) -> bool {
        mesh.wide <= self.width && mesh.tall <= self.height
    }
}

/// A gravity volume, as the map's wires may have it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turning {
    pub id: String,
    pub name: String,
    /// Which way up it has everybody in it: as the map starts (that of the
    /// world while it is off), then as inputs that a wire sends it make it.
    pub ups: Vec<u8>,
    pub lo: P3,
    pub hi: P3,
}

impl Turning {
    /// Which way up it has everybody as the map starts.
    pub fn up(&self) -> u8 {
        self.ups.first().copied().unwrap_or(0)
    }
}

/// What the inputs in the map's wires do to volume `v`.
fn turning(v: &Volume, id: &str, wires: &[Wire]) -> Turning {
    let sent = |name: &str| wires.iter().any(|w| (w.id == id || (w.id.is_empty() && w.target == v.name)) && w.input == name);
    let to = wires.iter().filter(|w| w.id == id || (w.id.is_empty() && w.target == v.name));
    let to = to.filter(|w| w.input == "setgravity").filter_map(|w| fio_geometry::gravity::parse_direction(w.with.as_ref()));
    let mut ways: Vec<u8> = [v.target_down()].into_iter().chain(to).map(turn::up_of).collect();
    if sent("flipgravity") {
        ways.extend(ways.clone().into_iter().map(turn::opposite));
    }
    let on = v.enabled || sent("enable") || sent("toggle");
    let off = !v.enabled || sent("disable") || sent("toggle");
    let mut ups = vec![if v.enabled { ways[0] } else { 0 }];
    ups.extend(ways.into_iter().filter(|_| on));
    ups.extend(off.then_some(0));
    let mut seen = [false; UPS.len()];
    ups.retain(|u| !std::mem::replace(&mut seen[usize::from(*u)], true));
    Turning { id: id.into(), name: v.name.clone(), ups, lo: v.lo, hi: v.hi }
}

/// A wire: to what, which input and with what.
struct Wire {
    id: String,
    target: String,
    input: String,
    with: Option<Value>,
}

/// Every wire of the map that may turn a gravity volume.
fn wires_of(world: &World) -> Vec<Wire> {
    const TURNS: [&str; 5] = ["setgravity", "flipgravity", "enable", "disable", "toggle"];
    let mut out = Vec::new();
    let mut take = |all: &[Value]| {
        for c in all {
            let text = |key: &str| c.get(key).and_then(Value::as_str).unwrap_or("").to_string();
            let input = text("input").trim().to_lowercase();
            if TURNS.contains(&input.as_str()) {
                out.push(Wire { id: text("target_id"), target: text("target"), input, with: c.get("parameter").cloned() });
            }
        }
    };
    world.brushes.records.iter().for_each(|r| take(r.get("io_connections").and_then(Value::as_array).map_or(&[], |a| &a[..])));
    world.things.io.iter().for_each(|c| take(c));
    out
}

#[derive(Clone, Default)]
pub struct Scene {
    pub solids: Vec<Solid>,
    pub portals: Vec<Portal>,
    /// The gravity volumes that pull monsters, as the map starts.
    volumes: Vec<Volume>,
    /// Each one's UUID and name, and how it may pull in Play.
    turning: Vec<Turning>,
    cells: HashMap<(i64, i64), Vec<u32>>,
    /// Those over more than [`MOST_CELLS`] squares, looked at everywhere.
    vast: Vec<u32>,
    by_id: HashMap<String, usize>,
    terrain: Option<Arc<dyn Terrain>>,
}

fn text<'a>(m: &'a Map, key: &str) -> &'a str {
    m.get(key).and_then(Value::as_str).unwrap_or("")
}

fn on(m: &Map, key: &str) -> bool {
    m.get(key).is_some_and(Value::truthy)
}

fn number(m: &Map, key: &str, or: f64) -> f64 {
    m.get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(or)
}

/// The most squares one solid is filed in: a brush 65536 across.
const MOST_CELLS: i64 = 1 << 16;

fn cell(v: f64) -> i64 {
    (v / CELL).floor() as i64
}

/// A monster's body as navigation has it, wide and tall, from its sprite's
/// size: the standard person (128 by 192) is 64 wide and 96 tall.
pub fn body_of(props: &Map) -> (f64, f64) {
    let side = |key: &str, or: f64| {
        Some(number(props, key, or))
            .filter(|v| *v > 0.0)
            .unwrap_or(or)
    };
    let flying = text(props, "monster_type") == "flying";
    (
        side("sprite_width", if flying { 160.0 } else { 128.0 }) * 0.5,
        side("sprite_height", if flying { 160.0 } else { 192.0 }) * 0.5,
    )
}

/// The way a portal faces (`portal_transform.basis_from_rotation`).
fn facing(props: &Map) -> P3 {
    let r = props
        .get("rotation")
        .and_then(Value::as_vec3)
        .unwrap_or_else(|| [number(props, "angle", 0.0), 0.0, 0.0]);
    let (yaw, pitch) = (r[0].to_radians(), r[1].to_radians());
    let cp = fio_math::det::cos(pitch);
    [
        fio_math::det::sin(yaw) * cp,
        -fio_math::det::sin(pitch),
        fio_math::det::cos(yaw) * cp,
    ]
}

fn portal_on(props: &Map) -> bool {
    match props.get("active") {
        None => true,
        Some(Value::Str(s)) => !matches!(s.to_lowercase().as_str(), "false" | "0" | "no"),
        Some(v) => v.truthy(),
    }
}

/// The map's portals as they are now, in the order they are in.
pub fn portals_of(world: &World) -> Vec<Portal> {
    let t = &world.things;
    let portals = || (0..t.len()).filter(|&r| &*t.kind[r] == "portal");
    // The last thing of a name answers for it (`rebuild_links`).
    let rows: HashMap<&str, usize> = match portals().next() {
        Some(_) => (0..t.len()).map(|r| (&*t.names[r], r)).collect(),
        None => HashMap::new(),
    };
    let of_name = |name: &str| {
        let found = *rows.get(name)?;
        (&*t.kind[found] == "portal").then(|| t.ids[found].to_string())
    };
    let portal = |r: usize| {
        let p = &t.props[r];
        let target = text(p, "portal_target");
        Portal {
            id: t.ids[r].to_string(),
            name: t.names[r].to_string(),
            pos: t.pos[r].to_array(),
            normal: facing(p),
            width: number(p, "width", 128.0).max(16.0),
            height: number(p, "height", 256.0).max(16.0),
            on: portal_on(p),
            to: if target.is_empty() {
                None
            } else {
                of_name(target)
            },
        }
    };
    portals().map(portal).collect()
}

impl std::fmt::Debug for Scene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Scene({} solids, {} portals)",
            self.solids.len(),
            self.portals.len()
        )
    }
}

impl Scene {
    /// Everything in the way of a monster, as the map has it: doors shut and
    /// movers where they start. `terrain`: the map's, when it has one.
    pub fn of(world: &World, terrain: Option<Arc<dyn Terrain>>) -> Scene {
        let solver = fio_geometry::GeoCache::new();
        let b = &world.brushes;
        let mut scene = Scene {
            portals: portals_of(world),
            terrain: terrain.filter(|t| t.is_solid()),
            ..Default::default()
        };
        let mut wires = None;
        for r in 0..b.len() {
            let rec = &b.records[r];
            if on(rec, "is_gravity_volume") && !on(rec, "disabled") {
                let v = Volume::new(b.handle(r), rec, volume_bounds(rec, &solver));
                if v.affects & AFFECTS_MONSTERS != 0 && v.size.is_finite() {
                    let wires = wires.get_or_insert_with(|| wires_of(world));
                    scene.turning.push(turning(&v, &b.ids[r], wires));
                    scene.volumes.push(v);
                }
            }
            if !matches!(
                classify::filing(rec, true),
                classify::Filing::Static | classify::Filing::Moving
            ) || on(rec, "disabled")
            {
                continue;
            }
            if kinds::passes_mask(rec) & PASS_MONSTERS != 0 {
                continue;
            }
            let c = fio_physics::grid::collider_from_record(b.handle(r), rec, &solver, None, 0);
            let planes = match &c.shape {
                Some(s) if rec.contains_key("geometry") => fio_physics::grid::world_planes(s),
                _ => Vec::new(),
            };
            let is_door = on(rec, "is_door");
            let is_mover = !is_door && on(rec, "is_mover");
            let (lo, hi) = (
                [c.bounds[0], c.bounds[1], c.bounds[2]],
                [c.bounds[3], c.bounds[4], c.bounds[5]],
            );
            if lo.iter().chain(&hi).any(|v| !v.is_finite()) {
                continue;
            }
            scene.add(Solid {
                id: b.ids[r].to_string(),
                name: text(rec, "name").to_string(),
                lo,
                hi,
                planes,
                is_door,
                is_mover,
                key: if is_door && on(rec, "door_needs_key") {
                    text(rec, "door_key_name").to_string()
                } else {
                    String::new()
                },
                locked: is_door && on(rec, "door_locked"),
                line: if is_mover {
                    Line::of(world, rec, mix(lo, hi, 0.5))
                } else {
                    Line::default()
                },
            });
        }
        scene
    }

    fn add(&mut self, solid: Solid) {
        let at = self.solids.len();
        let (x0, x1, z0, z1) = (
            cell(solid.lo[0]),
            cell(solid.hi[0]),
            cell(solid.lo[2]),
            cell(solid.hi[2]),
        );
        if (x1.saturating_sub(x0))
            .saturating_add(1)
            .saturating_mul(z1.saturating_sub(z0).saturating_add(1))
            > MOST_CELLS
        {
            self.vast.push(at as u32);
        } else {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    self.cells.entry((x, z)).or_default().push(at as u32);
                }
            }
        }
        self.by_id.entry(solid.id.clone()).or_insert(at);
        self.solids.push(solid);
    }

    /// Everything in the way, in the map's order.
    pub fn solids(&self) -> &[Solid] {
        &self.solids
    }

    /// A door, mover or wall by its UUID.
    pub fn solid(&self, id: &str) -> Option<&Solid> {
        self.by_id.get(id).map(|&i| &self.solids[i])
    }

    pub fn portal(&self, id: &str) -> Option<&Portal> {
        self.portals.iter().find(|p| p.id == id)
    }

    fn near(&self, lo: P3, hi: P3) -> impl Iterator<Item = &Solid> + '_ {
        let (x0, x1, z0, z1) = (cell(lo[0]), cell(hi[0]), cell(lo[2]), cell(hi[2]));
        (x0..=x1)
            .flat_map(move |x| (z0..=z1).map(move |z| (x, z)))
            .flat_map(move |at| {
                // One in several squares answers in the first of them only.
                let first = move |s: &&Solid| {
                    at.0 == cell(s.lo[0]).max(x0) && at.1 == cell(s.lo[2]).max(z0)
                };
                self.cells
                    .get(&at)
                    .into_iter()
                    .flatten()
                    .map(|&i| &self.solids[i as usize])
                    .filter(first)
            })
            .chain(self.vast.iter().map(|&i| &self.solids[i as usize]))
    }

    /// The height of the floor under `at`: the highest one no more than `up`
    /// above it. A mover is no floor: it may be elsewhere.
    pub fn floor(&self, at: P3, up: f64) -> Option<f64> {
        body::floor(self, at, up)
    }

    /// The same for one who stands another way up: that floor under (or a
    /// little over) their feet.
    pub fn floor_of(&self, foot: Foot, up: f64) -> Option<Foot> {
        let mut at = turn::local(foot.up, foot.at);
        at[1] = if foot.up == 0 {
            body::floor(self, at, up)
        } else {
            body::floor(&Turned { walls: self, up: foot.up }, at, up)
        }?;
        Some(Foot { at: turn::world(foot.up, at), up: foot.up })
    }

    /// The gravity volume a place is in: its place in the scene's list,
    /// whether it is on or not.
    pub fn volume_at(&self, at: P3) -> Option<usize> {
        let inside = |v: &Volume| v.contains(at[0], at[1], at[2]);
        let all = self.volumes.iter().enumerate().filter(|(_, v)| inside(v));
        all.min_by(|a, b| a.1.size.total_cmp(&b.1.size)).map(|v| v.0)
    }

    /// Whether somebody of `mesh` stands at the node as the map starts.
    pub fn holds(&self, mesh: &Mesh, node: &Node) -> bool {
        mesh.flies() || self.pull(node.foot().middle(mesh.tall)).holds(node.up)
    }

    /// Every gravity volume that pulls monsters.
    pub fn turnings(&self) -> &[Turning] {
        &self.turning
    }

    /// The map with some of its volumes turned, by UUID and which way up
    /// they have everybody then: as it may be later in Play.
    pub fn once_turned(&self, ups: &[(String, u8)]) -> Scene {
        let mut out = self.clone();
        for (v, t) in out.volumes.iter_mut().zip(&mut out.turning) {
            let Some(up) = ups.iter().find(|u| u.0 == t.id).map(|u| u.1) else { continue };
            v.enabled = true;
            v.set_direction(UPS[usize::from(up)].map(|k| 0.0 - k));
            t.ups.sort_by_key(|u| *u != up);
        }
        out
    }

    /// The gravity volume a place is in, on or off, with what may turn it.
    pub fn turning(&self, at: P3) -> Option<&Turning> {
        self.turning.get(self.volume_at(at)?)
    }

    /// Whether gravity has somebody so tall stand there as the map starts,
    /// or may have in Play.
    pub fn serves(&self, foot: Foot, tall: f64) -> bool {
        let at = foot.middle(tall);
        self.pull(at).holds(foot.up) || self.turning(at).is_some_and(|t| t.ups.contains(&foot.up))
    }

    /// Whether nobody stands at the node as the map starts, but will once
    /// its volume has turned.
    pub fn waits(&self, mesh: &Mesh, node: &Node) -> bool {
        !self.holds(mesh, node) && self.serves(node.foot(), mesh.tall)
    }

    /// Have each new or moved node say which gravity volume it is in.
    pub fn note_volumes(&self, was: &crate::Navigation, nav: &mut crate::Navigation) {
        for m in nav.meshes.iter_mut().filter(|m| !m.flies()) {
            let had: HashMap<&str, &Node> = was.mesh(&m.id).into_iter().flat_map(|o| &o.nodes).map(|n| (n.id.as_str(), n)).collect();
            for n in &mut m.nodes {
                if had.get(n.id.as_str()).is_none_or(|h| h.foot() != n.foot()) {
                    n.volume = self.turning(n.foot().middle(m.tall)).map_or(String::new(), |t| t.id.clone());
                }
            }
        }
    }

    /// The floor of the volume that somebody at the node is in, once that
    /// has them `up`. `None`: it has none for them.
    pub fn turned(&self, mesh: &Mesh, foot: Foot, up: u8) -> Option<Foot> {
        let at = foot.middle(mesh.tall);
        let there = self.floor_of(Foot { at, up }, 0.0)?;
        let same = self.volume_at(at) == self.volume_at(there.middle(mesh.tall));
        (same && self.stands(there, mesh.wide, mesh.tall, mesh.step_up)).then_some(there)
    }

    /// Which way up gravity has it at a place, as the map starts.
    pub fn pull_at(&self, at: P3) -> u8 {
        self.pull(at).up
    }

    /// Which way up they stand who have their feet at `at`: as gravity holds
    /// them there, on the nearest floor. For a place that was pointed at.
    /// (One that a volume may make the floor in Play is as good.)
    pub fn foot(&self, at: P3, tall: f64) -> Foot {
        let far = |f: &Foot| {
            let floor = self.floor_of(*f, 18.0)?;
            Some(crate::distance(floor.at, f.at)).filter(|d| *d <= 64.0)
        };
        let stood = (0..UPS.len() as u8).map(|up| Foot { at, up }).filter(|f| self.serves(*f, tall));
        let near = stood.filter_map(|f| Some((far(&f)?, f)));
        match self.volumes.is_empty() {
            true => at.into(),
            false => near.min_by(|a, b| a.0.total_cmp(&b.0)).map_or(at.into(), |n| n.1),
        }
    }

    /// Whether a body stands at `feet` without touching a wall. The lowest
    /// `step_up` of it steps over things.
    pub fn stands(&self, feet: impl Into<Foot>, wide: f64, tall: f64, step_up: f64) -> bool {
        let foot = feet.into();
        if foot.up == 0 {
            return body::stands(self, foot.at, wide, tall, step_up);
        }
        let turned = Turned { walls: self, up: foot.up };
        body::stands(&turned, turn::local(foot.up, foot.at), wide, tall, step_up)
    }

    /// What a body of `mesh`'s size meets going straight from `a` to `b`. It
    /// may keep to one side by up to half its own width.
    pub fn way(&self, mesh: &Mesh, a: impl Into<Foot>, b: impl Into<Foot>) -> Way {
        body::way(self, mesh, a, b, true)
    }

    /// Whether a body of `mesh`'s size gets straight from `a` to `b`.
    pub fn fits(&self, mesh: &Mesh, a: impl Into<Foot>, b: impl Into<Foot>) -> bool {
        body::way(self, mesh, a, b, false).clear
    }

    /// Where somebody of `mesh` is who went from `a` until they were over
    /// (or under) `to`, and the way there. `None`: they do not get there.
    /// `turned`: a volume, by its place in the scene's list, and which way
    /// up it has everybody by then.
    pub fn go(&self, mesh: &Mesh, a: Foot, to: P3, turned: Option<(usize, u8)>) -> (Way, Option<Foot>) {
        body::go(self, mesh, a, to, turned)
    }

    /// What riding `mover` from beside `a` to beside `b` counts for in a
    /// route, its wait included. `None`: it does not go that way.
    pub fn ride(&self, mesh: &Mesh, mover: &Solid, a: P3, b: P3) -> Option<f64> {
        let near = |p: P3| move |stop: P3| mover.beside(stop, p, reach(mesh.wide), mesh.step_up);
        mover.line.between(near(a), near(b)).map(|t| t.2)
    }

    /// The mover that takes someone from beside `a` to beside `b`.
    pub fn carrier(&self, mesh: &Mesh, a: P3, b: P3) -> Option<&Solid> {
        self.solids
            .iter()
            .find(|s| s.is_mover && self.ride(mesh, s, a, b).is_some())
    }

    /// Where a portal's node goes: on the floor in front of it.
    pub fn portal_front(&self, portal: &Portal) -> P3 {
        let [nx, _, nz] = portal.normal;
        let flat = (nx * nx + nz * nz).sqrt();
        let n = if flat > 1e-3 {
            [portal.normal[0] / flat, portal.normal[2] / flat]
        } else {
            [0.0, 0.0]
        };
        let at = [
            portal.pos[0] + n[0] * PORTAL_FRONT,
            portal.pos[1],
            portal.pos[2] + n[1] * PORTAL_FRONT,
        ];
        [
            at[0],
            self.floor(at, 0.0)
                .unwrap_or(portal.pos[1] - portal.height * 0.5),
            at[2],
        ]
    }

    /// What a portal link is now, from the portals it follows. `None`: it is
    /// no portal link, or the portal is gone or leads nowhere.
    pub fn portal_link(&self, link: &Link) -> Option<PortalLink> {
        portal_link(&self.portals, link)
    }

    /// Whether a link can be taken by a body of its mesh's size: as it is
    /// drawn, or through what it goes through.
    pub fn link_works(&self, mesh: &Mesh, link: &Link) -> bool {
        let Some((from, to)) = mesh.feet(link) else {
            return false;
        };
        let (a, b) = (from.at, to.at);
        match link.kind {
            LinkKind::Portal => self.portal_link(link).is_some_and(|p| p.fits(mesh)),
            LinkKind::Mover => self.solid(&link.object).is_some_and(|s| {
                (s.is_mover && from.up == 0 && to.up == 0)
                    && (self.ride(mesh, s, a, b).is_some() || self.ride(mesh, s, b, a).is_some())
            }),
            _ => {
                let way = self.way(mesh, from, to);
                // (Between floors of other gravity one falls both ways.)
                let back = || from.up != to.up && self.fits(mesh, to, from);
                way.clear && (link.one_way || way.drop == 0.0 || back())
            }
        }
    }

    /// What `link` goes through, read from the map: its kind, its door or
    /// mover and, down a ledge, the one way (its ends are swapped if it only
    /// goes the other). For a link just made, or whose nodes moved. A key
    /// the door asks for is left to a suggestion. A portal link, and one
    /// that is blocked, stay as they are.
    pub fn read_link(&self, mesh: &Mesh, link: &Link) -> Link {
        let mut out = link.clone();
        let Some((a, b)) = mesh.feet(link).filter(|_| link.kind != LinkKind::Portal) else {
            return out;
        };
        let mut way = self.way(mesh, a, b);
        if !way.clear {
            way = self.way(mesh, b, a);
            if !way.clear {
                let upright = a.up == 0 && b.up == 0;
                if let Some(s) = self.carrier(mesh, a.at, b.at).filter(|_| upright) {
                    (out.kind, out.object) = (LinkKind::Mover, s.id.clone());
                }
                return out;
            }
            // Only the other way: down.
            std::mem::swap(&mut out.a, &mut out.b);
        }
        // Between two floors of other gravity, and back.
        if a.up != b.up && self.fits(mesh, a, b) && self.fits(mesh, b, a) {
            way.drop = 0.0;
        }
        (out.kind, out.object) = match way.doors.first() {
            Some(d) => (LinkKind::Door, d.clone()),
            None if way.drop > 0.0 => (LinkKind::Drop, String::new()),
            None => (LinkKind::Walk, String::new()),
        };
        if way.drop > 0.0 {
            out.one_way = true;
        } else if link.kind == LinkKind::Drop {
            out.one_way = false;
        }
        out
    }
}

impl Walls for Scene {
    fn each(&self, lo: P3, hi: P3, f: &mut dyn FnMut(&Block) -> bool) -> bool {
        self.near(lo, hi).any(|s| f(&s.block()))
    }

    fn ground(&self, x: f64, z: f64) -> Option<f64> {
        self.terrain.as_ref()?.height_at(x, z)
    }

    fn turns(&self) -> bool {
        !self.volumes.is_empty()
    }

    fn pull(&self, at: P3) -> Pull {
        let inside = |v: &Volume| v.enabled && v.contains(at[0], at[1], at[2]);
        let all = self.volumes.iter().enumerate().filter(|(_, v)| inside(v));
        let least = all.min_by(|a, b| a.1.size.total_cmp(&b.1.size));
        least.map_or(Pull::default(), |(i, v)| pull_of(v, i))
    }

    fn volume_at(&self, at: P3) -> Option<usize> {
        Scene::volume_at(self, at)
    }
}

/// [`Scene::portal_link`] over portals read by themselves ([`portals_of`]).
pub fn portal_link(portals: &[Portal], link: &Link) -> Option<PortalLink> {
    portal_link_by(|id| portals.iter().find(|p| p.id == id), link)
}

/// The same, a portal found by its UUID with `find`.
pub(crate) fn portal_link_by<'a>(
    find: impl Fn(&str) -> Option<&'a Portal>,
    link: &Link,
) -> Option<PortalLink> {
    if link.kind != LinkKind::Portal {
        return None;
    }
    let from = find(&link.object)?;
    let to = find(from.to.as_deref()?)?;
    Some(PortalLink {
        from: (from.id.clone(), from.name.clone()),
        to: (to.id.clone(), to.name.clone()),
        both_ways: to.to.as_deref() == Some(&from.id),
        open: from.on && to.on,
        width: from.width.min(to.width),
        height: from.height.min(to.height),
    })
}
