//! Brush groups in Play: a group's brushes and entities ride its mover or
//! door (Python `engine/logic_groups.py`: `attach`, `carried_entities`,
//! `LogicGroups.attach` / `update` / `detach`).
//!
//! Brushes sharing a `brush_group` name are attached to one another. In Play
//! the member that moves -- a mover or a door, the group's *leader* -- carries
//! the members that do not (*followers*): each is entered in the mover table
//! as a mover that never moves by itself (`is_mover`, `start_on` off, no
//! distance or speed, `group_follower`), written into its record as a
//! session-internal write (put back at Stop by [`crate::writes::WriteLog`]),
//! before the mover rows, the spatial grid and the physics brushes are
//! built. Each tick, after the doors, a follower is placed where its leader
//! has carried it ([`MoverTable::restore_placement`]): its authored offset
//! from the leader's authored centre, turned by the leader's spin, about the
//! leader's centre now, and turned by the same spin itself; so every reader
//! of a mover (collision, the grid, the 3D view) finds it there. A player
//! standing on a follower is carried with it. Entities in a group are placed
//! the same way (position only).
//!
//! A solid model Prop carried that way, or turning by Rotate, takes its
//! collision with it ([`CarriedModels`]): its proxy is a mover of the grid
//! (filed for its leader's travel and its turn) whose runtime transform the
//! mover table answers ([`MoverTable::set_carried`]); a Mesh / Simplified
//! proxy's triangles are placed again. A carried entity's authored position
//! is kept in its `_group_home` (`ENTITY_HOME_KEY`), as Python keeps it, so
//! a saved game's entity is carried from where it was authored.

use fio_geometry::brush::Solver;
use fio_geometry::placement::{authored_box, rotation_matrix, Rot3, Runtime};
use fio_geometry::py::py_str;
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::fasthash::FastMap;
use fio_world::journal::MOVED;
use fio_world::{Handle, ObjectRef, World};

use crate::movers::MoverTable;
use crate::players::Players;
use crate::watch::{Heard, Riders, Watch};
use crate::writes::WriteLog;

pub const GROUP_KEY: &str = "brush_group";
pub const FOLLOWER_KEY: &str = "group_follower";
/// Where a carried entity was before play (`ENTITY_HOME_KEY`).
pub const ENTITY_HOME_KEY: &str = "_group_home";
/// `mover_table.CARRIED_TRAVEL_KEY`.
pub const CARRIED_TRAVEL_KEY: &str = "_carried_travel";

/// The keys `_follower_values` writes, in its order.
const FOLLOWER_KEYS: [&str; 9] = [
    "is_mover",
    "start_on",
    "move_once",
    "path_target",
    "distance",
    "speed",
    "rotate",
    "rot_axis",
    FOLLOWER_KEY,
];

fn truthy(m: &Map, k: &str) -> bool {
    m.get(k).is_some_and(Value::truthy)
}

/// `_group_name(props)`.
fn group_name(m: &Map) -> String {
    m.get(GROUP_KEY)
        .filter(|v| v.truthy())
        .map(py_str)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// `_is_leader(brush)`.
fn is_leader(m: &Map) -> bool {
    (truthy(m, "is_mover") || truthy(m, "is_door")) && !truthy(m, FOLLOWER_KEY)
}

/// `_follower_values(leader)`.
fn follower_values(leader: &Map) -> [Value; 9] {
    let axis = match leader.get("rot_axis").filter(|v| v.truthy()) {
        Some(Value::Array(a)) => Value::Array(a.clone()),
        _ => Value::Array(vec![
            Value::Float(0.0),
            Value::Float(1.0),
            Value::Float(0.0),
        ]),
    };
    [
        Value::Bool(true),
        Value::Bool(false),
        Value::Bool(false),
        Value::Str("".into()),
        Value::Float(0.0),
        Value::Float(0.0),
        Value::Bool(truthy(leader, "is_mover") && truthy(leader, "rotate")),
        axis,
        Value::Bool(true),
    ]
}

/// `_brushes_by_group`: `(name, rows)` in the order names first appear.
fn brushes_by_group(world: &World) -> Vec<(String, Vec<usize>)> {
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    for (row, rec) in world.brushes.records.iter().enumerate() {
        let name = group_name(rec);
        if name.is_empty() {
            continue;
        }
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some((_, rows)) => rows.push(row),
            None => out.push((name, vec![row])),
        }
    }
    out
}

/// `_leader_of(chosen)`: a door first, else the first mover.
fn leader_of(world: &World, chosen: &[usize]) -> Option<usize> {
    let recs = &world.brushes.records;
    let leaders: Vec<usize> = chosen
        .iter()
        .copied()
        .filter(|&r| is_leader(&recs[r]))
        .collect();
    leaders
        .iter()
        .copied()
        .find(|&r| truthy(&recs[r], "is_door"))
        .or(leaders.first().copied())
}

/// One leader and what it carries (`LogicGroups._links` entry).
#[derive(Clone, Debug)]
struct Link {
    leader: Handle,
    /// `(follower, offset from the leader's authored centre)`.
    followers: Vec<(Handle, [f64; 3])>,
    /// Where the leader was last seen: `(centre, angle)`.
    seen: Option<([f64; 3], f64)>,
    entities: Vec<(Handle, [f64; 3])>,
}

/// `LogicGroups`: the groups of one play session.
#[derive(Debug, Default)]
pub struct Groups {
    links: Vec<Link>,
    /// Which of them follow a leader that moved.
    led: Riders,
    /// `_leader_of`: each carried entity's leader.
    leader_of: Vec<(Handle, Handle)>,
    /// The collision proxies of the carried or turning solid models.
    pub models: CarriedModels,
}

impl Groups {
    /// `LogicGroups.attach()` (with `attach(brushes)` and
    /// `carried_entities`): make every grouped brush that does not move a
    /// follower of its group's leader, and note the entities each leader
    /// carries. Call before the mover rows and the grid are built.
    pub fn attach(world: &mut World, writes: &mut WriteLog, solver: &dyn Solver) -> Groups {
        let groups = brushes_by_group(world);
        let mut links: Vec<Link> = Vec::new();
        let mut leaders_by_name: Vec<(String, usize)> = Vec::new();
        let mut follow: Vec<(usize, usize)> = Vec::new();
        for (name, chosen) in &groups {
            let Some(leader) = leader_of(world, chosen) else {
                continue;
            };
            leaders_by_name.push((name.clone(), leader));
            for &r in chosen {
                if !is_leader(&world.brushes.records[r]) {
                    follow.push((r, leader));
                }
            }
        }
        let entry = |links: &mut Vec<Link>, leader: Handle| -> usize {
            match links.iter().position(|l| l.leader == leader) {
                Some(i) => i,
                None => {
                    links.push(Link {
                        leader,
                        followers: Vec::new(),
                        seen: None,
                        entities: Vec::new(),
                    });
                    links.len() - 1
                }
            }
        };
        for (r, leader) in follow {
            let values = follower_values(&world.brushes.records[leader]);
            let (fh, lh) = (world.brushes.handle(r), world.brushes.handle(leader));
            writes.write_keys(world, ObjectRef::Brush(fh), &FOLLOWER_KEYS, true, |m| {
                for (k, v) in FOLLOWER_KEYS.iter().zip(values) {
                    m.insert(*k, v);
                }
            });
            let home = authored_box(&world.brushes.records[r], solver);
            let lead = authored_box(&world.brushes.records[leader], solver);
            let i = entry(&mut links, lh);
            links[i].followers.push((
                fh,
                [home[0] - lead[0], home[1] - lead[1], home[2] - lead[2]],
            ));
        }
        // `carried_entities(brushes, things)`.
        let mut carried: Vec<(Handle, usize)> = Vec::new();
        if !leaders_by_name.is_empty() {
            let t = &world.things;
            for row in 0..t.len() {
                let props = &t.props[row];
                let name = group_name(props);
                let Some(&(_, leader)) = leaders_by_name.iter().find(|(n, _)| *n == name) else {
                    continue;
                };
                if name.is_empty() || truthy(props, "parent_mover") {
                    continue;
                }
                let path = props
                    .get("path_target")
                    .filter(|v| v.truthy())
                    .map(py_str)
                    .unwrap_or_default();
                if &*t.kind[row] == "light" && !path.trim().is_empty() {
                    continue;
                }
                carried.push((t.handle(row), leader));
            }
        }
        let mut leader_of = Vec::new();
        for (th, leader) in carried {
            let Some(row) = world.things.row(th) else {
                continue;
            };
            // `props[ENTITY_HOME_KEY]`: written once, kept by a saved game.
            let home = match world.things.props[row]
                .get(ENTITY_HOME_KEY)
                .and_then(Value::as_vec3)
            {
                Some(h) => h,
                None => {
                    let p = world.things.pos[row];
                    let home = Value::Array(vec![
                        Value::Float(p.x),
                        Value::Float(p.y),
                        Value::Float(p.z),
                    ]);
                    writes.write_keys(world, ObjectRef::Thing(th), &[ENTITY_HOME_KEY], true, |m| {
                        m.insert(ENTITY_HOME_KEY, home);
                    });
                    [p.x, p.y, p.z]
                }
            };
            let lead = authored_box(&world.brushes.records[leader], solver);
            let i = entry(&mut links, world.brushes.handle(leader));
            links[i].entities.push((
                th,
                [home[0] - lead[0], home[1] - lead[1], home[2] - lead[2]],
            ));
            leader_of.push((th, world.brushes.handle(leader)));
        }
        let mut led = Riders::default();
        links.iter().for_each(|l| led.add(l.leader, None));
        Groups {
            links,
            led,
            leader_of,
            models: CarriedModels::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.links.is_empty() && self.models.items.is_empty()
    }

    /// `carry_models(proxies)` (`CarriedModels.carry`): the solid scenery
    /// proxies of a carried entity, or of a model turning by Rotate, become
    /// movers: their records (`scenery.records`) get `is_mover` and the
    /// `_carried_travel` the grid files them for. Before the grid takes them.
    pub fn carry_models(
        &mut self,
        world: &World,
        scenery: &mut crate::model_collision::Scenery,
        meshes: &[fio_physics::MeshProxy],
        solver: &dyn Solver,
    ) {
        self.models.items.clear();
        for (i, &thing) in scenery.things.iter().enumerate() {
            let Some(row) = world.things.row(thing) else {
                continue;
            };
            let props = &world.things.props[row];
            let leader = self
                .leader_of
                .iter()
                .find(|(t, _)| *t == thing)
                .map(|&(_, l)| l);
            let basis = turn_basis(props);
            if leader.is_none() && basis.is_none() {
                continue;
            }
            let p = world.things.pos[row];
            let pos = [p.x, p.y, p.z];
            let h = fio_physics::grid::scenery_handle(i);
            let mesh = meshes.iter().position(|m| m.source == h);
            if let Some(m) = mesh {
                // A mesh proxy's: its triangles' box (`_mesh_box`).
                let (lo, hi) = meshes[m].bounds;
                let centre = [0, 1, 2].map(|k| (lo[k] + hi[k]) * 0.5);
                let size = (0..3).map(|k| Value::Float(hi[k] - lo[k])).collect();
                let rec = crate::model_collision::proxy_record(centre, size, "mesh");
                scenery.records.push((i, rec));
            }
            let rec = scenery
                .records
                .iter_mut()
                .find(|(k, _)| *k == i)
                .map(|(_, r)| r);
            let Some(rec) = rec else {
                continue;
            };
            let b = authored_box(rec, solver);
            let centre = [b[0], b[1], b[2]];
            let (mut low, mut high) = match leader.and_then(|l| world.brushes.record(l)) {
                Some(lrec) => carried_travel(props, pos, lrec, solver),
                None => ([0.0; 3], [0.0; 3]),
            };
            if basis.is_some() {
                (low, high) = turn_travel(low, high, centre, pos);
            }
            rec.insert("is_mover", Value::Bool(true));
            rec.insert(
                CARRIED_TRAVEL_KEY,
                Value::Array(vec![
                    Value::vec3(low),
                    Value::vec3(high),
                    Value::Bool(basis.is_some()),
                ]),
            );
            let axis = props_axis(world, thing);
            self.models.items.push(CarriedModel {
                index: i,
                handle: h,
                thing,
                built: pos,
                home: centre,
                seen: (pos, 0.0),
                was_turn: None,
                basis,
                axis,
                mesh: mesh.map(|m| (m, meshes[m].triangles.clone())),
            });
        }
    }

    /// `LogicGroups.update()`: once a tick, after the doors, each leader
    /// that moved carries its followers and entities. `players`: carried
    /// too, by the follower each stands on.
    pub fn update(
        &mut self,
        table: &mut MoverTable,
        world: &mut World,
        writes: &mut WriteLog,
        players: &mut Players,
    ) {
        use fio_physics::MoverRuntime;
        let due = self.led.due(world, table);
        for &i in &due {
            let link = &mut self.links[i as usize];
            let Some(now) = table.position_of(link.leader) else {
                continue;
            };
            let spin = table
                .runtime(link.leader)
                .filter(|r| r.angle != 0.0 || r.angle.is_nan());
            let angle = spin.map_or(0.0, |s| s.angle);
            let key = (now, angle);
            if link.seen == Some(key) {
                continue;
            }
            link.seen = Some(key);
            let turn = spin.and_then(|s| rotation_matrix(s.axis, angle));
            let carried = |o: [f64; 3]| -> [f64; 3] {
                let d = match &turn {
                    Some(t) => [
                        t[0][0] * o[0] + t[0][1] * o[1] + t[0][2] * o[2],
                        t[1][0] * o[0] + t[1][1] * o[1] + t[1][2] * o[2],
                        t[2][0] * o[0] + t[2][1] * o[1] + t[2][2] * o[2],
                    ],
                    None => o,
                };
                [now[0] + d[0], now[1] + d[1], now[2] + d[2]]
            };
            for &(f, offset) in &link.followers {
                let p = carried(offset);
                for rider in players.iter_mut().filter(|r| r.ground() == Some(f)) {
                    if let Some(was) = table.position_of(f) {
                        rider.carry([p[0] - was[0], p[1] - was[1], p[2] - was[2]]);
                    }
                }
                table.restore_placement(f, p, angle);
            }
            for &(t, offset) in &link.entities {
                let p = carried(offset);
                writes.set_thing_pos(world, t, DVec3::new(p[0], p[1], p[2]), true);
            }
        }
        self.led.done(due);
    }
}

/// `_turn_basis(thing)`: the rows of a Rotate model's authored rotation, or
/// `None` for one that does not turn.
fn turn_basis(props: &Map) -> Option<Rot3> {
    if !truthy(props, "rotate_enabled") || !truthy(props, "model_path") {
        return None;
    }
    let rotation = props.get("rotation").and_then(Value::as_vec3);
    Some(fio_physics::collision_file::model_basis(
        Some(rotation.unwrap_or([0.0; 3])),
        [1.0; 3],
    ))
}

/// The Rotate axis index of a thing (`_rotate_axis`), 2 when it has none.
fn props_axis(_world: &World, _thing: Handle) -> u8 {
    2
}

/// `_turn_travel(low, high, centre, pivot)`.
fn turn_travel(
    low: [f64; 3],
    high: [f64; 3],
    centre: [f64; 3],
    pivot: [f64; 3],
) -> ([f64; 3], [f64; 3]) {
    let offset = [
        centre[0] - pivot[0],
        centre[1] - pivot[1],
        centre[2] - pivot[2],
    ];
    let radius = (offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2]).sqrt();
    (
        std::array::from_fn(|i| low[i] - radius - offset[i]),
        std::array::from_fn(|i| high[i] + radius - offset[i]),
    )
}

/// `_carried_travel(thing, pos, leader)`.
fn carried_travel(
    props: &Map,
    pos: [f64; 3],
    leader: &Map,
    solver: &dyn Solver,
) -> ([f64; 3], [f64; 3]) {
    let t = fio_physics::travel::travel_range(leader, solver);
    let lead = authored_box(leader, solver);
    let home = props
        .get(ENTITY_HOME_KEY)
        .and_then(Value::as_vec3)
        .unwrap_or(pos);
    let mut low: [f64; 3] = std::array::from_fn(|i| t.lo[i] - lead[i]);
    let mut high: [f64; 3] = std::array::from_fn(|i| t.hi[i] - lead[i]);
    if t.turns {
        let offset: [f64; 3] = std::array::from_fn(|i| home[i] - lead[i]);
        let radius = (offset[0] * offset[0] + offset[1] * offset[1] + offset[2] * offset[2]).sqrt();
        for i in 0..3 {
            low[i] += -radius - offset[i];
            high[i] += radius - offset[i];
        }
    }
    let already: [f64; 3] = std::array::from_fn(|i| pos[i] - home[i]);
    (
        std::array::from_fn(|i| low[i] - already[i]),
        std::array::from_fn(|i| high[i] - already[i]),
    )
}

/// One carried or turning model's collision proxy.
#[derive(Clone, Debug)]
pub struct CarriedModel {
    /// Its scenery index and handle.
    pub index: usize,
    pub handle: Handle,
    pub thing: Handle,
    /// The entity's position when the proxy was built.
    built: [f64; 3],
    /// The proxy's centre as built.
    home: [f64; 3],
    /// What it was last placed by: (position, angle).
    seen: ([f64; 3], f64),
    /// The turn then.
    was_turn: Option<Rot3>,
    /// A turning model's authored rotation rows.
    basis: Option<Rot3>,
    /// Its Rotate axis index (`_rotate_axis`).
    axis: u8,
    /// A Mesh / Simplified proxy: its index in the mesh world and its
    /// triangles as built.
    mesh: Option<(usize, Vec<fio_physics::mesh::Tri>)>,
}

/// `CarriedModels`: the runtime source for the carried or turning models'
/// collision proxies.
#[derive(Debug, Default)]
pub struct CarriedModels {
    pub items: Vec<CarriedModel>,
    /// Where in `items` the thing in each slot is, and how many items there
    /// were when that was read.
    places: FastMap<u32, u32>,
    placed: usize,
    watch: Watch,
    /// Scratch: the items to place again.
    due: Vec<u32>,
}

impl CarriedModels {
    /// The things that left the world are carried no more; the mesh proxies
    /// now are `meshes`, the first of them at `base` in the mesh world.
    pub fn forget(
        &mut self,
        gone: impl Fn(Handle) -> bool,
        meshes: &[fio_physics::MeshProxy],
        base: usize,
    ) {
        self.items.retain(|i| !gone(i.thing));
        self.look_at_all();
        for item in &mut self.items {
            if let Some((at, _)) = &mut item.mesh {
                if let Some(now) = meshes.iter().position(|m| m.source == item.handle) {
                    *at = base + now;
                }
            }
        }
    }

    /// `follow(players)`: place each proxy where its model is drawn
    /// now (its thing's position; its Rotate angle, `angle_of`); a player
    /// standing on one goes with the surface under them. Whether any moved.
    /// Only those whose thing moved since the last call, or is among
    /// `turned`, are looked at.
    pub fn follow(
        &mut self,
        table: &mut MoverTable,
        world: &mut World,
        angle_of: impl Fn(Handle) -> Option<(f64, u8)>,
        turned: &[Handle],
        meshes: &mut fio_physics::MeshWorld,
        grid: &mut fio_physics::SpatialGrid,
        players: &mut Players,
    ) -> bool {
        let mut changed = false;
        self.find_due(world, turned);
        fio_prof::tally::rows(self.due.len());
        for &i in &self.due {
            let item = &mut self.items[i as usize];
            let Some(row) = world.things.row(item.thing) else {
                continue;
            };
            let p = world.things.pos[row];
            let pos = [p.x, p.y, p.z];
            let (angle, axis_index) = match item.basis {
                Some(_) => angle_of(item.thing)
                    .map(|(a, x)| (if a.is_finite() { a } else { 0.0 }, x))
                    .unwrap_or((0.0, item.axis)),
                None => (0.0, item.axis),
            };
            let key = (pos, angle);
            if key == item.seen {
                continue;
            }
            let was = item.seen;
            item.seen = key;
            let mut turn = None;
            let mut axis = [0.0, 1.0, 0.0];
            if angle != 0.0 {
                if let Some(b) = &item.basis {
                    let i = (axis_index % 3) as usize;
                    axis = [b[0][i], b[1][i], b[2][i]];
                    turn = rotation_matrix(axis, angle);
                }
            }
            let (home, built) = (item.home, item.built);
            let (centre, runtime) = match &turn {
                None => {
                    let c = [
                        home[0] + pos[0] - built[0],
                        home[1] + pos[1] - built[1],
                        home[2] + pos[2] - built[2],
                    ];
                    (
                        c,
                        Runtime {
                            centre: c,
                            axis: [0.0, 1.0, 0.0],
                            angle: 0.0,
                        },
                    )
                }
                Some(t) => {
                    let v = [home[0] - built[0], home[1] - built[1], home[2] - built[2]];
                    let c = [
                        pos[0] + t[0][0] * v[0] + t[0][1] * v[1] + t[0][2] * v[2],
                        pos[1] + t[1][0] * v[0] + t[1][1] * v[1] + t[1][2] * v[2],
                        pos[2] + t[2][0] * v[0] + t[2][1] * v[1] + t[2][2] * v[2],
                    ];
                    (
                        c,
                        Runtime {
                            centre: c,
                            axis,
                            angle,
                        },
                    )
                }
            };
            for rider in players
                .iter_mut()
                .filter(|r| r.ground() == Some(item.handle))
            {
                carry_rider(
                    &mut rider.body,
                    was.0,
                    item.was_turn.as_ref(),
                    pos,
                    turn.as_ref(),
                );
            }
            item.was_turn = turn;
            changed = true;
            let at_home = turn.is_none() && centre == home;
            table.set_carried(item.handle, (!at_home).then_some(runtime));
            if let Some((m, built_tris)) = &item.mesh {
                let place = |q: [f64; 3]| -> [f64; 3] {
                    let d = [q[0] - home[0], q[1] - home[1], q[2] - home[2]];
                    let d = match &turn {
                        Some(t) => [
                            t[0][0] * d[0] + t[0][1] * d[1] + t[0][2] * d[2],
                            t[1][0] * d[0] + t[1][1] * d[1] + t[1][2] * d[2],
                            t[2][0] * d[0] + t[2][1] * d[1] + t[2][2] * d[2],
                        ],
                        None => d,
                    };
                    [centre[0] + d[0], centre[1] + d[1], centre[2] + d[2]]
                };
                let tris: Vec<fio_physics::mesh::Tri> = built_tris
                    .iter()
                    .map(|(c, n)| {
                        let n = match &turn {
                            Some(t) => [
                                t[0][0] * n[0] + t[0][1] * n[1] + t[0][2] * n[2],
                                t[1][0] * n[0] + t[1][1] * n[1] + t[1][2] * n[2],
                                t[2][0] * n[0] + t[2][1] * n[1] + t[2][2] * n[2],
                            ],
                            None => *n,
                        };
                        ([place(c[0]), place(c[1]), place(c[2])], n)
                    })
                    .collect();
                if let Some(proxy) =
                    fio_physics::MeshProxy::new(item.handle, tris, meshes.cell_size)
                {
                    grid.set_turned_mesh(item.handle, turn.is_some().then(|| proxy.shape.clone()));
                    if let Some(slot) = meshes.proxies.get_mut(*m) {
                        *slot = proxy;
                    }
                }
            }
        }
        #[cfg(debug_assertions)]
        fio_prof::tally::aside(|| {
            for item in &self.items {
                let Some(row) = world.things.row(item.thing) else {
                    continue;
                };
                let angle = item.basis.and_then(|_| angle_of(item.thing));
                let angle = angle.map_or(0.0, |(a, _)| if a.is_finite() { a } else { 0.0 });
                assert!(
                    item.seen == (world.things.pos[row].to_array(), angle),
                    "a carried model moved and nobody said so"
                );
            }
        });
        changed
    }

    /// The items were changed, or have not been followed for a while.
    pub(crate) fn look_at_all(&mut self) {
        self.placed = usize::MAX;
    }

    /// `due` is the items whose thing moved, or is among `turned`, ascending.
    fn find_due(&mut self, world: &mut World, turned: &[Handle]) {
        let heard = self.watch.hear(world, MOVED);
        self.due.clear();
        let slots = match heard {
            Heard::Slots(slots) if self.placed == self.items.len() => slots,
            _ => {
                self.placed = self.items.len();
                self.places.clear();
                let places = self.items.iter().zip(0..).map(|(i, at)| (i.thing.slot, at));
                self.places.extend(places);
                self.due.extend(0..self.items.len() as u32);
                return;
            }
        };
        let slots = slots.iter().map(|s| s.0);
        let places = slots.chain(turned.iter().map(|h| h.slot));
        self.due
            .extend(places.filter_map(|slot| self.places.get(&slot)));
        self.due.sort_unstable();
        self.due.dedup();
    }

    /// Play stops.
    pub(crate) fn detach(&mut self, world: &mut World) {
        self.watch.detach(world);
    }
}

/// `_carry_rider(player, was_pos, was_turn, pos, turn)`: move a player
/// standing on a model by how the model's motion moves the point they are
/// at (`p' = pos + R R_was^T (p - pos_was)`).
fn carry_rider(
    player: &mut fio_physics::player::Player,
    was_pos: [f64; 3],
    was_turn: Option<&Rot3>,
    pos: [f64; 3],
    turn: Option<&Rot3>,
) {
    let (px, py, pz) = (
        f64::from(player.pos.x),
        f64::from(player.pos.y),
        f64::from(player.pos.z),
    );
    let (mut dx, mut dy, mut dz) = (px - was_pos[0], py - was_pos[1], pz - was_pos[2]);
    if let Some(w) = was_turn {
        (dx, dy, dz) = (
            w[0][0] * dx + w[1][0] * dy + w[2][0] * dz,
            w[0][1] * dx + w[1][1] * dy + w[2][1] * dz,
            w[0][2] * dx + w[1][2] * dy + w[2][2] * dz,
        );
    }
    if let Some(t) = turn {
        (dx, dy, dz) = (
            t[0][0] * dx + t[0][1] * dy + t[0][2] * dz,
            t[1][0] * dx + t[1][1] * dy + t[1][2] * dz,
            t[2][0] * dx + t[2][1] * dy + t[2][2] * dz,
        );
    }
    player.pos.x += (pos[0] + dx - px) as f32;
    player.pos.y += (pos[1] + dy - py) as f32;
    player.pos.z += (pos[2] + dz - pz) as f32;
}
