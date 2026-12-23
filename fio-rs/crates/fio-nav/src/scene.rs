//! The map as navigation sees it: walls, doors, movers and portals, and
//! whether a body gets from one place to another. Read from the World in one
//! go, so that it can be used on another thread. Furniture (models, props)
//! and curves are not looked at.

use crate::doc::{Link, LinkKind, Mesh};
use crate::{distance, mix, P3};
use fio_geometry::kinds::{self, PASS_MONSTERS};
use fio_json::{Map, Value};
use fio_physics::classify;
use fio_physics::inputs::Terrain;
use fio_world::World;
use std::collections::HashMap;
use std::sync::Arc;

/// The size of the squares solids are filed under.
const CELL: f64 = 256.0;
/// How far apart the places looked at along a way are.
const STRIDE: f64 = 8.0;
/// A body may touch what it passes.
const TOUCH: f64 = 1.0;
/// The widest a way is measured.
const WIDEST: f64 = 256.0;
/// How far a portal's node stands in front of it.
pub const PORTAL_FRONT: f64 = 48.0;
/// The furthest fall a link goes down.
pub const DEEPEST_DROP: f64 = 512.0;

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
    /// The places a mover stops at (its centre there), the one it starts at
    /// first; one that goes on for ever, its ends.
    pub stops: Vec<P3>,
    /// Units a second it moves at, 0 for one that only turns.
    pub speed: f64,
}

impl Solid {
    fn meets(&self, lo: P3, hi: P3) -> bool {
        (0..3).all(|k| self.lo[k] < hi[k] && self.hi[k] > lo[k])
            && self.planes.iter().all(|p| {
                // The box's corner furthest inside this side.
                let c = |k: usize| if p[k] > 0.0 { lo[k] } else { hi[k] };
                p[0] * c(0) + p[1] * c(1) + p[2] * c(2) < p[3]
            })
    }

    /// Its top over `(x, z)`.
    fn top(&self, x: f64, z: f64) -> Option<f64> {
        if x < self.lo[0] || x > self.hi[0] || z < self.lo[2] || z > self.hi[2] {
            return None;
        }
        if self.planes.is_empty() {
            return Some(self.hi[1]);
        }
        let (_, top) = fio_physics::grid::column_of(&self.planes, x, z);
        (!top.is_nan()).then_some(top)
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
        let half = [(self.hi[0] - self.lo[0]) * 0.5, (self.hi[2] - self.lo[2]) * 0.5];
        (at[1] - self.deck(stop)[1]).abs() <= step_up.max(16.0) && (at[0] - stop[0]).abs() <= half[0] + reach && (at[2] - stop[2]).abs() <= half[1] + reach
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

/// What a body meets between two places.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Way {
    /// It gets there (through any door, which may be shut).
    pub clear: bool,
    /// Where it is stopped, and the UUID of the wall that stops it (empty:
    /// there is no floor, or the step is too high).
    pub stopped_at: P3,
    pub stopped_by: String,
    /// The doors it goes through, by UUID.
    pub doors: Vec<String>,
    /// The furthest it falls at once, when that is more than its step: it
    /// cannot come back.
    pub drop: f64,
    /// Where the way is narrowest, and how wide it is there (no more than
    /// 256 is looked for).
    pub narrow_at: P3,
    pub width: f64,
}

#[derive(Clone, Default)]
pub struct Scene {
    pub solids: Vec<Solid>,
    pub portals: Vec<Portal>,
    cells: HashMap<(i64, i64), Vec<u32>>,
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
    m.get(key).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(or)
}

fn cell(v: f64) -> i64 {
    (v / CELL).floor() as i64
}

/// A monster's body as navigation has it, wide and tall, from its sprite's
/// size: the standard person (128 by 192) is 64 wide and 96 tall.
pub fn body_of(props: &Map) -> (f64, f64) {
    let side = |key: &str, or: f64| Some(number(props, key, or)).filter(|v| *v > 0.0).unwrap_or(or);
    let flying = text(props, "monster_type") == "flying";
    (side("sprite_width", if flying { 160.0 } else { 128.0 }) * 0.5, side("sprite_height", if flying { 160.0 } else { 192.0 }) * 0.5)
}

/// The way a portal faces (`portal_transform.basis_from_rotation`).
fn facing(props: &Map) -> P3 {
    let r = props.get("rotation").and_then(Value::as_vec3).unwrap_or_else(|| [number(props, "angle", 0.0), 0.0, 0.0]);
    let (yaw, pitch) = (r[0].to_radians(), r[1].to_radians());
    let cp = fio_math::det::cos(pitch);
    [fio_math::det::sin(yaw) * cp, -fio_math::det::sin(pitch), fio_math::det::cos(yaw) * cp]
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
    let of_name = |name: &str| {
        // The last thing of a name answers for it (`rebuild_links`).
        let found = (0..t.len()).rev().find(|&r| &*t.names[r] == name)?;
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
            to: if target.is_empty() { None } else { of_name(target) },
        }
    };
    (0..t.len()).filter(|&r| &*t.kind[r] == "portal").map(portal).collect()
}

/// Where a mover stops, its centre at `centre` to start with.
fn stops_of(world: &World, rec: &Map, centre: P3) -> Vec<P3> {
    let first = text(rec, "path_target");
    if !first.is_empty() {
        let mut stops = vec![centre];
        stops.extend(crate::paths::stops_from(world, first).0.iter().map(|s| s.pos));
        return stops;
    }
    let far = number(rec, "distance", 128.0);
    let d = rec.get("direction").and_then(Value::as_vec3).unwrap_or([0.0, 1.0, 0.0]);
    let len = crate::length(d);
    if on(rec, "rotate") || far == 0.0 || len == 0.0 {
        return vec![centre];
    }
    vec![centre, [centre[0] + d[0] / len * far, centre[1] + d[1] / len * far, centre[2] + d[2] / len * far]]
}

impl std::fmt::Debug for Scene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Scene({} solids, {} portals)", self.solids.len(), self.portals.len())
    }
}

impl Scene {
    /// Everything in the way of a monster, as the map has it: doors shut and
    /// movers where they start. `terrain`: the map's, when it has one.
    pub fn of(world: &World, terrain: Option<Arc<dyn Terrain>>) -> Scene {
        let solver = fio_geometry::GeoCache::new();
        let b = &world.brushes;
        let mut scene = Scene { portals: portals_of(world), terrain: terrain.filter(|t| t.is_solid()), ..Default::default() };
        for r in 0..b.len() {
            let rec = &b.records[r];
            if !matches!(classify::filing(rec, true), classify::Filing::Static | classify::Filing::Moving) || on(rec, "disabled") {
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
            let (lo, hi) = ([c.bounds[0], c.bounds[1], c.bounds[2]], [c.bounds[3], c.bounds[4], c.bounds[5]]);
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
                key: if is_door && on(rec, "door_needs_key") { text(rec, "door_key_name").to_string() } else { String::new() },
                stops: if is_mover { stops_of(world, rec, mix(lo, hi, 0.5)) } else { Vec::new() },
                speed: if is_mover { number(rec, "speed", 64.0).abs() } else { 0.0 },
            });
        }
        scene
    }

    fn add(&mut self, solid: Solid) {
        let at = self.solids.len();
        let (x0, x1, z0, z1) = (cell(solid.lo[0]), cell(solid.hi[0]), cell(solid.lo[2]), cell(solid.hi[2]));
        for x in x0..=x1 {
            for z in z0..=z1 {
                self.cells.entry((x, z)).or_default().push(at as u32);
            }
        }
        self.by_id.entry(solid.id.clone()).or_insert(at);
        self.solids.push(solid);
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
        (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| (x, z))).flat_map(move |at| {
            // One in several squares answers in the first of them only.
            let first = move |s: &&Solid| at.0 == cell(s.lo[0]).max(x0) && at.1 == cell(s.lo[2]).max(z0);
            self.cells.get(&at).into_iter().flatten().map(|&i| &self.solids[i as usize]).filter(first)
        })
    }

    /// The first wall in a box, movers and doors left out.
    fn wall_in(&self, lo: P3, hi: P3) -> Option<&Solid> {
        self.near(lo, hi).find(|s| !s.is_door && !s.is_mover && s.meets(lo, hi))
    }

    /// The height of the floor under `at`: the highest one no more than `up`
    /// above it. A mover is no floor: it may be elsewhere.
    pub fn floor(&self, at: P3, up: f64) -> Option<f64> {
        let ground = self.terrain.as_ref().and_then(|t| t.height_at(at[0], at[2]));
        let tops = self.near(at, at).filter(|s| !s.is_door && !s.is_mover).filter_map(|s| s.top(at[0], at[2]));
        tops.chain(ground).filter(|y| *y <= at[1] + up + 1e-6).max_by(f64::total_cmp)
    }

    /// Whether a body stands at `feet` without touching a wall. The lowest
    /// `step_up` of it steps over things.
    pub fn stands(&self, feet: P3, wide: f64, tall: f64, step_up: f64) -> bool {
        let half = (wide * 0.5 - TOUCH).max(1.0);
        let low = feet[1] + step_up.min(tall * 0.5) + TOUCH;
        self.wall_in([feet[0] - half, low, feet[2] - half], [feet[0] + half, feet[1] + tall - TOUCH, feet[2] + half]).is_none()
    }

    /// What a body of `mesh`'s size meets going straight from `a` to `b`. It
    /// may keep to one side by up to half its own width.
    pub fn way(&self, mesh: &Mesh, a: P3, b: P3) -> Way {
        let flies = mesh.flies();
        let rise = mesh.step_up + TOUCH;
        let mut way = Way { narrow_at: a, width: WIDEST, ..Default::default() };
        let flat = ((b[0] - a[0]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
        let far = if flies { distance(a, b) } else { flat };
        let steps = (far / STRIDE).ceil().clamp(1.0, 4096.0) as usize;
        let side = if flat > 1e-6 { [-(b[2] - a[2]) / flat, (b[0] - a[0]) / flat] } else { [1.0, 0.0] };
        let shifts = (mesh.wide * 0.5 / STRIDE).floor() as i64;
        let step = if flies { 0.0 } else { mesh.step_up };
        let mut y = a[1];
        for i in 0..=steps {
            let mut at = mix(a, b, i as f64 / steps as f64);
            if !flies {
                at[1] = y;
                let Some(ground) = self.floor(at, rise).filter(|g| y - g <= DEEPEST_DROP) else {
                    way.stopped_at = at;
                    return way;
                };
                if y - ground > rise {
                    way.drop = way.drop.max(y - ground);
                }
                y = ground;
                at[1] = y;
            }
            let shifted = |s: i64| {
                let d = s as f64 * STRIDE;
                [at[0] + side[0] * d, at[1], at[2] + side[1] * d]
            };
            // A monster squeezes through any door.
            let around = mesh.wide * 0.5 + STRIDE;
            let (lo, hi) = ([at[0] - around, at[1] + step, at[2] - around], [at[0] + around, at[1] + mesh.tall, at[2] + around]);
            let door = self.near(lo, hi).filter(|s| s.is_door && s.meets(lo, hi)).map(|d| (d.hi[0] - d.lo[0]).max(d.hi[2] - d.lo[2])).fold(f64::INFINITY, f64::min);
            let wide = mesh.wide.min(door);
            let free = (0..=shifts).flat_map(|s| [s, -s]).map(shifted).find(|p| self.stands(*p, wide, mesh.tall, step));
            let Some(free) = free else {
                let half = (wide * 0.5 - TOUCH).max(1.0);
                let lo = [at[0] - half, at[1] + step.min(mesh.tall * 0.5) + TOUCH, at[2] - half];
                let wall = self.wall_in(lo, [at[0] + half, at[1] + mesh.tall - TOUCH, at[2] + half]);
                way.stopped_at = at;
                way.stopped_by = wall.map_or_else(String::new, |w| w.id.clone());
                return way;
            };
            let (lo, hi) = ([at[0] - STRIDE * 0.5, at[1] + step, at[2] - STRIDE * 0.5], [at[0] + STRIDE * 0.5, at[1] + mesh.tall, at[2] + STRIDE * 0.5]);
            for d in self.near(lo, hi).filter(|s| s.is_door && s.meets(lo, hi)) {
                if !way.doors.contains(&d.id) {
                    way.doors.push(d.id.clone());
                }
            }
            let room = self.room(free, side, mesh.tall, step, way.width);
            if room < way.width {
                way.width = room;
                way.narrow_at = at;
            }
        }
        // It comes out on the floor `b` is on.
        if !flies && (y - b[1]).abs() > rise.max(16.0) {
            way.stopped_at = [b[0], y, b[2]];
            return way;
        }
        way.clear = true;
        way
    }

    /// How wide the way is at `at`, across it: up to `most`.
    fn room(&self, at: P3, side: [f64; 2], tall: f64, step: f64, most: f64) -> f64 {
        let reach = |sign: f64, most: f64| {
            let mut d = 0.0;
            while d < most {
                let far = sign * (d + 2.0);
                if !self.stands([at[0] + side[0] * far, at[1], at[2] + side[1] * far], 4.0, tall, step) {
                    break;
                }
                d += 4.0;
            }
            d
        };
        let one = reach(1.0, most);
        (one + reach(-1.0, most - one)).min(most)
    }

    /// Whether a body of `mesh`'s size gets straight from `a` to `b`.
    pub fn fits(&self, mesh: &Mesh, a: P3, b: P3) -> bool {
        self.way(mesh, a, b).clear
    }

    /// The mover that takes someone from beside `a` to beside `b`: its two
    /// stops.
    pub fn carrier(&self, mesh: &Mesh, a: P3, b: P3) -> Option<(&Solid, P3, P3)> {
        let reach = mesh.wide.max(64.0) * 1.5;
        self.solids.iter().filter(|s| s.is_mover && s.stops.len() > 1).find_map(|s| {
            let at = |p: P3| s.stops.iter().copied().find(|stop| s.beside(*stop, p, reach, mesh.step_up));
            let (from, to) = (at(a)?, at(b)?);
            (from != to).then_some((s, from, to))
        })
    }

    /// Where a portal's node goes: on the floor in front of it.
    pub fn portal_front(&self, portal: &Portal) -> P3 {
        let flat = (portal.normal[0].powi(2) + portal.normal[2].powi(2)).sqrt();
        let n = if flat > 1e-3 { [portal.normal[0] / flat, portal.normal[2] / flat] } else { [0.0, 0.0] };
        let at = [portal.pos[0] + n[0] * PORTAL_FRONT, portal.pos[1], portal.pos[2] + n[1] * PORTAL_FRONT];
        [at[0], self.floor(at, 0.0).unwrap_or(portal.pos[1] - portal.height * 0.5), at[2]]
    }

    /// What a portal link is now, from the portals it follows. `None`: it is
    /// no portal link, or the portal is gone or leads nowhere.
    pub fn portal_link(&self, link: &Link) -> Option<PortalLink> {
        portal_link(&self.portals, link)
    }

    /// Whether a link can be taken by a body of its mesh's size: as it is
    /// drawn, or through what it goes through.
    pub fn link_works(&self, mesh: &Mesh, link: &Link) -> bool {
        let Some((a, b)) = mesh.ends(link) else { return false };
        match link.kind {
            LinkKind::Portal => self.portal_link(link).is_some_and(|p| p.fits(mesh)),
            LinkKind::Mover => self.solid(&link.object).is_some_and(|s| s.is_mover),
            _ => {
                let way = self.way(mesh, a, b);
                way.clear && (link.one_way || way.drop == 0.0)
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
        let Some((a, b)) = mesh.ends(link).filter(|_| link.kind != LinkKind::Portal) else { return out };
        let mut way = self.way(mesh, a, b);
        if !way.clear {
            way = self.way(mesh, b, a);
            if !way.clear {
                if let Some((s, ..)) = self.carrier(mesh, a, b) {
                    (out.kind, out.object) = (LinkKind::Mover, s.id.clone());
                }
                return out;
            }
            // Only the other way: down.
            std::mem::swap(&mut out.a, &mut out.b);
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

/// [`Scene::portal_link`] over portals read by themselves ([`portals_of`]).
pub fn portal_link(portals: &[Portal], link: &Link) -> Option<PortalLink> {
    if link.kind != LinkKind::Portal {
        return None;
    }
    let find = |id: &str| portals.iter().find(|p| p.id == id);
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
